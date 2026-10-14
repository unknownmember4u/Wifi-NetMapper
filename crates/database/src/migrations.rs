/// Versioned SQL migrations applied in order.
/// Each entry is (version, sql). Apply all with version > current schema_version.
/// The schema_version table itself is bootstrapped before any migration runs.
pub const MIGRATIONS: &[(i64, &str)] = &[(
    1,
    r#"
        CREATE TABLE IF NOT EXISTS devices (
            id          TEXT NOT NULL PRIMARY KEY,
            vendor      TEXT,
            hostnames   TEXT NOT NULL DEFAULT '[]',
            status      TEXT NOT NULL,
            first_seen  INTEGER NOT NULL,
            last_seen   INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS addresses (
            device_id   TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
            ip          TEXT NOT NULL,
            mac         TEXT,
            interface   TEXT,
            first_seen  INTEGER NOT NULL,
            last_seen   INTEGER NOT NULL,
            PRIMARY KEY (device_id, ip)
        );

        CREATE TABLE IF NOT EXISTS events (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            device_id   TEXT REFERENCES devices(id) ON DELETE SET NULL,
            event_type  TEXT NOT NULL,
            timestamp   INTEGER NOT NULL,
            metadata    TEXT NOT NULL DEFAULT '{}'
        );

        CREATE TABLE IF NOT EXISTS services (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            device_id   TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
            protocol    TEXT NOT NULL,
            port        INTEGER NOT NULL,
            name        TEXT,
            first_seen  INTEGER NOT NULL,
            last_seen   INTEGER NOT NULL,
            UNIQUE (device_id, protocol, port)
        );

        CREATE INDEX IF NOT EXISTS idx_devices_last_seen    ON devices   (last_seen);
        CREATE INDEX IF NOT EXISTS idx_addresses_device     ON addresses (device_id);
        CREATE INDEX IF NOT EXISTS idx_addresses_ip         ON addresses (ip);
        CREATE INDEX IF NOT EXISTS idx_addresses_last_seen  ON addresses (last_seen);
        CREATE INDEX IF NOT EXISTS idx_events_device        ON events    (device_id);
        CREATE INDEX IF NOT EXISTS idx_events_timestamp     ON events    (timestamp);
        CREATE INDEX IF NOT EXISTS idx_services_device      ON services  (device_id);
        "#,
)];
