use crate::state::{AppState, DEFAULT_SCAN_TIMEOUT, ScanRunner, spawn_event_bridge};
use async_trait::async_trait;
use ipnet::IpNet;
use monitor::{LiveMonitor, MonitorConfig, MonitoringEvent, ScanDiagnostics, ScanSource};
use scanner::device::Device;
use scanner::interface::NetworkContext;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::JoinHandle;

/// Lifecycle transitions emitted by the monitor supervisor for CLI/runtime observers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupervisorEvent {
    WaitingForNetwork,
    MonitorStarted {
        interface: String,
        address: String,
        gateway: String,
        subnet: String,
    },
    NetworkChanged {
        old_interface: String,
        new_interface: String,
        gateway: String,
    },
    NetworkDisconnected,
    MonitorCompleted,
}

/// Configuration for the resilient `LiveMonitor` lifecycle supervisor.
#[derive(Debug, Clone)]
pub struct MonitorSupervisorConfig {
    pub monitor_config: MonitorConfig,
    pub context_poll_interval: Duration,
    pub scan_timeout: Duration,
    pub event_channel_capacity: usize,
    pub max_scans: Option<usize>,
    pub status_tx: Option<mpsc::Sender<SupervisorEvent>>,
}

impl Default for MonitorSupervisorConfig {
    fn default() -> Self {
        Self {
            monitor_config: MonitorConfig::default(),
            context_poll_interval: Duration::from_secs(2),
            scan_timeout: DEFAULT_SCAN_TIMEOUT,
            event_channel_capacity: 128,
            max_scans: None,
            status_tx: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NetworkFingerprint {
    interface_name: String,
    address: IpNet,
    gateway: IpAddr,
    network: IpNet,
}

impl From<&NetworkContext> for NetworkFingerprint {
    fn from(ctx: &NetworkContext) -> Self {
        Self {
            interface_name: ctx.interface.name.clone(),
            address: ctx.address,
            gateway: ctx.gateway,
            network: ctx.network,
        }
    }
}

struct SupervisedScanSource {
    ctx: NetworkContext,
    scan_runner: Arc<dyn ScanRunner>,
    scan_lock: Arc<Mutex<()>>,
    scan_timeout: Duration,
}

#[async_trait]
impl ScanSource for SupervisedScanSource {
    async fn scan(&self) -> Result<(Vec<Device>, ScanDiagnostics), String> {
        let _guard = self.scan_lock.lock().await;
        match tokio::time::timeout(self.scan_timeout, self.scan_runner.run_scan(&self.ctx)).await {
            Ok(result) => result,
            Err(_) => Err("Monitor scan timed out".to_string()),
        }
    }
}

struct ActiveMonitor {
    fingerprint: NetworkFingerprint,
    child_shutdown_tx: watch::Sender<bool>,
    monitor_handle: JoinHandle<()>,
    bridge_handle: JoinHandle<()>,
}

impl ActiveMonitor {
    async fn stop(self) {
        let _ = self.child_shutdown_tx.send(true);
        let _ = self.monitor_handle.await;
        let _ = self.bridge_handle.await;
    }

    async fn finish(self) {
        let _ = self.monitor_handle.await;
        let _ = self.bridge_handle.await;
    }
}

fn spawn_active_monitor(
    state: &AppState,
    ctx: &NetworkContext,
    config: &MonitorSupervisorConfig,
) -> ActiveMonitor {
    let fingerprint = NetworkFingerprint::from(ctx);
    let scan_source = Arc::new(SupervisedScanSource {
        ctx: ctx.clone(),
        scan_runner: state.scan_runner.clone(),
        scan_lock: state.scan_lock.clone(),
        scan_timeout: config.scan_timeout,
    });
    let live_monitor = LiveMonitor::new(
        config.monitor_config.clone(),
        state.config.db_path.clone(),
        scan_source,
    );

    let (mpsc_tx, mpsc_rx) = mpsc::channel::<MonitoringEvent>(config.event_channel_capacity.max(1));
    let bridge_handle = spawn_event_bridge(mpsc_rx, state.event_tx.clone());
    let (child_shutdown_tx, child_shutdown_rx) = watch::channel(false);
    let max_scans = config.max_scans;

    let monitor_handle = tokio::spawn(async move {
        if let Err(e) = live_monitor
            .run(mpsc_tx, child_shutdown_rx, max_scans)
            .await
        {
            tracing::warn!("Live monitor exited with error: {}", e);
        }
    });

    ActiveMonitor {
        fingerprint,
        child_shutdown_tx,
        monitor_handle,
        bridge_handle,
    }
}

async fn emit_status(tx: &Option<mpsc::Sender<SupervisorEvent>>, ev: SupervisorEvent) {
    if let Some(sender) = tx {
        let _ = sender.send(ev).await;
    }
}

/// Supervises `LiveMonitor` across network unavailability, restoration, and
/// interface/default-route changes while guaranteeing at most one monitor task
/// and clean shutdown on `state.shutdown_rx`.
pub fn spawn_monitor_supervisor(
    state: AppState,
    config: MonitorSupervisorConfig,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut shutdown_rx = state.shutdown_rx.clone();
        let mut active_monitor: Option<ActiveMonitor> = None;
        let mut waiting_notified = false;

        loop {
            if *shutdown_rx.borrow() {
                break;
            }

            let provider = state.network_provider.clone();
            let ctx_res = tokio::task::spawn_blocking(move || provider.current_context()).await;

            match ctx_res {
                Ok(Ok(ctx)) => {
                    waiting_notified = false;
                    let fp = NetworkFingerprint::from(&ctx);
                    let need_spawn = match active_monitor.take() {
                        Some(active) => {
                            if active.fingerprint == fp && !active.monitor_handle.is_finished() {
                                active_monitor = Some(active);
                                false
                            } else if active.fingerprint == fp && config.max_scans.is_some() {
                                active.finish().await;
                                emit_status(&config.status_tx, SupervisorEvent::MonitorCompleted)
                                    .await;
                                break;
                            } else {
                                if active.fingerprint != fp {
                                    tracing::info!(
                                        old_iface = %active.fingerprint.interface_name,
                                        new_iface = %fp.interface_name,
                                        new_gateway = %fp.gateway,
                                        "Active network context changed; restarting live monitor"
                                    );
                                    emit_status(
                                        &config.status_tx,
                                        SupervisorEvent::NetworkChanged {
                                            old_interface: active
                                                .fingerprint
                                                .interface_name
                                                .clone(),
                                            new_interface: fp.interface_name.clone(),
                                            gateway: fp.gateway.to_string(),
                                        },
                                    )
                                    .await;
                                } else {
                                    tracing::warn!(
                                        iface = %fp.interface_name,
                                        "Live monitor task exited unexpectedly; restarting"
                                    );
                                }
                                active.stop().await;
                                true
                            }
                        }
                        None => true,
                    };

                    if *shutdown_rx.borrow() {
                        break;
                    }

                    if need_spawn {
                        tracing::info!(
                            interface = %ctx.interface.name,
                            gateway = %ctx.gateway,
                            subnet = %ctx.network,
                            "Starting live monitor on active network context"
                        );
                        active_monitor = Some(spawn_active_monitor(&state, &ctx, &config));
                        emit_status(
                            &config.status_tx,
                            SupervisorEvent::MonitorStarted {
                                interface: ctx.interface.name.clone(),
                                address: ctx.address.to_string(),
                                gateway: ctx.gateway.to_string(),
                                subnet: ctx.network.to_string(),
                            },
                        )
                        .await;
                    }
                }
                Ok(Err(e)) => {
                    if let Some(active) = active_monitor.take() {
                        tracing::info!(
                            reason = %e,
                            "Active network context became unavailable; stopping live monitor"
                        );
                        active.stop().await;
                        emit_status(&config.status_tx, SupervisorEvent::NetworkDisconnected).await;
                        waiting_notified = true;
                    } else if !waiting_notified {
                        emit_status(&config.status_tx, SupervisorEvent::WaitingForNetwork).await;
                        waiting_notified = true;
                    }
                }
                Err(e) => {
                    tracing::error!("Network context check task failed: {}", e);
                }
            }

            if *shutdown_rx.borrow() {
                break;
            }

            tokio::select! {
                _ = tokio::time::sleep(config.context_poll_interval) => {}
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }

        if let Some(active) = active_monitor.take() {
            tracing::debug!("Stopping active live monitor during shutdown");
            active.stop().await;
        }
        tracing::debug!("Monitor supervisor terminated cleanly");
    })
}
