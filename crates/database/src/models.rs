use scanner::device::{Device, DeviceStatus};
use std::time::SystemTime;

use crate::error::{DbError, DbResult};

/// Unix milliseconds since epoch.  Chosen because:
/// - millisecond granularity matches typical scan cadence
/// - fits in i64 (safe until year 292 million AD)
/// - SQLite stores it as INTEGER for fast range queries
pub fn system_time_to_ms(t: SystemTime) -> DbResult<i64> {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .map_err(|e| DbError::Timestamp(e.to_string()))
}

pub fn ms_to_system_time(ms: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(ms as u64)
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
}
