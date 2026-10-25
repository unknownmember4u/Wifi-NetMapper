use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

/// High-level event types emitted by the monitoring engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitoringEventType {
    /// Device observed for the very first time.
    DeviceFirstObserved,
    /// Previously known device observed again after a period of absence.
    DeviceReobserved,
    /// Known device observed with modified attributes (new IPs, MACs, hostnames, or vendor).
    DeviceChanged,
    /// Device no longer observed across consecutive scans exceeding the missed-scan threshold.
    DeviceOffline,
}

impl MonitoringEventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DeviceFirstObserved => "device_first_observed",
            Self::DeviceReobserved => "device_reobserved",
            Self::DeviceChanged => "device_changed",
            Self::DeviceOffline => "device_offline",
        }
    }
}

/// Specific attribute change detected for a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change_type", content = "detail", rename_all = "snake_case")]
pub enum DeviceAttributeChange {
    IpAdded(Ipv4Addr),
    MacAdded(String),
    HostnameAdded(String),
    VendorDiscovered(String),
    VendorChanged { old: String, new: String },
}

/// A structured, timestamped monitoring event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitoringEvent {
    /// Stable Phase 3 device ID.
    pub device_id: String,
    /// Event category.
    pub event_type: MonitoringEventType,
    /// Unix millisecond timestamp when the event was generated.
    pub timestamp_ms: i64,
    /// Machine-readable metadata payload.
    pub metadata: serde_json::Value,
}

impl MonitoringEvent {
    pub fn new(
        device_id: impl Into<String>,
        event_type: MonitoringEventType,
        timestamp_ms: i64,
        metadata: serde_json::Value,
    ) -> Self {
        Self {
            device_id: device_id.into(),
            event_type,
            timestamp_ms,
            metadata,
        }
    }
}
