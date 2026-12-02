use crate::config::MonitorConfig;
use crate::engine::MonitorEngine;
use crate::events::MonitoringEvent;
use crate::snapshot::ScanDiagnostics;
use async_trait::async_trait;
use database::DeviceStore;
use scanner::device::Device;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tokio::time::sleep;

/// Trait abstracting discovery + correlation + fingerprinting pass.
/// Enables deterministic mocking for unit testing.
#[async_trait]
pub trait ScanSource: Send + Sync {
    async fn scan(&self) -> Result<(Vec<Device>, ScanDiagnostics), String>;
}

/// Production network scanner implementing `ScanSource`.
pub struct NetworkScanSource {
    ctx: scanner::interface::NetworkContext,
    discovery_config: scanner::discovery::DiscoveryConfig,
}

impl NetworkScanSource {
    pub fn new(
        ctx: scanner::interface::NetworkContext,
        discovery_config: scanner::discovery::DiscoveryConfig,
    ) -> Self {
        Self {
            ctx,
            discovery_config,
        }
    }
}

#[async_trait]
impl ScanSource for NetworkScanSource {
    async fn scan(&self) -> Result<(Vec<Device>, ScanDiagnostics), String> {
        let mut orchestrator = scanner::discovery::DiscoveryOrchestrator::new();
        if self.discovery_config.arp_enabled {
            orchestrator.add_method(Box::new(scanner::arp::ArpDiscovery));
        }
        if self.discovery_config.icmp_enabled {
            orchestrator.add_method(Box::new(scanner::icmp::IcmpDiscovery));
        }
        if self.discovery_config.neighbor_enabled {
            orchestrator.add_method(Box::new(scanner::neighbor::NeighborDiscovery));
        }

        let scan_result = orchestrator
            .run_with_diagnostics(&self.ctx, &self.discovery_config)
            .await;
        let correlated = scanner::correlation::CorrelationEngine::correlate(
            scan_result.observations,
            Some(self.ctx.interface.name.clone()),
        );
        // Exclude observations of the local scanning interface itself so it is never
        // persisted as a remote device or emitted as device_first_observed/offline events.
        let remote_devices: Vec<Device> = correlated
            .into_iter()
            .filter(|dev| !self.ctx.is_local_device(dev))
            .collect();

        let fp = fingerprint::FingerprintEngine::new();
        let fingerprinted = fp.fingerprint_devices(remote_devices).await;
        let final_devices = discovery::enrich_devices_with_discovery(fingerprinted).await;

        let diagnostics = ScanDiagnostics {
            failed_methods: scan_result.failed_methods,
        };

        Ok((final_devices, diagnostics))
    }
}

/// Runner for live monitoring sessions.
pub struct LiveMonitor {
    config: MonitorConfig,
    db_path: PathBuf,
    scan_source: Arc<dyn ScanSource>,
}

impl LiveMonitor {
    pub fn new(config: MonitorConfig, db_path: PathBuf, scan_source: Arc<dyn ScanSource>) -> Self {
        Self {
            config,
            db_path,
            scan_source,
        }
    }

    /// Run the live monitoring loop until shutdown signal is received.
    /// Emits events through `event_sender`.
    pub async fn run(
        &self,
        event_sender: mpsc::Sender<MonitoringEvent>,
        mut shutdown_rx: watch::Receiver<bool>,
        max_scans: Option<usize>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut engine = MonitorEngine::new(self.config.clone());

        // Attempt to seed from database if it exists
        if let Ok(store) = DeviceStore::open(&self.db_path)
            && let Ok(dev_rows) = store.list_devices()
        {
            for row in dev_rows {
                let mut dev = Device::new(row.id.clone(), None, row.first_seen());
                dev.last_seen = row.last_seen();
                dev.vendor = row.vendor.clone();
                if let Ok(hostnames) = row.hostnames() {
                    dev.hostnames = hostnames.into_iter().collect();
                }
                if let Ok(addrs) = store.list_addresses(&row.id) {
                    for addr in addrs {
                        if let Ok(ip) = addr.ip.parse() {
                            dev.add_ip(ip);
                        }
                        if let Some(mac) = addr.mac {
                            dev.add_mac(mac);
                        }
                    }
                }
                let state =
                    crate::snapshot::TrackedDeviceState::from_device(&dev, row.last_seen_ms);
                engine.snapshot_mut().devices.insert(row.id, state);
            }
        }

        let mut scan_count = 0;

        loop {
            // Check for shutdown before initiating scan
            if *shutdown_rx.borrow() {
                tracing::info!("Shutdown signal received, terminating live monitor.");
                break;
            }

            let now = std::time::SystemTime::now();
            let timestamp_ms = database::system_time_to_ms(now).unwrap_or(0);

            // Execute scan
            match self.scan_source.scan().await {
                Ok((devices, diagnostics)) => {
                    // Open store and persist devices + events
                    match DeviceStore::open(&self.db_path) {
                        Ok(mut store) => {
                            // Process events and persist (upserts device records safely without duplicate audit rows)
                            match engine.process_and_persist(
                                &devices,
                                &diagnostics,
                                &mut store,
                                timestamp_ms,
                            ) {
                                Ok(events) => {
                                    for ev in events {
                                        let _ = event_sender.send(ev).await;
                                    }
                                }
                                Err(e) => {
                                    tracing::error!("Failed to persist events: {}", e);
                                }
                            }
                        }
                        Err(e) => {
                            tracing::error!(
                                "Could not open database at {}: {}",
                                self.db_path.display(),
                                e
                            );
                            // Process in-memory events even if DB has transient error
                            let events = engine.process_scan(&devices, &diagnostics, timestamp_ms);
                            for ev in events {
                                let _ = event_sender.send(ev).await;
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::error!("Scan error during monitoring: {}", e);
                }
            }

            scan_count += 1;
            if let Some(max) = max_scans
                && scan_count >= max
            {
                tracing::info!("Reached max scan count of {}, terminating.", max);
                break;
            }

            // Sleep until next interval or shutdown signal
            tokio::select! {
                _ = sleep(self.config.interval) => {}
                changed = shutdown_rx.changed() => {
                    if changed.is_ok() && *shutdown_rx.borrow() {
                        tracing::info!("Shutdown signal received during sleep.");
                        break;
                    }
                }
            }
        }

        Ok(())
    }
}
