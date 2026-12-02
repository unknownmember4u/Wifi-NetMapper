use crate::config::MonitorConfig;
use crate::events::{DeviceAttributeChange, MonitoringEvent, MonitoringEventType};
use scanner::device::{Device, DeviceStatus};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

/// Diagnostics from a discovery scan pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanDiagnostics {
    pub failed_methods: Vec<String>,
}

impl ScanDiagnostics {
    pub fn is_degraded(&self) -> bool {
        !self.failed_methods.is_empty()
    }
}

/// Internal tracking state of a device within the monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedDeviceState {
    pub device_id: String,
    pub ip_addresses: BTreeSet<Ipv4Addr>,
    pub mac_addresses: BTreeSet<String>,
    pub hostnames: BTreeSet<String>,
    pub vendor: Option<String>,
    pub interface: Option<String>,
    /// Number of consecutive complete scans where this device was not observed.
    pub missed_scans: u32,
    /// Whether the device has been declared offline.
    pub is_offline: bool,
    /// Unix millisecond timestamp when the device was first observed.
    pub first_seen_ms: i64,
    /// Unix millisecond timestamp when the device was last observed active.
    pub last_seen_ms: i64,
}

impl TrackedDeviceState {
    pub fn from_device(device: &Device, now_ms: i64) -> Self {
        let first_seen_ms = database::system_time_to_ms(device.first_seen).unwrap_or(now_ms);
        let last_seen_ms = database::system_time_to_ms(device.last_seen).unwrap_or(now_ms);
        Self {
            device_id: device.id.clone(),
            ip_addresses: device.ip_addresses.clone(),
            mac_addresses: device.mac_addresses.clone(),
            hostnames: device.hostnames.clone(),
            vendor: device.vendor.clone(),
            interface: device.interface.clone(),
            missed_scans: 0,
            is_offline: device.status == DeviceStatus::Offline,
            first_seen_ms,
            last_seen_ms,
        }
    }
}

/// In-memory snapshot of all tracked devices.
#[derive(Debug, Clone, Default)]
pub struct DeviceSnapshot {
    pub devices: BTreeMap<String, TrackedDeviceState>,
    last_degraded_methods: Option<Vec<String>>,
}

impl DeviceSnapshot {
    pub fn new() -> Self {
        Self {
            devices: BTreeMap::new(),
            last_degraded_methods: None,
        }
    }

    /// Compare current snapshot with newly observed devices and update state,
    /// producing a deterministic list of monitoring events.
    pub fn update(
        &mut self,
        observed: &[Device],
        diagnostics: &ScanDiagnostics,
        config: &MonitorConfig,
        timestamp_ms: i64,
    ) -> Vec<MonitoringEvent> {
        let mut events = Vec::new();
        let mut seen_ids = BTreeSet::new();

        // 1. Process observed devices
        for dev in observed {
            seen_ids.insert(dev.id.clone());

            let dev_last_seen_ms =
                database::system_time_to_ms(dev.last_seen).unwrap_or(timestamp_ms);

            if let Some(tracked) = self.devices.get_mut(&dev.id) {
                // Device was previously known
                let was_offline = tracked.is_offline;
                let had_missed_scans = tracked.missed_scans > 0;

                // Reset missed scans and restore active status
                tracked.missed_scans = 0;
                tracked.is_offline = false;
                if dev_last_seen_ms > tracked.last_seen_ms {
                    tracked.last_seen_ms = dev_last_seen_ms;
                }

                // Check for attribute changes
                let mut changes = Vec::new();

                // New IP addresses
                for ip in &dev.ip_addresses {
                    if !tracked.ip_addresses.contains(ip) {
                        changes.push(DeviceAttributeChange::IpAdded(*ip));
                    }
                }
                // New MAC addresses
                for mac in &dev.mac_addresses {
                    if !tracked.mac_addresses.contains(mac) {
                        changes.push(DeviceAttributeChange::MacAdded(mac.clone()));
                    }
                }
                // New hostnames
                for h in &dev.hostnames {
                    if !tracked.hostnames.contains(h) {
                        changes.push(DeviceAttributeChange::HostnameAdded(h.clone()));
                    }
                }
                // Vendor changes
                if dev.vendor.is_some() && tracked.vendor != dev.vendor {
                    match (&tracked.vendor, &dev.vendor) {
                        (None, Some(v)) => {
                            changes.push(DeviceAttributeChange::VendorDiscovered(v.clone()))
                        }
                        (Some(old), Some(new)) => {
                            changes.push(DeviceAttributeChange::VendorChanged {
                                old: old.clone(),
                                new: new.clone(),
                            })
                        }
                        _ => {}
                    }
                }

                // Update tracked attributes with newly discovered ones
                tracked
                    .ip_addresses
                    .extend(dev.ip_addresses.iter().cloned());
                tracked
                    .mac_addresses
                    .extend(dev.mac_addresses.iter().cloned());
                tracked.hostnames.extend(dev.hostnames.iter().cloned());
                if tracked.vendor.is_none() {
                    tracked.vendor = dev.vendor.clone();
                }

                if !changes.is_empty() {
                    let meta = serde_json::json!({
                        "changes": changes,
                        "ip_addresses": tracked.ip_addresses,
                        "mac_addresses": tracked.mac_addresses,
                        "hostnames": tracked.hostnames,
                        "vendor": tracked.vendor,
                    });
                    events.push(MonitoringEvent::new(
                        &dev.id,
                        MonitoringEventType::DeviceChanged,
                        timestamp_ms,
                        meta,
                    ));
                } else if was_offline || had_missed_scans {
                    // Previously offline or missed device is observed again
                    let meta = serde_json::json!({
                        "previous_missed_scans": tracked.missed_scans,
                        "was_offline": was_offline,
                        "ip_addresses": tracked.ip_addresses,
                        "mac_addresses": tracked.mac_addresses,
                        "hostnames": tracked.hostnames,
                        "vendor": tracked.vendor,
                    });
                    events.push(MonitoringEvent::new(
                        &dev.id,
                        MonitoringEventType::DeviceReobserved,
                        timestamp_ms,
                        meta,
                    ));
                }
                // Unchanged active device: no duplicate event emitted
            } else {
                // First observation of this device
                let tracked = TrackedDeviceState::from_device(dev, timestamp_ms);
                let meta = serde_json::json!({
                    "ip_addresses": tracked.ip_addresses,
                    "mac_addresses": tracked.mac_addresses,
                    "hostnames": tracked.hostnames,
                    "vendor": tracked.vendor,
                    "first_seen_ms": tracked.first_seen_ms,
                });
                self.devices.insert(dev.id.clone(), tracked);

                events.push(MonitoringEvent::new(
                    &dev.id,
                    MonitoringEventType::DeviceFirstObserved,
                    timestamp_ms,
                    meta,
                ));
            }
        }

        // 2. Process unobserved devices
        // CRITICAL SAFEGUARD: If discovery was degraded or had failures,
        // we DO NOT increment missed_scans or mark devices offline!
        if !diagnostics.is_degraded() {
            if self.last_degraded_methods.take().is_some() {
                tracing::info!(
                    "All discovery methods recovered; full active scanning and offline aging enabled."
                );
            }
            for (id, tracked) in &mut self.devices {
                if !seen_ids.contains(id) {
                    tracked.missed_scans += 1;
                    if tracked.missed_scans == config.missed_scan_threshold && !tracked.is_offline {
                        tracked.is_offline = true;
                        let meta = serde_json::json!({
                            "missed_scans": tracked.missed_scans,
                            "threshold": config.missed_scan_threshold,
                            "last_seen_ms": tracked.last_seen_ms,
                            "ip_addresses": tracked.ip_addresses,
                            "mac_addresses": tracked.mac_addresses,
                        });
                        events.push(MonitoringEvent::new(
                            id,
                            MonitoringEventType::DeviceOffline,
                            timestamp_ms,
                            meta,
                        ));
                    }
                }
            }
        } else {
            let changed = self.last_degraded_methods.as_ref() != Some(&diagnostics.failed_methods);
            if changed {
                self.last_degraded_methods = Some(diagnostics.failed_methods.clone());
                tracing::warn!(
                    "Scan running in degraded mode (failed methods: {:?}). Preserving device states without incrementing missed scans. Grant CAP_NET_RAW/CAP_NET_ADMIN via `setcap` on the binary for full active ARP/ICMP probing.",
                    diagnostics.failed_methods
                );
            } else {
                tracing::debug!(
                    "Scan still degraded (failed methods: {:?}); preserving device states.",
                    diagnostics.failed_methods
                );
            }
        }

        events
    }
}
