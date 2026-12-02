use scanner::device::{Device, DeviceStatus};
use std::time::SystemTime;

use crate::error::{DbError, DbResult};

/// Unix milliseconds since epoch. Chosen because:
/// - millisecond granularity matches typical scan cadence
/// - fits in i64 (safe until year 292 million AD)
/// - SQLite stores it as INTEGER for fast range queries
pub fn system_time_to_ms(t: SystemTime) -> DbResult<i64> {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| DbError::Timestamp(e.to_string()))
        .and_then(|d| {
            let ms = d.as_millis();
            if ms > i64::MAX as u128 {
                Err(DbError::Timestamp("timestamp exceeds i64::MAX".to_string()))
            } else {
                Ok(ms as i64)
            }
        })
}

/// Convert Unix milliseconds to `SystemTime` without panicking.
/// Handles negative values and potential overflows safely.
pub fn ms_to_system_time(ms: i64) -> SystemTime {
    if ms < 0 {
        return SystemTime::UNIX_EPOCH;
    }
    SystemTime::UNIX_EPOCH
        .checked_add(std::time::Duration::from_millis(ms as u64))
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Helper converting days since Unix epoch to civil (year, month, day).
/// Based on Howard Hinnant's civil day algorithm.
fn days_to_civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u32;
    let yoe = (doe - doe / 1029 + doe / 1461 - doe / 36524) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// Format UTC millisecond timestamp as `YYYY-MM-DD HH:MM:SS UTC`.
pub fn format_timestamp_utc(ms: i64) -> String {
    if ms < 0 {
        return "1970-01-01 00:00:00 UTC".to_string();
    }
    let total_secs = ms / 1000;
    let days = total_secs / 86400;
    let secs_of_day = total_secs % 86400;
    let (y, m, d) = days_to_civil(days);
    let h = secs_of_day / 3600;
    let min = (secs_of_day % 3600) / 60;
    let s = secs_of_day % 60;
    format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02} UTC")
}

/// Row read from the `devices` table.
#[derive(Debug, Clone)]
pub struct DeviceRow {
    pub id: String,
    pub vendor: Option<String>,
    /// JSON array of hostname strings, e.g. `["router.local","gateway"]`
    pub hostnames_json: String,
    pub status: String,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
}

impl DeviceRow {
    pub fn from_device(device: &Device) -> DbResult<Self> {
        let hostnames: Vec<&str> = device.hostnames.iter().map(|s| s.as_str()).collect();
        let hostnames_json = serde_json::to_string(&hostnames)?;
        let status = match device.status {
            DeviceStatus::Online => "online",
            DeviceStatus::Offline => "offline",
            DeviceStatus::Unknown => "unknown",
        }
        .to_string();
        Ok(DeviceRow {
            id: device.id.clone(),
            vendor: device.vendor.clone(),
            hostnames_json,
            status,
            first_seen_ms: system_time_to_ms(device.first_seen)?,
            last_seen_ms: system_time_to_ms(device.last_seen)?,
        })
    }

    pub fn hostnames(&self) -> DbResult<Vec<String>> {
        let v: Vec<String> = serde_json::from_str(&self.hostnames_json)?;
        Ok(v)
    }

    pub fn first_seen(&self) -> SystemTime {
        ms_to_system_time(self.first_seen_ms)
    }

    pub fn last_seen(&self) -> SystemTime {
        ms_to_system_time(self.last_seen_ms)
    }
}

/// Row read from the `addresses` table.
#[derive(Debug, Clone)]
pub struct AddressRow {
    pub device_id: String,
    pub ip: String,
    pub mac: Option<String>,
    pub interface: Option<String>,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
}

impl AddressRow {
    pub fn first_seen(&self) -> SystemTime {
        ms_to_system_time(self.first_seen_ms)
    }

    pub fn last_seen(&self) -> SystemTime {
        ms_to_system_time(self.last_seen_ms)
    }
}

/// Row read from the `events` table.
#[derive(Debug, Clone)]
pub struct EventRow {
    pub id: i64,
    pub device_id: Option<String>,
    pub event_type: String,
    pub timestamp_ms: i64,
    pub metadata_json: String,
}

impl EventRow {
    pub fn timestamp(&self) -> SystemTime {
        ms_to_system_time(self.timestamp_ms)
    }

    pub fn metadata(&self) -> DbResult<serde_json::Value> {
        let v: serde_json::Value = serde_json::from_str(&self.metadata_json)?;
        Ok(v)
    }
}

/// Row read from the `services` table.
#[derive(Debug, Clone)]
pub struct ServiceRow {
    pub id: i64,
    pub device_id: String,
    pub protocol: String,
    pub port: u16,
    pub name: Option<String>,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
}

impl ServiceRow {
    pub fn first_seen(&self) -> SystemTime {
        ms_to_system_time(self.first_seen_ms)
    }

    pub fn last_seen(&self) -> SystemTime {
        ms_to_system_time(self.last_seen_ms)
    }
}
