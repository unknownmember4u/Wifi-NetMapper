mod error;
mod migrations;
mod models;

pub use error::{DbError, DbResult};
pub use models::{
    AddressRow, DeviceRow, EventRow, ServiceRow, format_timestamp_utc, ms_to_system_time,
    system_time_to_ms,
};

use migrations::MIGRATIONS;
use rusqlite::{Connection, OptionalExtension, params};
use scanner::device::{Device, DeviceStatus};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// DeviceStore
// ---------------------------------------------------------------------------

/// A wrapper around a single SQLite connection.
///
/// Design notes
/// ─────────────
/// • Uses `rusqlite` with the `bundled` feature so no system SQLite is needed.
/// • Foreign-key enforcement is enabled per connection (SQLite requires this
///   each time a connection is opened).
/// • All multi-row writes that must succeed together use explicit transactions.
/// • Migrations are versioned; the schema_version table is bootstrapped once.
pub struct DeviceStore {
    conn: Connection,
}

impl DeviceStore {
    /// Open (or create) the database at `path`.
    /// Runs any pending migrations before returning.
    pub fn open<P: AsRef<Path>>(path: P) -> DbResult<Self> {
        let path = path.as_ref();
        // Ensure parent directory exists
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| DbError::Path(e.to_string()))?;
        }
        let conn = Connection::open(path).map_err(DbError::Sqlite)?;
        let mut store = Self { conn };
        store.configure()?;
        store.apply_migrations()?;
        Ok(store)
    }

    /// Open an in-memory database for tests.
    pub fn open_in_memory() -> DbResult<Self> {
        let conn = Connection::open_in_memory().map_err(DbError::Sqlite)?;
        let mut store = Self { conn };
        store.configure()?;
        store.apply_migrations()?;
        Ok(store)
    }

    // -----------------------------------------------------------------------
    // Internal setup & migrations
    // -----------------------------------------------------------------------

    fn configure(&self) -> DbResult<()> {
        // Enable foreign keys, WAL journaling, and a 5s busy timeout for concurrent access.
        self.conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )?;
        Ok(())
    }

    /// Query the highest applied migration schema version.
    pub fn schema_version(&self) -> DbResult<i64> {
        let version: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_version",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        Ok(version)
    }

    /// Apply all pending migrations in order.
    pub fn apply_migrations(&mut self) -> DbResult<()> {
        // Bootstrap schema_version table — safe to run on every open
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL
            );",
        )?;

        let current = self.schema_version()?;

        for (version, sql) in MIGRATIONS {
            if *version <= current {
                continue;
            }
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)
                .map_err(|e| DbError::Migration(format!("migration v{version} failed: {e}")))?;
            tx.execute(
                "INSERT INTO schema_version (version) VALUES (?1)",
                params![version],
            )?;
            tx.commit()?;
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Upsert a device and its addresses (single transaction)
    // -----------------------------------------------------------------------

    /// Upsert a device's identity, metadata, and IP/MAC associations
    /// into the `devices` and `addresses` tables without generating an `observed` audit event.
    /// Used by live monitoring to refresh timestamps without polluting the events table.
    pub fn upsert_device_record(&mut self, device: &Device) -> DbResult<()> {
        self.upsert_device_internal(device, false)
    }

    /// Upsert multiple device records without generating `observed` audit events.
    pub fn upsert_device_records(&mut self, devices: &[Device]) -> Vec<DbResult<()>> {
        devices
            .iter()
            .map(|d| self.upsert_device_record(d))
            .collect()
    }

    /// Update the persisted status column (`online`, `offline`, or `unknown`) for a device.
    pub fn update_device_status(&mut self, device_id: &str, status: DeviceStatus) -> DbResult<()> {
        let status_str = match status {
            DeviceStatus::Online => "online",
            DeviceStatus::Offline => "offline",
            DeviceStatus::Unknown => "unknown",
        };
        let affected = self.conn.execute(
            "UPDATE devices SET status = ?1 WHERE id = ?2",
            params![status_str, device_id],
        )?;
        if affected == 0 {
            return Err(DbError::NotFound(device_id.to_string()));
        }
        Ok(())
    }

    /// Upsert a device from a fingerprinting/scan pass.
    ///
    /// Semantics:
    /// - If the device exists: update vendor, hostnames, status;
    ///   keep the earlier `first_seen` and take the later `last_seen`.
    /// - Hostnames from existing records are unioned with new ones so that
    ///   conflicting or progressive hostname discoveries are preserved.
    /// - For each (device_id, ip) pair: INSERT or update `last_seen`.
    ///   `first_seen` is never made later; duplicate rows are never created.
    /// - An `observed` event is inserted for auditing.
    pub fn upsert_device(&mut self, device: &Device) -> DbResult<()> {
        self.upsert_device_internal(device, true)
    }

    /// Persist all devices from a fingerprinting pass.
    /// Failures for individual devices are reported individually
    /// (other devices still get written).
    pub fn upsert_devices(&mut self, devices: &[Device]) -> Vec<DbResult<()>> {
        devices.iter().map(|d| self.upsert_device(d)).collect()
    }

    fn upsert_device_internal(
        &mut self,
        device: &Device,
        record_audit_event: bool,
    ) -> DbResult<()> {
        let row = DeviceRow::from_device(device)?;
        let tx = self.conn.transaction()?;

        // Query existing hostnames to union with incoming hostnames
        let existing_hostnames: Option<String> = tx
            .query_row(
                "SELECT hostnames FROM devices WHERE id = ?1",
                params![row.id],
                |r| r.get(0),
            )
            .optional()?;

        let mut merged_hostnames: BTreeSet<String> = device.hostnames.clone();
        if let Some(json_str) = existing_hostnames
            && let Ok(prev) = serde_json::from_str::<Vec<String>>(&json_str)
        {
            for h in prev {
                merged_hostnames.insert(h);
            }
        }
        let hostnames_json = serde_json::to_string(&merged_hostnames)?;

        // Upsert into `devices`
        tx.execute(
            r#"INSERT INTO devices (id, vendor, hostnames, status, first_seen, last_seen)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)
               ON CONFLICT(id) DO UPDATE SET
                   vendor     = COALESCE(?2, vendor),
                   hostnames  = ?3,
                   status     = ?4,
                   first_seen = MIN(first_seen, ?5),
                   last_seen  = MAX(last_seen,  ?6)"#,
            params![
                row.id,
                row.vendor,
                hostnames_json,
                row.status,
                row.first_seen_ms,
                row.last_seen_ms,
            ],
        )?;

        // For each IP, upsert into `addresses`.
        // The primary key is (device_id, ip); MAC association is preserved if not null.
        let macs: Vec<&str> = device.mac_addresses.iter().map(|s| s.as_str()).collect();
        let mac_for_row: Option<&str> = macs
            .first()
            .copied()
            .or_else(|| device.id.strip_prefix("mac:"));
        let iface: Option<&str> = device.interface.as_deref();

        for ip in &device.ip_addresses {
            tx.execute(
                r#"INSERT INTO addresses (device_id, ip, mac, interface, first_seen, last_seen)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                   ON CONFLICT(device_id, ip) DO UPDATE SET
                       mac       = COALESCE(?3, mac),
                       interface = COALESCE(?4, interface),
                       first_seen = MIN(first_seen, ?5),
                       last_seen  = MAX(last_seen,  ?6)"#,
                params![
                    row.id,
                    ip.to_string(),
                    mac_for_row,
                    iface,
                    row.first_seen_ms,
                    row.last_seen_ms,
                ],
            )?;
        }

        // Upsert discovered services while preserving earliest first_seen and advancing last_seen
        for svc in &device.services {
            tx.execute(
                r#"INSERT INTO services (device_id, protocol, port, name, first_seen, last_seen)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                   ON CONFLICT(device_id, protocol, port) DO UPDATE SET
                       name       = COALESCE(?4, name),
                       first_seen = MIN(first_seen, ?5),
                       last_seen  = MAX(last_seen,  ?6)"#,
                params![
                    row.id,
                    svc.protocol,
                    i64::from(svc.port),
                    svc.name,
                    row.first_seen_ms,
                    row.last_seen_ms,
                ],
            )?;
        }

        // Record a generic 'observed' audit event if requested (e.g. manual scan passes)
        if record_audit_event {
            let meta = serde_json::json!({
                "ip_count": device.ip_addresses.len(),
                "mac_count": device.mac_addresses.len(),
                "vendor": device.vendor,
            });
            tx.execute(
                r#"INSERT INTO events (device_id, event_type, timestamp, metadata)
                   VALUES (?1, 'observed', ?2, ?3)"#,
                params![row.id, row.last_seen_ms, serde_json::to_string(&meta)?,],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Read API
    // -----------------------------------------------------------------------

    /// List all persisted devices ordered by last_seen descending.
    pub fn list_devices(&self) -> DbResult<Vec<DeviceRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, vendor, hostnames, status, first_seen, last_seen
             FROM devices ORDER BY last_seen DESC, id ASC",
        )?;
        let rows = stmt.query_map([], Self::map_device_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(DbError::Sqlite)
    }

    /// Count total persisted devices.
    pub fn count_devices(&self) -> DbResult<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))?;
        Ok(count.max(0) as usize)
    }

    /// List persisted devices with deterministic ordering and pagination.
    pub fn list_devices_paginated(&self, limit: usize, offset: usize) -> DbResult<Vec<DeviceRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, vendor, hostnames, status, first_seen, last_seen
             FROM devices ORDER BY last_seen DESC, id ASC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit as i64, offset as i64], Self::map_device_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(DbError::Sqlite)
    }

    /// Query persisted devices with optional status filter, case-insensitive text search
    /// (matching device ID, vendor, hostnames, IP, or MAC), and pagination.
    /// Returns `(matching_rows, total_matching_count)`.
    pub fn query_devices(
        &self,
        status: Option<&str>,
        search: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> DbResult<(Vec<DeviceRow>, usize)> {
        let status_norm = status.map(|s| s.trim().to_ascii_lowercase());
        let search_pat = search
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{}%", escape_like(&s.to_ascii_lowercase())));

        let where_clause = "WHERE (?1 IS NULL OR LOWER(d.status) = ?1)
               AND (?2 IS NULL OR (
                   LOWER(d.id) LIKE ?2 ESCAPE '\\'
                   OR LOWER(COALESCE(d.vendor, '')) LIKE ?2 ESCAPE '\\'
                   OR LOWER(d.hostnames) LIKE ?2 ESCAPE '\\'
                   OR EXISTS (
                       SELECT 1 FROM addresses a
                       WHERE a.device_id = d.id
                         AND (
                             LOWER(a.ip) LIKE ?2 ESCAPE '\\'
                             OR LOWER(COALESCE(a.mac, '')) LIKE ?2 ESCAPE '\\'
                         )
                   )
               ))";

        let count_sql = format!("SELECT COUNT(*) FROM devices d {where_clause}");
        let total_i64: i64 = self.conn.query_row(
            &count_sql,
            params![status_norm.as_deref(), search_pat.as_deref()],
            |r| r.get(0),
        )?;
        let total = total_i64.max(0) as usize;

        let list_sql = format!(
            "SELECT d.id, d.vendor, d.hostnames, d.status, d.first_seen, d.last_seen
             FROM devices d
             {where_clause}
             ORDER BY d.last_seen DESC, d.id ASC
             LIMIT ?3 OFFSET ?4"
        );
        let mut stmt = self.conn.prepare(&list_sql)?;
        let rows = stmt.query_map(
            params![
                status_norm.as_deref(),
                search_pat.as_deref(),
                limit as i64,
                offset as i64
            ],
            Self::map_device_row,
        )?;
        let items = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(DbError::Sqlite)?;
        Ok((items, total))
    }

    fn map_device_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DeviceRow> {
        Ok(DeviceRow {
            id: r.get(0)?,
            vendor: r.get(1)?,
            hostnames_json: r.get(2)?,
            status: r.get(3)?,
            first_seen_ms: r.get(4)?,
            last_seen_ms: r.get(5)?,
        })
    }

    fn map_event_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<EventRow> {
        Ok(EventRow {
            id: r.get(0)?,
            device_id: r.get(1)?,
            event_type: r.get(2)?,
            timestamp_ms: r.get(3)?,
            metadata_json: r.get(4)?,
        })
    }

    /// Load a single device by its Phase-3 ID.
    pub fn get_device(&self, id: &str) -> DbResult<DeviceRow> {
        self.conn
            .query_row(
                "SELECT id, vendor, hostnames, status, first_seen, last_seen
                 FROM devices WHERE id = ?1",
                params![id],
                Self::map_device_row,
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => DbError::NotFound(id.to_string()),
                other => DbError::Sqlite(other),
            })
    }

    /// Reconstruct all persisted devices (including IP/MAC addresses, hostnames, vendor,
    /// status, and timestamps) for topology building or monitor seeding.
    pub fn load_all_devices(&self) -> DbResult<Vec<Device>> {
        let rows = self.list_devices()?;
        let mut devices = Vec::with_capacity(rows.len());
        for row in rows {
            let addrs = self.list_addresses(&row.id)?;
            let iface = addrs.iter().find_map(|a| a.interface.clone());
            let mut dev = Device::new(row.id.clone(), iface, row.first_seen());
            dev.last_seen = row.last_seen();
            dev.vendor = row.vendor.clone();
            dev.status = match row.status.as_str() {
                "online" => DeviceStatus::Online,
                "offline" => DeviceStatus::Offline,
                _ => DeviceStatus::Unknown,
            };
            if let Ok(hostnames) = row.hostnames() {
                dev.hostnames = hostnames.into_iter().collect();
            }
            for addr in addrs {
                if let Ok(ip) = addr.ip.parse() {
                    dev.add_ip(ip);
                }
                if let Some(mac) = addr.mac {
                    dev.add_mac(mac);
                }
            }
            if let Ok(svcs) = self.list_services(&row.id) {
                for svc in svcs {
                    dev.add_service(svc.protocol, svc.port, svc.name);
                }
            }
            devices.push(dev);
        }
        Ok(devices)
    }

    /// List address history for a device.
    pub fn list_addresses(&self, device_id: &str) -> DbResult<Vec<AddressRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT device_id, ip, mac, interface, first_seen, last_seen
             FROM addresses WHERE device_id = ?1 ORDER BY last_seen DESC",
        )?;
        let rows = stmt.query_map(params![device_id], |r| {
            Ok(AddressRow {
                device_id: r.get(0)?,
                ip: r.get(1)?,
                mac: r.get(2)?,
                interface: r.get(3)?,
                first_seen_ms: r.get(4)?,
                last_seen_ms: r.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(DbError::Sqlite)
    }

    /// List recent events for a device (up to `limit`, newest first).
    pub fn list_events(&self, device_id: &str, limit: usize) -> DbResult<Vec<EventRow>> {
        self.list_events_paginated(device_id, limit, 0, false)
    }

    /// List recent events for a device with pagination and optional `changes_only` filtering.
    pub fn list_events_paginated(
        &self,
        device_id: &str,
        limit: usize,
        offset: usize,
        changes_only: bool,
    ) -> DbResult<Vec<EventRow>> {
        let sql = if changes_only {
            "SELECT id, device_id, event_type, timestamp, metadata
             FROM events WHERE device_id = ?1 AND event_type != 'observed'
             ORDER BY timestamp DESC, id DESC LIMIT ?2 OFFSET ?3"
        } else {
            "SELECT id, device_id, event_type, timestamp, metadata
             FROM events WHERE device_id = ?1
             ORDER BY timestamp DESC, id DESC LIMIT ?2 OFFSET ?3"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(
            params![device_id, limit as i64, offset as i64],
            Self::map_event_row,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(DbError::Sqlite)
    }

    /// List recent events across all devices (up to `limit`, newest first).
    pub fn list_all_events(&self, limit: usize) -> DbResult<Vec<EventRow>> {
        self.list_all_events_paginated(limit, 0, false)
    }

    /// List recent events across all devices with pagination and optional `changes_only` filtering.
    pub fn list_all_events_paginated(
        &self,
        limit: usize,
        offset: usize,
        changes_only: bool,
    ) -> DbResult<Vec<EventRow>> {
        let sql = if changes_only {
            "SELECT id, device_id, event_type, timestamp, metadata
             FROM events WHERE event_type != 'observed'
             ORDER BY timestamp DESC, id DESC LIMIT ?1 OFFSET ?2"
        } else {
            "SELECT id, device_id, event_type, timestamp, metadata
             FROM events
             ORDER BY timestamp DESC, id DESC LIMIT ?1 OFFSET ?2"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![limit as i64, offset as i64], Self::map_event_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(DbError::Sqlite)
    }

    /// Insert an arbitrary event.
    pub fn insert_event(
        &mut self,
        device_id: Option<&str>,
        event_type: &str,
        timestamp_ms: i64,
        metadata: &serde_json::Value,
    ) -> DbResult<()> {
        self.conn.execute(
            "INSERT INTO events (device_id, event_type, timestamp, metadata)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                device_id,
                event_type,
                timestamp_ms,
                serde_json::to_string(metadata)?,
            ],
        )?;
        Ok(())
    }

    /// List services associated with a device.
    pub fn list_services(&self, device_id: &str) -> DbResult<Vec<ServiceRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, device_id, protocol, port, name, first_seen, last_seen
             FROM services WHERE device_id = ?1 ORDER BY port ASC",
        )?;
        let rows = stmt.query_map(params![device_id], |r| {
            let port: i64 = r.get(3)?;
            Ok(ServiceRow {
                id: r.get(0)?,
                device_id: r.get(1)?,
                protocol: r.get(2)?,
                port: port as u16,
                name: r.get(4)?,
                first_seen_ms: r.get(5)?,
                last_seen_ms: r.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(DbError::Sqlite)
    }
}

// ---------------------------------------------------------------------------
// XDG-aware default path
// ---------------------------------------------------------------------------

/// Returns the default database path following XDG conventions:
/// `$XDG_DATA_HOME/wifi-netmapper/devices.db`
/// or `~/.local/share/wifi-netmapper/devices.db` if XDG_DATA_HOME is unset.
pub fn default_db_path() -> PathBuf {
    let base = std::env::var("XDG_DATA_HOME")
        .ok()
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/share"))
        })
        .unwrap_or_else(|| PathBuf::from(".local/share"));
    base.join("wifi-netmapper").join("devices.db")
}

fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            c => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use fingerprint::FingerprintEngine;
    use scanner::device::{Device, DeviceStatus};
    use std::net::Ipv4Addr;
    use std::time::{Duration, SystemTime};
    use tempfile::NamedTempFile;

    fn make_device(id: &str, ip: Ipv4Addr) -> Device {
        let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut d = Device::new(id.to_string(), Some("eth0".to_string()), ts);
        d.add_ip(ip);
        d.status = DeviceStatus::Online;
        d
    }

    // 1. Database initialization
    #[test]
    fn test_01_init_in_memory() {
        let store = DeviceStore::open_in_memory();
        assert!(store.is_ok(), "In-memory DB should open cleanly");
        let store = store.unwrap();
        assert_eq!(store.schema_version().unwrap(), 1);
    }

    // 2. Migration application
    #[test]
    fn test_02_migration_applies_schema() {
        let store = DeviceStore::open_in_memory().unwrap();
        let result = store.list_devices();
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
        assert_eq!(store.schema_version().unwrap(), 1);
    }

    // 3. Reopening an existing database
    #[test]
    fn test_03_reopen_file_db() {
        let tmp = NamedTempFile::new().unwrap();
        let path = tmp.path().to_path_buf();
        {
            let mut store = DeviceStore::open(&path).unwrap();
            let d = make_device("mac:aa:bb:cc:dd:ee:ff", Ipv4Addr::new(10, 0, 0, 1));
            store.upsert_device(&d).unwrap();
        }
        // Re-open
        let store2 = DeviceStore::open(&path).unwrap();
        let devs = store2.list_devices().unwrap();
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].id, "mac:aa:bb:cc:dd:ee:ff");
    }

    // 4. Migration idempotency
    #[test]
    fn test_04_migration_idempotent() {
        let tmp = NamedTempFile::new().unwrap();
        let path = tmp.path().to_path_buf();
        // Open twice — migrations must not fail on second open
        DeviceStore::open(&path).unwrap();
        let mut store = DeviceStore::open(&path).unwrap();
        assert!(
            store.apply_migrations().is_ok(),
            "apply_migrations should be idempotent"
        );
        assert_eq!(store.schema_version().unwrap(), 1);
    }

    // 5. Upserting a new device
    #[test]
    fn test_05_upsert_new_device() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("mac:11:22:33:44:55:66", Ipv4Addr::new(192, 168, 1, 1));
        store.upsert_device(&d).unwrap();
        let devs = store.list_devices().unwrap();
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].status, "online");
    }

    // 6. Updating an existing device
    #[test]
    fn test_06_update_existing_device() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d1 = make_device("mac:11:22:33:44:55:66", Ipv4Addr::new(192, 168, 1, 1));
        store.upsert_device(&d1).unwrap();

        let mut d2 = make_device("mac:11:22:33:44:55:66", Ipv4Addr::new(192, 168, 1, 1));
        d2.vendor = Some("Acme Corp".to_string());
        store.upsert_device(&d2).unwrap();

        let devs = store.list_devices().unwrap();
        assert_eq!(devs.len(), 1, "Should still be one device after update");
        assert_eq!(devs[0].vendor.as_deref(), Some("Acme Corp"));
    }

    // 7. Stable device ID preservation
    #[test]
    fn test_07_stable_device_id() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("mac:de:ad:be:ef:00:01", Ipv4Addr::new(10, 0, 0, 2));
        store.upsert_device(&d).unwrap();
        let row = store.get_device("mac:de:ad:be:ef:00:01").unwrap();
        assert_eq!(row.id, "mac:de:ad:be:ef:00:01");
    }

    // 8. Earliest first_seen is preserved
    #[test]
    fn test_08_earliest_first_seen_preserved() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let early = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let late = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000);

        let mut d1 = Device::new("mac:aa:bb:cc:dd:ee:01".to_string(), None, late);
        d1.add_ip(Ipv4Addr::new(10, 0, 0, 1));
        store.upsert_device(&d1).unwrap();

        let mut d2 = Device::new("mac:aa:bb:cc:dd:ee:01".to_string(), None, early);
        d2.add_ip(Ipv4Addr::new(10, 0, 0, 1));
        store.upsert_device(&d2).unwrap();

        let row = store.get_device("mac:aa:bb:cc:dd:ee:01").unwrap();
        assert_eq!(
            row.first_seen_ms,
            system_time_to_ms(early).unwrap(),
            "first_seen must remain the earliest timestamp"
        );
    }

    // 9. Latest last_seen is preserved
    #[test]
    fn test_09_latest_last_seen_preserved() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let early = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let late = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000);

        let mut d1 = Device::new("mac:aa:bb:cc:dd:ee:02".to_string(), None, early);
        d1.add_ip(Ipv4Addr::new(10, 0, 0, 2));
        store.upsert_device(&d1).unwrap();

        let mut d2 = Device::new("mac:aa:bb:cc:dd:ee:02".to_string(), None, late);
        d2.add_ip(Ipv4Addr::new(10, 0, 0, 2));
        store.upsert_device(&d2).unwrap();

        let row = store.get_device("mac:aa:bb:cc:dd:ee:02").unwrap();
        assert_eq!(
            row.last_seen_ms,
            system_time_to_ms(late).unwrap(),
            "last_seen must remain the latest timestamp"
        );
    }

    // 10. Duplicate address prevention
    #[test]
    fn test_10_duplicate_address_prevention() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("mac:11:22:33:44:55:77", Ipv4Addr::new(10, 0, 0, 5));
        store.upsert_device(&d).unwrap();
        store.upsert_device(&d).unwrap(); // second identical upsert

        let addrs = store.list_addresses("mac:11:22:33:44:55:77").unwrap();
        assert_eq!(
            addrs.len(),
            1,
            "Duplicate IPs must not create duplicate address rows"
        );
    }

    // 11. Multiple IP addresses for one device
    #[test]
    fn test_11_multiple_ips() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut d = Device::new("mac:11:22:33:44:55:88".to_string(), None, ts);
        d.add_ip(Ipv4Addr::new(10, 0, 0, 10));
        d.add_ip(Ipv4Addr::new(10, 0, 0, 11));
        d.add_ip(Ipv4Addr::new(10, 0, 0, 12));
        store.upsert_device(&d).unwrap();

        let addrs = store.list_addresses("mac:11:22:33:44:55:88").unwrap();
        assert_eq!(addrs.len(), 3);
    }

    // 12. MAC/interface association persistence
    #[test]
    fn test_12_mac_and_interface_association() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut d = Device::new(
            "mac:aa:bb:cc:01:02:03".to_string(),
            Some("wlan0".to_string()),
            ts,
        );
        d.add_ip(Ipv4Addr::new(172, 16, 0, 1));
        d.add_mac("aa:bb:cc:01:02:03".to_string());
        store.upsert_device(&d).unwrap();

        let addrs = store.list_addresses("mac:aa:bb:cc:01:02:03").unwrap();
        assert_eq!(addrs[0].mac.as_deref(), Some("aa:bb:cc:01:02:03"));
        assert_eq!(addrs[0].interface.as_deref(), Some("wlan0"));
    }

    // 13. Optional vendor handling
    #[test]
    fn test_13_optional_vendor() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("ip:10.0.0.1", Ipv4Addr::new(10, 0, 0, 1));
        store.upsert_device(&d).unwrap();
        let row = store.get_device("ip:10.0.0.1").unwrap();
        assert!(row.vendor.is_none(), "Vendor should be None when not set");

        // Update with vendor
        let mut d2 = make_device("ip:10.0.0.1", Ipv4Addr::new(10, 0, 0, 1));
        d2.vendor = Some("Apple Inc.".to_string());
        store.upsert_device(&d2).unwrap();
        let row2 = store.get_device("ip:10.0.0.1").unwrap();
        assert_eq!(row2.vendor.as_deref(), Some("Apple Inc."));

        // Subsequent update without vendor does not erase existing vendor
        let d3 = make_device("ip:10.0.0.1", Ipv4Addr::new(10, 0, 0, 1));
        store.upsert_device(&d3).unwrap();
        let row3 = store.get_device("ip:10.0.0.1").unwrap();
        assert_eq!(row3.vendor.as_deref(), Some("Apple Inc."));
    }

    // 14. Multiple hostname preservation (including multi-scan union)
    #[test]
    fn test_14_multiple_hostnames() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut d = Device::new("mac:fe:dc:ba:09:87:65".to_string(), None, ts);
        d.add_ip(Ipv4Addr::new(10, 1, 1, 1));
        d.hostnames.insert("router.local".to_string());
        d.hostnames.insert("gateway".to_string());
        store.upsert_device(&d).unwrap();

        let row = store.get_device("mac:fe:dc:ba:09:87:65").unwrap();
        let mut hs = row.hostnames().unwrap();
        hs.sort();
        assert_eq!(hs, vec!["gateway", "router.local"]);

        // A subsequent scan discovers a new hostname — both previous and new must be preserved
        let mut d2 = Device::new("mac:fe:dc:ba:09:87:65".to_string(), None, ts);
        d2.add_ip(Ipv4Addr::new(10, 1, 1, 1));
        d2.hostnames.insert("core-switch".to_string());
        store.upsert_device(&d2).unwrap();

        let row2 = store.get_device("mac:fe:dc:ba:09:87:65").unwrap();
        let mut hs2 = row2.hostnames().unwrap();
        hs2.sort();
        assert_eq!(hs2, vec!["core-switch", "gateway", "router.local"]);
    }

    // 15. Device retrieval by ID
    #[test]
    fn test_15_get_device_by_id() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("mac:ca:fe:00:00:00:01", Ipv4Addr::new(10, 0, 0, 99));
        store.upsert_device(&d).unwrap();
        let row = store.get_device("mac:ca:fe:00:00:00:01").unwrap();
        assert_eq!(row.id, "mac:ca:fe:00:00:00:01");
    }

    // 16. Listing persisted devices
    #[test]
    fn test_16_list_devices() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        store
            .upsert_device(&make_device(
                "mac:11:11:11:11:11:11",
                Ipv4Addr::new(10, 0, 0, 1),
            ))
            .unwrap();
        store
            .upsert_device(&make_device(
                "mac:22:22:22:22:22:22",
                Ipv4Addr::new(10, 0, 0, 2),
            ))
            .unwrap();
        let devs = store.list_devices().unwrap();
        assert_eq!(devs.len(), 2);
    }

    // 17. Address history retrieval
    #[test]
    fn test_17_address_history() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut d = Device::new("mac:ab:cd:ef:12:34:56".to_string(), None, ts);
        d.add_ip(Ipv4Addr::new(192, 168, 1, 10));
        d.add_ip(Ipv4Addr::new(192, 168, 1, 11));
        store.upsert_device(&d).unwrap();

        let addrs = store.list_addresses("mac:ab:cd:ef:12:34:56").unwrap();
        assert_eq!(addrs.len(), 2);
        assert!(addrs.iter().any(|a| a.ip == "192.168.1.10"));
        assert!(addrs.iter().any(|a| a.ip == "192.168.1.11"));
    }

    // 18. Event insertion and retrieval
    #[test]
    fn test_18_events() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("mac:99:88:77:66:55:44", Ipv4Addr::new(10, 0, 0, 3));
        store.upsert_device(&d).unwrap(); // inserts an 'observed' event

        let events = store.list_events("mac:99:88:77:66:55:44", 10).unwrap();
        assert!(!events.is_empty());
        assert_eq!(events[0].event_type, "observed");

        let meta = events[0].metadata().unwrap();
        assert_eq!(meta["ip_count"], 1);

        // Test insert_event and list_all_events
        store
            .insert_event(
                Some("mac:99:88:77:66:55:44"),
                "custom_event",
                1_700_000_100_000,
                &serde_json::json!({"action": "test"}),
            )
            .unwrap();
        let all_events = store.list_all_events(10).unwrap();
        assert_eq!(all_events.len(), 2);
        assert_eq!(all_events[0].event_type, "custom_event");
    }

    // 19. Foreign-key enforcement
    #[test]
    fn test_19_foreign_key_enforcement() {
        let store = DeviceStore::open_in_memory().unwrap();
        // Attempt to insert address for non-existent device — must fail
        let result = store.conn.execute(
            "INSERT INTO addresses (device_id, ip, first_seen, last_seen)
             VALUES ('nonexistent', '1.2.3.4', 0, 0)",
            [],
        );
        assert!(result.is_err(), "Foreign-key violation must be rejected");
    }

    // 20. Transaction rollback after simulated failure
    #[test]
    fn test_20_transaction_rollback() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("mac:00:11:22:33:44:55", Ipv4Addr::new(10, 0, 0, 100));
        store.upsert_device(&d).unwrap();

        // Begin a transaction, do some work, then explicitly roll it back
        {
            let tx = store.conn.transaction().unwrap();
            tx.execute(
                "UPDATE devices SET vendor = 'Rollback Corp' WHERE id = ?1",
                params!["mac:00:11:22:33:44:55"],
            )
            .unwrap();
            // Roll back instead of committing
            tx.rollback().unwrap();
        }

        let row = store.get_device("mac:00:11:22:33:44:55").unwrap();
        assert!(row.vendor.is_none(), "Vendor should be None after rollback");
    }

    // 21. Invalid database path error handling
    #[test]
    fn test_21_invalid_path() {
        let very_deep = PathBuf::from("/proc/self/mem/db/cannot/exist/db.sqlite");
        let result = DeviceStore::open(&very_deep);
        // Must not panic. Whether it errors or not depends on OS/permissions.
        let _ = result;
    }

    // 22. Empty database behavior
    #[test]
    fn test_22_empty_database() {
        let store = DeviceStore::open_in_memory().unwrap();
        let devs = store.list_devices().unwrap();
        assert!(devs.is_empty());
        let err = store.get_device("nonexistent");
        assert!(matches!(err, Err(DbError::NotFound(_))));
    }

    // 23. Persistence across closing and reopening
    #[test]
    fn test_23_persistence_across_reopen() {
        let tmp = NamedTempFile::new().unwrap();
        let path = tmp.path().to_path_buf();

        let expected_id = "mac:de:ad:00:00:be:ef";
        {
            let mut store = DeviceStore::open(&path).unwrap();
            let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
            let mut d = Device::new(expected_id.to_string(), None, ts);
            d.add_ip(Ipv4Addr::new(10, 0, 0, 200));
            d.vendor = Some("Test Vendor".to_string());
            store.upsert_device(&d).unwrap();
        } // connection closes here

        {
            let store = DeviceStore::open(&path).unwrap();
            let row = store.get_device(expected_id).unwrap();
            assert_eq!(row.id, expected_id);
            assert_eq!(row.vendor.as_deref(), Some("Test Vendor"));
        }
    }

    // 24. Timestamp safety and civil conversion
    #[test]
    fn test_24_timestamp_safety() {
        // Negative ms should not panic
        let t_neg = ms_to_system_time(-500);
        assert_eq!(t_neg, SystemTime::UNIX_EPOCH);

        // Huge ms should not panic
        let t_huge = ms_to_system_time(i64::MAX);
        assert!(t_huge >= SystemTime::UNIX_EPOCH);

        // Normal conversion
        let formatted = format_timestamp_utc(1_700_000_000_000);
        assert_eq!(formatted, "2023-11-14 22:13:20 UTC");

        let formatted_epoch = format_timestamp_utc(0);
        assert_eq!(formatted_epoch, "1970-01-01 00:00:00 UTC");

        let formatted_neg = format_timestamp_utc(-1000);
        assert_eq!(formatted_neg, "1970-01-01 00:00:00 UTC");
    }

    // 25. Services schema readiness and isolation
    #[test]
    fn test_25_services_schema_readiness() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("mac:11:22:33:00:00:01", Ipv4Addr::new(10, 0, 0, 1));
        store.upsert_device(&d).unwrap();

        // Querying services returns empty without errors
        let services = store.list_services("mac:11:22:33:00:00:01").unwrap();
        assert!(services.is_empty());

        // Can insert and query a service row directly
        store
            .conn
            .execute(
                "INSERT INTO services (device_id, protocol, port, name, first_seen, last_seen)
                 VALUES (?1, 'tcp', 80, 'http', 1000, 2000)",
                params!["mac:11:22:33:00:00:01"],
            )
            .unwrap();

        let services = store.list_services("mac:11:22:33:00:00:01").unwrap();
        assert_eq!(services.len(), 1);
        assert_eq!(services[0].protocol, "tcp");
        assert_eq!(services[0].port, 80);
        assert_eq!(services[0].name.as_deref(), Some("http"));

        // Unique constraint on (device_id, protocol, port)
        let dup = store.conn.execute(
            "INSERT INTO services (device_id, protocol, port, name, first_seen, last_seen)
             VALUES (?1, 'tcp', 80, 'http', 1000, 2000)",
            params!["mac:11:22:33:00:00:01"],
        );
        assert!(dup.is_err(), "Duplicate service must be rejected");
    }

    // 26. Regression test: Unresolved hostnames remain empty through fingerprinting, persistence, and retrieval
    #[tokio::test]
    async fn test_26_unresolved_hostnames_remain_empty_through_pipeline() {
        let engine = FingerprintEngine::new().with_resolver(|_| None);

        let test_ips = [
            Ipv4Addr::new(192, 168, 1, 100),
            Ipv4Addr::new(10, 144, 218, 18),
        ];

        let mut store = DeviceStore::open_in_memory().unwrap();

        for ip in test_ips {
            let id = format!("ip:{ip}");
            let mut dev = Device::new(id.clone(), None, SystemTime::now());
            dev.add_ip(ip);

            // 1. Initial state: hostnames collection must be empty
            assert!(dev.hostnames.is_empty());

            // 2. Through fingerprinting: unresolved reverse DNS returns None; hostnames must remain empty
            let fingerprinted = engine.fingerprint(dev).await;
            assert!(
                fingerprinted.hostnames.is_empty(),
                "Fingerprinted device must preserve an empty hostname collection when reverse DNS returns no result"
            );

            // 3. Through persistence: upsert into SQLite
            store.upsert_device(&fingerprinted).unwrap();

            // 4. Through retrieval: loaded device must retain empty hostnames
            let retrieved = store.get_device(&id).unwrap();
            let hostnames = retrieved.hostnames().unwrap();
            assert!(
                hostnames.is_empty(),
                "Retrieved device hostnames must remain empty for unresolved reverse DNS"
            );
            assert_eq!(
                retrieved.hostnames_json, "[]",
                "SQLite hostnames column must store empty JSON array '[]'"
            );
            assert!(
                !hostnames.contains(&"Anonymous".to_string()),
                "Fabricated hostname 'Anonymous' must never be persisted or retrieved"
            );
        }

        // Also verify via list_devices
        let devices = store.list_devices().unwrap();
        assert_eq!(devices.len(), 2);
        for row in devices {
            assert!(row.hostnames().unwrap().is_empty());
            assert_eq!(row.hostnames_json, "[]");
        }
    }

    // 27. Regression test: Address timestamp monotonicity with out-of-order observations
    #[test]
    fn test_27_address_timestamp_monotonicity_out_of_order() {
        let mut store = DeviceStore::open_in_memory().unwrap();

        let t1_early = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let t2_mid_early = SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000);
        let t3_mid_late = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000);
        let t4_late = SystemTime::UNIX_EPOCH + Duration::from_secs(3_000_000);

        let device_id = "mac:aa:bb:cc:dd:ee:99";
        let test_ip = Ipv4Addr::new(10, 144, 218, 18);

        // 1. Insert newer observation first:
        // first_seen = t3_mid_late, last_seen = t4_late
        let mut d_newer = Device::new(
            device_id.to_string(),
            Some("wlan0".to_string()),
            t3_mid_late,
        );
        d_newer.add_ip(test_ip);
        d_newer.add_mac("aa:bb:cc:dd:ee:99".to_string());
        d_newer.update_timestamps(t4_late);
        store.upsert_device(&d_newer).unwrap();

        let addrs1 = store.list_addresses(device_id).unwrap();
        assert_eq!(addrs1.len(), 1);
        assert_eq!(addrs1[0].ip, test_ip.to_string());
        assert_eq!(
            addrs1[0].first_seen_ms,
            system_time_to_ms(t3_mid_late).unwrap()
        );
        assert_eq!(addrs1[0].last_seen_ms, system_time_to_ms(t4_late).unwrap());

        // 2. Insert older observation second for the same (device_id, ip):
        // first_seen = t1_early, last_seen = t2_mid_early
        let mut d_older = Device::new(device_id.to_string(), Some("wlan0".to_string()), t1_early);
        d_older.add_ip(test_ip);
        d_older.add_mac("aa:bb:cc:dd:ee:99".to_string());
        d_older.update_timestamps(t2_mid_early);
        store.upsert_device(&d_older).unwrap();

        let addrs2 = store.list_addresses(device_id).unwrap();
        assert_eq!(addrs2.len(), 1, "Duplicate address row must not be created");
        assert_eq!(addrs2[0].ip, test_ip.to_string());
        // Verify first_seen remains the minimum across all observations
        assert_eq!(
            addrs2[0].first_seen_ms,
            system_time_to_ms(t1_early).unwrap(),
            "first_seen must remain the minimum timestamp across all observations (including older arriving after newer)"
        );
        // Verify last_seen remains the maximum across all observations
        assert_eq!(
            addrs2[0].last_seen_ms,
            system_time_to_ms(t4_late).unwrap(),
            "last_seen must remain the maximum timestamp across all observations"
        );

        // Also check device-level timestamps
        let dev_row = store.get_device(device_id).unwrap();
        assert_eq!(dev_row.first_seen_ms, system_time_to_ms(t1_early).unwrap());
        assert_eq!(dev_row.last_seen_ms, system_time_to_ms(t4_late).unwrap());
    }

    // 28. Paginated device and event queries + changes_only filter
    #[test]
    fn test_28_paginated_queries_and_changes_filter() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let t1 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let t2 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_010);
        let t3 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_020);

        let mut d1 = Device::new("mac:00:00:00:00:00:01".to_string(), None, t1);
        d1.add_ip(Ipv4Addr::new(10, 0, 0, 1));
        let mut d2 = Device::new("mac:00:00:00:00:00:02".to_string(), None, t2);
        d2.add_ip(Ipv4Addr::new(10, 0, 0, 2));
        let mut d3 = Device::new("mac:00:00:00:00:00:03".to_string(), None, t3);
        d3.add_ip(Ipv4Addr::new(10, 0, 0, 3));

        store.upsert_device(&d1).unwrap();
        store.upsert_device(&d2).unwrap();
        store.upsert_device(&d3).unwrap();

        assert_eq!(store.count_devices().unwrap(), 3);
        let page1 = store.list_devices_paginated(2, 0).unwrap();
        assert_eq!(page1.len(), 2);
        assert_eq!(page1[0].id, "mac:00:00:00:00:00:03");
        assert_eq!(page1[1].id, "mac:00:00:00:00:00:02");

        let page2 = store.list_devices_paginated(2, 2).unwrap();
        assert_eq!(page2.len(), 1);
        assert_eq!(page2[0].id, "mac:00:00:00:00:00:01");

        // Insert a semantic change event for d1
        store
            .insert_event(
                Some("mac:00:00:00:00:00:01"),
                "device_first_observed",
                1_000_030_000,
                &serde_json::json!({"vendor": null}),
            )
            .unwrap();

        let all = store.list_all_events_paginated(10, 0, false).unwrap();
        assert_eq!(all.len(), 4);
        let changes_only = store.list_all_events_paginated(10, 0, true).unwrap();
        assert_eq!(changes_only.len(), 1);
        assert_eq!(changes_only[0].event_type, "device_first_observed");

        let dev_events_all = store
            .list_events_paginated("mac:00:00:00:00:00:01", 10, 0, false)
            .unwrap();
        assert_eq!(dev_events_all.len(), 2);
        let dev_events_changes = store
            .list_events_paginated("mac:00:00:00:00:00:01", 10, 0, true)
            .unwrap();
        assert_eq!(dev_events_changes.len(), 1);
    }

    // 29. Reconstruct persisted devices for topology/monitoring
    #[test]
    fn test_29_load_all_devices() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut d = Device::new(
            "mac:aa:bb:cc:dd:ee:01".to_string(),
            Some("wlan0".to_string()),
            ts,
        );
        d.add_ip(Ipv4Addr::new(192, 168, 1, 10));
        d.add_mac("aa:bb:cc:dd:ee:01".to_string());
        d.hostnames.insert("nas.local".to_string());
        d.vendor = Some("Synology".to_string());
        d.status = DeviceStatus::Online;
        store.upsert_device_record(&d).unwrap();

        let loaded = store.load_all_devices().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "mac:aa:bb:cc:dd:ee:01");
        assert_eq!(loaded[0].interface.as_deref(), Some("wlan0"));
        assert_eq!(loaded[0].vendor.as_deref(), Some("Synology"));
        assert_eq!(loaded[0].status, DeviceStatus::Online);
        assert!(
            loaded[0]
                .ip_addresses
                .contains(&Ipv4Addr::new(192, 168, 1, 10))
        );
        assert!(loaded[0].mac_addresses.contains("aa:bb:cc:dd:ee:01"));
        assert!(loaded[0].hostnames.contains("nas.local"));
    }

    // 30. Query devices with status filter, text search, and pagination
    #[test]
    fn test_30_query_devices_filter_search_and_pagination() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let ts1 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let ts2 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_010);
        let ts3 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_020);

        let mut d1 = Device::new("mac:aa:bb:cc:00:00:01".to_string(), None, ts1);
        d1.add_ip(Ipv4Addr::new(10, 0, 0, 10));
        d1.add_mac("aa:bb:cc:00:00:01".to_string());
        d1.vendor = Some("Synology".to_string());
        d1.hostnames.insert("nas.local".to_string());
        d1.status = DeviceStatus::Online;

        let mut d2 = Device::new("mac:aa:bb:cc:00:00:02".to_string(), None, ts2);
        d2.add_ip(Ipv4Addr::new(10, 0, 0, 20));
        d2.add_mac("aa:bb:cc:00:00:02".to_string());
        d2.vendor = Some("Apple".to_string());
        d2.hostnames.insert("macbook.local".to_string());
        d2.status = DeviceStatus::Unknown;

        let mut d3 = Device::new("ip:10.0.0.99".to_string(), None, ts3);
        d3.add_ip(Ipv4Addr::new(10, 0, 0, 99));
        d3.status = DeviceStatus::Online;

        store.upsert_device_record(&d1).unwrap();
        store.upsert_device_record(&d2).unwrap();
        store.upsert_device_record(&d3).unwrap();

        // Filter by status
        let (online, online_total) = store.query_devices(Some("online"), None, 10, 0).unwrap();
        assert_eq!(online_total, 2);
        assert_eq!(online.len(), 2);

        let (unknown, unknown_total) = store.query_devices(Some("unknown"), None, 10, 0).unwrap();
        assert_eq!(unknown_total, 1);
        assert_eq!(unknown[0].id, "mac:aa:bb:cc:00:00:02");

        // Search by vendor, hostname, IP, MAC, and ID
        let (by_vendor, _) = store.query_devices(None, Some("synology"), 10, 0).unwrap();
        assert_eq!(by_vendor.len(), 1);
        assert_eq!(by_vendor[0].id, "mac:aa:bb:cc:00:00:01");

        let (by_host, _) = store.query_devices(None, Some("macbook"), 10, 0).unwrap();
        assert_eq!(by_host.len(), 1);
        assert_eq!(by_host[0].id, "mac:aa:bb:cc:00:00:02");

        let (by_ip, _) = store.query_devices(None, Some("10.0.0.99"), 10, 0).unwrap();
        assert_eq!(by_ip.len(), 1);
        assert_eq!(by_ip[0].id, "ip:10.0.0.99");

        // Combined status + pagination
        let (paged, paged_total) = store.query_devices(Some("online"), None, 1, 1).unwrap();
        assert_eq!(paged_total, 2);
        assert_eq!(paged.len(), 1);
        assert_eq!(paged[0].id, "mac:aa:bb:cc:00:00:01");

        // Mark d1 offline and verify persisted status filtering + load_all_devices
        store
            .update_device_status("mac:aa:bb:cc:00:00:01", DeviceStatus::Offline)
            .unwrap();
        let (offline, offline_total) = store.query_devices(Some("offline"), None, 10, 0).unwrap();
        assert_eq!(offline_total, 1);
        assert_eq!(offline[0].id, "mac:aa:bb:cc:00:00:01");
        assert_eq!(offline[0].status, "offline");

        let (offline_search, offline_search_total) = store
            .query_devices(Some("offline"), Some("synology"), 10, 0)
            .unwrap();
        assert_eq!(offline_search_total, 1);
        assert_eq!(offline_search[0].id, "mac:aa:bb:cc:00:00:01");

        let reloaded = store.load_all_devices().unwrap();
        let d1_loaded = reloaded
            .iter()
            .find(|d| d.id == "mac:aa:bb:cc:00:00:01")
            .unwrap();
        assert_eq!(d1_loaded.status, DeviceStatus::Offline);
    }

    #[test]
    fn test_31_upsert_services_and_wal_mode() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("wal_services.db");
        let mut store = DeviceStore::open(&db_path).unwrap();

        let mode: String = store
            .conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");

        let mut d = make_device("mac:00:11:22:33:44:55", Ipv4Addr::new(10, 0, 0, 50));
        d.add_service("tcp", 80, Some("http".to_string()));
        d.add_service("tcp", 22, Some("ssh".to_string()));
        store.upsert_device(&d).unwrap();

        let mut d_update = make_device("mac:00:11:22:33:44:55", Ipv4Addr::new(10, 0, 0, 50));
        d_update.add_service("tcp", 80, None);
        d_update.add_service("udp", 5353, Some("mdns".to_string()));
        store.upsert_device(&d_update).unwrap();

        let svcs = store.list_services("mac:00:11:22:33:44:55").unwrap();
        assert_eq!(svcs.len(), 3);
        assert_eq!(svcs[0].port, 22);
        assert_eq!(svcs[0].name.as_deref(), Some("ssh"));
        assert_eq!(svcs[1].port, 80);
        assert_eq!(svcs[1].name.as_deref(), Some("http"));
        assert_eq!(svcs[2].port, 5353);
        assert_eq!(svcs[2].protocol, "udp");
    }
}
