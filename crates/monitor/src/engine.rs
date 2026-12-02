use crate::config::MonitorConfig;
use crate::events::{MonitoringEvent, MonitoringEventType};
use crate::snapshot::{DeviceSnapshot, ScanDiagnostics, TrackedDeviceState};
use database::{DbResult, DeviceStore};
use scanner::device::{Device, DeviceStatus};

/// Central event engine that processes snapshots and manages monitoring state.
pub struct MonitorEngine {
    config: MonitorConfig,
    snapshot: DeviceSnapshot,
}

impl MonitorEngine {
    pub fn new(config: MonitorConfig) -> Self {
        Self {
            config,
            snapshot: DeviceSnapshot::new(),
        }
    }

    /// Seed the snapshot with existing devices from database/persistent state.
    pub fn seed_from_devices(&mut self, devices: &[Device]) {
        for dev in devices {
            let state = TrackedDeviceState::from_device(dev, 0);
            self.snapshot.devices.insert(dev.id.clone(), state);
        }
    }

    /// Process a new scan pass, generating events.
    pub fn process_scan(
        &mut self,
        observed_devices: &[Device],
        diagnostics: &ScanDiagnostics,
        timestamp_ms: i64,
    ) -> Vec<MonitoringEvent> {
        self.snapshot
            .update(observed_devices, diagnostics, &self.config, timestamp_ms)
    }

    /// Process a scan pass and persist generated events to SQLite.
    pub fn process_and_persist(
        &mut self,
        observed_devices: &[Device],
        diagnostics: &ScanDiagnostics,
        store: &mut DeviceStore,
        timestamp_ms: i64,
    ) -> DbResult<Vec<MonitoringEvent>> {
        // Ensure active devices are upserted into devices and addresses tables for foreign-key integrity
        // and timestamp freshness without generating generic 'observed' audit events.
        let _ = store.upsert_device_records(observed_devices);

        let events = self.process_scan(observed_devices, diagnostics, timestamp_ms);
        for event in &events {
            if event.event_type == MonitoringEventType::DeviceOffline {
                let _ = store.update_device_status(&event.device_id, DeviceStatus::Offline);
            }
            store.insert_event(
                Some(&event.device_id),
                event.event_type.as_str(),
                event.timestamp_ms,
                &event.metadata,
            )?;
        }
        Ok(events)
    }

    pub fn snapshot(&self) -> &DeviceSnapshot {
        &self.snapshot
    }

    pub fn snapshot_mut(&mut self) -> &mut DeviceSnapshot {
        &mut self.snapshot
    }

    pub fn config(&self) -> &MonitorConfig {
        &self.config
    }
}
