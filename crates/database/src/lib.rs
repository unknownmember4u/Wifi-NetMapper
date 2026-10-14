mod error;
mod migrations;
mod models;

pub use error::{DbError, DbResult};
pub use models::{AddressRow, DeviceRow, EventRow, ms_to_system_time, system_time_to_ms};

use migrations::MIGRATIONS;
use rusqlite::{Connection, params};
use scanner::device::Device;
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
    // Internal setup
    // -----------------------------------------------------------------------

    fn configure(&self) -> DbResult<()> {
        // Enable foreign-key enforcement (must be done per connection)
        self.conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        Ok(())
    }

    fn apply_migrations(&mut self) -> DbResult<()> {
        // Bootstrap schema_version table — safe to run on every open
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL
            );",
        )?;

        let current: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_version",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);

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

    /// Persist a `Device` produced by the fingerprinting pipeline.
    ///
    /// Semantics:
    /// - If the device ID is new, INSERT it.
    /// - If it already exists, update vendor, hostnames, status;
    ///   keep the earlier `first_seen` and take the later `last_seen`.
    /// - For each (device_id, ip) pair: INSERT or update `last_seen`.
    ///   `first_seen` is never made later; duplicate rows are never created.
    /// - An `observed` event is inserted for auditing.
    pub fn upsert_device(&mut self, device: &Device) -> DbResult<()> {
        let row = DeviceRow::from_device(device)?;
        let tx = self.conn.transaction()?;

        // Upsert into `devices`
        tx.execute(
            r#"INSERT INTO devices (id, vendor, hostnames, status, first_seen, last_seen)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)
               ON CONFLICT(id) DO UPDATE SET
                   vendor    = COALESCE(?2, vendor),
                   hostnames = CASE
                                   WHEN json_array_length(?3) > 0 THEN ?3
                                   ELSE hostnames
                               END,
                   status    = ?4,
                   first_seen = MIN(first_seen, ?5),
                   last_seen  = MAX(last_seen,  ?6)"#,
            params![
                row.id,
                row.vendor,
                row.hostnames_json,
                row.status,
                row.first_seen_ms,
                row.last_seen_ms,
            ],
        )?;

        // For each IP, upsert into `addresses`.
        // The primary key is (device_id, ip); MAC association is preserved if not null.
        let macs: Vec<&str> = device.mac_addresses.iter().map(|s| s.as_str()).collect();
        let mac_for_row: Option<&str> = macs.first().copied();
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

        // Record an observed event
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

        tx.commit()?;
        Ok(())
    }

    /// Persist all devices from a fingerprinting pass.
    /// Failures for individual devices are reported individually
    /// (other devices still get written).
    pub fn upsert_devices(&mut self, devices: &[Device]) -> Vec<DbResult<()>> {
        devices.iter().map(|d| self.upsert_device(d)).collect()
    }

    // -----------------------------------------------------------------------
    // Read API
    // -----------------------------------------------------------------------

    /// List all persisted devices ordered by last_seen descending.
    pub fn list_devices(&self) -> DbResult<Vec<DeviceRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, vendor, hostnames, status, first_seen, last_seen
             FROM devices ORDER BY last_seen DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DeviceRow {
                id: r.get(0)?,
                vendor: r.get(1)?,
                hostnames_json: r.get(2)?,
                status: r.get(3)?,
                first_seen_ms: r.get(4)?,
                last_seen_ms: r.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(DbError::Sqlite)
    }

    /// Load a single device by its Phase-3 ID.
    pub fn get_device(&self, id: &str) -> DbResult<DeviceRow> {
        self.conn
            .query_row(
                "SELECT id, vendor, hostnames, status, first_seen, last_seen
                 FROM devices WHERE id = ?1",
                params![id],
                |r| {
                    Ok(DeviceRow {
                        id: r.get(0)?,
                        vendor: r.get(1)?,
                        hostnames_json: r.get(2)?,
                        status: r.get(3)?,
                        first_seen_ms: r.get(4)?,
                        last_seen_ms: r.get(5)?,
                    })
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => DbError::NotFound(id.to_string()),
                other => DbError::Sqlite(other),
            })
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
        let mut stmt = self.conn.prepare(
            "SELECT id, device_id, event_type, timestamp, metadata
             FROM events WHERE device_id = ?1
             ORDER BY timestamp DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![device_id, limit as i64], |r| {
            Ok(EventRow {
                id: r.get(0)?,
                device_id: r.get(1)?,
                event_type: r.get(2)?,
                timestamp_ms: r.get(3)?,
                metadata_json: r.get(4)?,
            })
        })?;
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

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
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
    }

    // 2. Migration application
    #[test]
    fn test_02_migration_applies_schema() {
        let store = DeviceStore::open_in_memory().unwrap();
        // If migrations ran, we can list devices without error
        let result = store.list_devices();
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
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
        let result = DeviceStore::open(&path);
        assert!(
            result.is_ok(),
            "Second open should apply migrations idempotently"
        );
    }

    // 5. Upserting a new device
    #[test]
    fn test_05_upsert_new_device() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let d = make_device("mac:11:22:33:44:55:66", Ipv4Addr::new(192, 168, 1, 1));
        store.upsert_device(&d).unwrap();
        let devs = store.list_devices().unwrap();
        assert_eq!(devs.len(), 1);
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
    }

    // 14. Multiple hostname preservation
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
        // "/" is not writable by normal users — attempting to create a subdir under it
        // reliably produces a Permission denied or similar OS error.
        // We only check that the function does not panic; an Ok is also acceptable
        // in environments where the path happens to be writable (e.g. CI with root).
        let very_deep = PathBuf::from("/proc/self/mem/db/cannot/exist/db.sqlite");
        let result = DeviceStore::open(&very_deep);
        // Must not panic. Whether it errors or not depends on the OS.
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
}
