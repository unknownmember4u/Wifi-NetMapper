pub mod config;
pub mod engine;
pub mod events;
pub mod service;
pub mod snapshot;

pub use config::MonitorConfig;
pub use engine::MonitorEngine;
pub use events::{DeviceAttributeChange, MonitoringEvent, MonitoringEventType};
pub use service::{LiveMonitor, NetworkScanSource, ScanSource};
pub use snapshot::{DeviceSnapshot, ScanDiagnostics, TrackedDeviceState};

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use database::DeviceStore;
    use scanner::device::Device;
    use std::net::Ipv4Addr;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};
    use tokio::sync::{mpsc, watch};

    fn make_test_device(id: &str, ip: Option<Ipv4Addr>, mac: Option<&str>) -> Device {
        let mut dev = Device::new(id.to_string(), None, SystemTime::now());
        if let Some(i) = ip {
            dev.add_ip(i);
        }
        if let Some(m) = mac {
            dev.add_mac(m.to_string());
        }
        dev
    }

    // 1. First observation of a new device
    #[test]
    fn test_01_first_observation() {
        let config = MonitorConfig::default();
        let mut engine = MonitorEngine::new(config);
        let mut dev = make_test_device(
            "mac:00:11:22:33:44:55",
            Some(Ipv4Addr::new(192, 168, 1, 100)),
            Some("00:11:22:33:44:55"),
        );
        dev.hostnames.insert("printer.local".to_string());
        dev.vendor = Some("Acme Corp".to_string());

        let diagnostics = ScanDiagnostics::default();
        let events = engine.process_scan(&[dev], &diagnostics, 1_000_000);

        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert_eq!(ev.device_id, "mac:00:11:22:33:44:55");
        assert_eq!(ev.event_type, MonitoringEventType::DeviceFirstObserved);
        assert_eq!(ev.timestamp_ms, 1_000_000);
        assert_eq!(ev.metadata["vendor"], "Acme Corp");
    }

    // 2. Repeated observation of a device after absence
    #[test]
    fn test_02_repeated_observation_after_absence() {
        let config = MonitorConfig::new(Duration::from_secs(5), 2);
        let mut engine = MonitorEngine::new(config);
        let dev = make_test_device(
            "mac:00:11:22:33:44:55",
            Some(Ipv4Addr::new(192, 168, 1, 100)),
            Some("00:11:22:33:44:55"),
        );
        let diag = ScanDiagnostics::default();

        // Scan 1: First observed
        engine.process_scan(std::slice::from_ref(&dev), &diag, 1_000_000);

        // Scan 2: Absent (missed = 1)
        engine.process_scan(&[], &diag, 1_005_000);

        // Scan 3: Absent (missed = 2 -> marked offline)
        let offline_events = engine.process_scan(&[], &diag, 1_010_000);
        assert_eq!(offline_events.len(), 1);
        assert_eq!(
            offline_events[0].event_type,
            MonitoringEventType::DeviceOffline
        );

        // Scan 4: Device reappears -> DeviceReobserved
        let reobserved_events = engine.process_scan(&[dev], &diag, 1_015_000);
        assert_eq!(reobserved_events.len(), 1);
        assert_eq!(
            reobserved_events[0].event_type,
            MonitoringEventType::DeviceReobserved
        );
        assert_eq!(reobserved_events[0].device_id, "mac:00:11:22:33:44:55");
    }

    // 3. Attribute changes (new IP, new MAC, new hostname, discovered vendor)
    #[test]
    fn test_03_attribute_changes() {
        let config = MonitorConfig::default();
        let mut engine = MonitorEngine::new(config);
        let dev1 = make_test_device(
            "mac:00:11:22:33:44:55",
            Some(Ipv4Addr::new(192, 168, 1, 100)),
            Some("00:11:22:33:44:55"),
        );
        let diag = ScanDiagnostics::default();

        // Initial scan
        engine.process_scan(&[dev1], &diag, 1_000_000);

        // Next scan: device has gained a secondary IP, a hostname, and vendor info
        let mut dev2 = make_test_device(
            "mac:00:11:22:33:44:55",
            Some(Ipv4Addr::new(192, 168, 1, 100)),
            Some("00:11:22:33:44:55"),
        );
        dev2.add_ip(Ipv4Addr::new(192, 168, 1, 101));
        dev2.hostnames.insert("workstation.local".to_string());
        dev2.vendor = Some("Apple, Inc.".to_string());

        let events = engine.process_scan(&[dev2], &diag, 1_005_000);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, MonitoringEventType::DeviceChanged);
        assert_eq!(events[0].device_id, "mac:00:11:22:33:44:55");

        let changes_json = events[0].metadata["changes"].to_string();
        assert!(changes_json.contains("ip_added"));
        assert!(changes_json.contains("192.168.1.101"));
        assert!(changes_json.contains("hostname_added"));
        assert!(changes_json.contains("workstation.local"));
        assert!(changes_json.contains("vendor_discovered"));
        assert!(changes_json.contains("Apple, Inc."));
    }

    // 4. Unchanged snapshot suppresses duplicate events
    #[test]
    fn test_04_unchanged_snapshot_suppresses_duplicate_events() {
        let config = MonitorConfig::default();
        let mut engine = MonitorEngine::new(config);
        let dev = make_test_device(
            "mac:00:11:22:33:44:55",
            Some(Ipv4Addr::new(192, 168, 1, 100)),
            Some("00:11:22:33:44:55"),
        );
        let diag = ScanDiagnostics::default();

        // First scan emits FirstObserved
        let ev1 = engine.process_scan(std::slice::from_ref(&dev), &diag, 1_000_000);
        assert_eq!(ev1.len(), 1);

        // Second identical scan must emit 0 duplicate events
        let ev2 = engine.process_scan(std::slice::from_ref(&dev), &diag, 1_005_000);
        assert_eq!(ev2.len(), 0);

        // Third identical scan must also emit 0 duplicate events
        let ev3 = engine.process_scan(std::slice::from_ref(&dev), &diag, 1_010_000);
        assert_eq!(ev3.len(), 0);
    }

    // 5. Configurable missed-scan threshold controls offline status
    #[test]
    fn test_05_missed_scan_threshold_controls_offline() {
        // Threshold is 3 missed scans
        let config = MonitorConfig::new(Duration::from_secs(5), 3);
        let mut engine = MonitorEngine::new(config);
        let dev = make_test_device(
            "mac:00:11:22:33:44:55",
            Some(Ipv4Addr::new(192, 168, 1, 100)),
            Some("00:11:22:33:44:55"),
        );
        let diag = ScanDiagnostics::default();

        engine.process_scan(&[dev], &diag, 1_000_000);

        // Missed scan 1: NOT offline
        let ev1 = engine.process_scan(&[], &diag, 1_005_000);
        assert_eq!(ev1.len(), 0);

        // Missed scan 2: NOT offline
        let ev2 = engine.process_scan(&[], &diag, 1_010_000);
        assert_eq!(ev2.len(), 0);

        // Missed scan 3: Hits threshold -> exactly 1 DeviceOffline event
        let ev3 = engine.process_scan(&[], &diag, 1_015_000);
        assert_eq!(ev3.len(), 1);
        assert_eq!(ev3[0].event_type, MonitoringEventType::DeviceOffline);
        assert_eq!(ev3[0].device_id, "mac:00:11:22:33:44:55");

        // Missed scan 4: Still absent, but must not emit duplicate offline event
        let ev4 = engine.process_scan(&[], &diag, 1_020_000);
        assert_eq!(ev4.len(), 0);
    }

    // 6. Partial discovery failure does NOT mark devices offline
    #[test]
    fn test_06_partial_discovery_failure_safeguard() {
        let config = MonitorConfig::new(Duration::from_secs(5), 2);
        let mut engine = MonitorEngine::new(config);
        let dev = make_test_device(
            "mac:00:11:22:33:44:55",
            Some(Ipv4Addr::new(192, 168, 1, 100)),
            Some("00:11:22:33:44:55"),
        );

        // Successful scan
        engine.process_scan(&[dev], &ScanDiagnostics::default(), 1_000_000);

        // Degraded scan: ARP discovery failed due to permission/socket error
        let degraded_diag = ScanDiagnostics {
            failed_methods: vec!["ARP PermissionDenied".to_string()],
        };

        // Even though device wasn't observed in the degraded scan, missed_scans is frozen
        let ev1 = engine.process_scan(&[], &degraded_diag, 1_005_000);
        assert_eq!(ev1.len(), 0);

        let tracked = engine
            .snapshot()
            .devices
            .get("mac:00:11:22:33:44:55")
            .unwrap();
        assert_eq!(
            tracked.missed_scans, 0,
            "Degraded scan must not increment missed_scans"
        );
        assert!(
            !tracked.is_offline,
            "Degraded scan must not mark device offline"
        );

        // Run another degraded scan: still not offline
        let ev2 = engine.process_scan(&[], &degraded_diag, 1_010_000);
        assert_eq!(ev2.len(), 0);
        let tracked = engine
            .snapshot()
            .devices
            .get("mac:00:11:22:33:44:55")
            .unwrap();
        assert_eq!(tracked.missed_scans, 0);
        assert!(!tracked.is_offline);
    }

    // 7. Persistence to SQLite database
    #[test]
    fn test_07_persistence_to_sqlite() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let config = MonitorConfig::default();
        let mut engine = MonitorEngine::new(config);

        let dev = make_test_device(
            "mac:aa:bb:cc:dd:ee:ff",
            Some(Ipv4Addr::new(10, 0, 0, 50)),
            Some("aa:bb:cc:dd:ee:ff"),
        );
        let diag = ScanDiagnostics::default();

        let events = engine
            .process_and_persist(&[dev], &diag, &mut store, 1_234_567)
            .unwrap();
        assert_eq!(events.len(), 1);

        // Query events from SQLite: exactly 1 semantic event must be stored, no duplicate 'observed'
        let rows = store.list_events("mac:aa:bb:cc:dd:ee:ff", 10).unwrap();
        assert_eq!(
            rows.len(),
            1,
            "Only semantic event should be persisted, no duplicate generic observed rows"
        );
        let first_obs = &rows[0];
        assert_eq!(first_obs.event_type, "device_first_observed");
        assert_eq!(first_obs.timestamp_ms, 1_234_567);
        assert_eq!(
            first_obs.device_id.as_deref(),
            Some("mac:aa:bb:cc:dd:ee:ff")
        );
    }

    // Mock scan source for LiveMonitor testing
    struct MockScanSource {
        scans: Mutex<Vec<(Vec<Device>, ScanDiagnostics)>>,
        call_count: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl ScanSource for MockScanSource {
        async fn scan(&self) -> Result<(Vec<Device>, ScanDiagnostics), String> {
            self.call_count.fetch_add(1, Ordering::SeqCst);
            let mut scans = self.scans.lock().unwrap();
            if scans.is_empty() {
                Ok((Vec::new(), ScanDiagnostics::default()))
            } else {
                Ok(scans.remove(0))
            }
        }
    }

    // 8. LiveMonitor cancellation and clean shutdown
    #[tokio::test]
    async fn test_08_live_monitor_shutdown_and_cancellation() {
        let dev = make_test_device(
            "mac:00:11:22:33:44:01",
            Some(Ipv4Addr::new(192, 168, 1, 10)),
            Some("00:11:22:33:44:01"),
        );
        let call_count = Arc::new(AtomicUsize::new(0));

        let mock_source = Arc::new(MockScanSource {
            scans: Mutex::new(vec![
                (vec![dev.clone()], ScanDiagnostics::default()),
                (vec![dev.clone()], ScanDiagnostics::default()),
            ]),
            call_count: call_count.clone(),
        });

        let config = MonitorConfig::new(Duration::from_millis(50), 3);
        let monitor = LiveMonitor::new(config, PathBuf::from(":memory:"), mock_source);

        let (tx, mut rx) = mpsc::channel(10);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        // Run monitor in background task
        let handle = tokio::spawn(async move {
            monitor.run(tx, shutdown_rx, None).await.unwrap();
        });

        // Collect first event
        let ev = rx.recv().await.unwrap();
        assert_eq!(ev.event_type, MonitoringEventType::DeviceFirstObserved);
        assert_eq!(ev.device_id, "mac:00:11:22:33:44:01");

        // Send shutdown signal
        shutdown_tx.send(true).unwrap();

        // Ensure task completes within reasonable time without hanging
        let result = tokio::time::timeout(Duration::from_secs(1), handle).await;
        assert!(result.is_ok(), "Monitor task failed to shut down promptly");
    }

    // 9. Unchanged snapshots do not generate duplicate persisted monitoring events;
    // genuine attribute changes produce exactly one persisted change event.
    #[test]
    fn test_09_unchanged_snapshots_do_not_generate_duplicate_persisted_events() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let config = MonitorConfig::default();
        let mut engine = MonitorEngine::new(config);

        let mut dev1 = make_test_device(
            "mac:11:22:33:44:55:66",
            Some(Ipv4Addr::new(192, 168, 1, 50)),
            Some("11:22:33:44:55:66"),
        );
        dev1.hostnames.insert("printer.local".to_string());
        let diag = ScanDiagnostics::default();

        // Pass 1: First observation generates exactly 1 device_first_observed event
        let ev1 = engine
            .process_and_persist(std::slice::from_ref(&dev1), &diag, &mut store, 1_000_000)
            .unwrap();
        assert_eq!(ev1.len(), 1);
        assert_eq!(ev1[0].event_type, MonitoringEventType::DeviceFirstObserved);

        let persisted1 = store.list_events("mac:11:22:33:44:55:66", 10).unwrap();
        assert_eq!(persisted1.len(), 1);
        assert_eq!(persisted1[0].event_type, "device_first_observed");

        // Pass 2: Identical snapshot (same device, same IP, same hostname)
        let ev2 = engine
            .process_and_persist(std::slice::from_ref(&dev1), &diag, &mut store, 1_005_000)
            .unwrap();
        assert_eq!(ev2.len(), 0, "Unchanged snapshot must generate 0 events");

        let persisted2 = store.list_events("mac:11:22:33:44:55:66", 10).unwrap();
        assert_eq!(
            persisted2.len(),
            1,
            "Persisted events count must remain 1 after identical second scan"
        );

        // Pass 3: Genuine attribute change (device gets a new hostname and secondary IP)
        let mut dev2 = dev1.clone();
        dev2.hostnames.insert("office-printer.local".to_string());
        dev2.ip_addresses.insert(Ipv4Addr::new(192, 168, 1, 51));

        let ev3 = engine
            .process_and_persist(std::slice::from_ref(&dev2), &diag, &mut store, 1_010_000)
            .unwrap();
        assert_eq!(
            ev3.len(),
            1,
            "Attribute change must generate exactly 1 event"
        );
        assert_eq!(ev3[0].event_type, MonitoringEventType::DeviceChanged);

        let persisted3 = store.list_events("mac:11:22:33:44:55:66", 10).unwrap();
        assert_eq!(
            persisted3.len(),
            2,
            "Persisted events count must now be 2 (first_observed + changed)"
        );
        assert_eq!(persisted3[0].event_type, "device_changed");
        assert_eq!(persisted3[1].event_type, "device_first_observed");
    }

    // 10. Offline transition updates persisted device status to 'offline', and reobservation restores 'online'
    #[test]
    fn test_10_offline_transition_updates_persisted_device_status() {
        let mut store = DeviceStore::open_in_memory().unwrap();
        let config = MonitorConfig::new(Duration::from_secs(5), 2);
        let mut engine = MonitorEngine::new(config);

        let mut dev = make_test_device(
            "mac:aa:bb:cc:dd:ee:42",
            Some(Ipv4Addr::new(10, 0, 0, 42)),
            Some("aa:bb:cc:dd:ee:42"),
        );
        dev.status = scanner::device::DeviceStatus::Online;
        let diag = ScanDiagnostics::default();

        // Observed -> status 'online'
        engine
            .process_and_persist(std::slice::from_ref(&dev), &diag, &mut store, 1_000_000)
            .unwrap();
        assert_eq!(store.get_device(&dev.id).unwrap().status, "online");

        // Miss 1 -> still 'online'
        engine
            .process_and_persist(&[], &diag, &mut store, 1_005_000)
            .unwrap();
        assert_eq!(store.get_device(&dev.id).unwrap().status, "online");

        // Miss 2 -> hits threshold, emits DeviceOffline, updates SQLite status to 'offline'
        let off_events = engine
            .process_and_persist(&[], &diag, &mut store, 1_010_000)
            .unwrap();
        assert_eq!(off_events.len(), 1);
        assert_eq!(off_events[0].event_type, MonitoringEventType::DeviceOffline);
        assert_eq!(store.get_device(&dev.id).unwrap().status, "offline");

        // Reobserved -> updates SQLite status back to 'online'
        let re_events = engine
            .process_and_persist(&[dev], &diag, &mut store, 1_015_000)
            .unwrap();
        assert_eq!(re_events.len(), 1);
        assert_eq!(
            re_events[0].event_type,
            MonitoringEventType::DeviceReobserved
        );
        assert_eq!(
            store.get_device("mac:aa:bb:cc:dd:ee:42").unwrap().status,
            "online"
        );
    }
}
