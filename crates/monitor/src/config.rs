use std::time::Duration;

/// Configuration parameters for live network monitoring.
#[derive(Debug, Clone)]
pub struct MonitorConfig {
    /// Interval between successive discovery scans.
    pub interval: Duration,
    /// Consecutive complete missed scans required before marking a device offline.
    pub missed_scan_threshold: u32,
    /// Maximum number of events to retain in-memory before pruning.
    pub max_event_history: usize,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(5),
            missed_scan_threshold: 3,
            max_event_history: 1000,
        }
    }
}

impl MonitorConfig {
    pub fn new(interval: Duration, missed_scan_threshold: u32) -> Self {
        Self {
            interval,
            missed_scan_threshold: missed_scan_threshold.max(1),
            ..Default::default()
        }
    }
}
