use async_trait::async_trait;
use monitor::{MonitoringEvent, NetworkScanSource, ScanDiagnostics, ScanSource};
use scanner::device::Device;
use scanner::discovery::DiscoveryConfig;
use scanner::interface::{NetworkContext, ScannerError, get_active_network_context};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, broadcast, mpsc, watch};
use topology::TopologyEngine;

/// Default API bind address (loopback-only for local trust boundary).
pub const DEFAULT_BIND_ADDR: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// Default API listening port.
pub const DEFAULT_PORT: u16 = 8080;

/// Default maximum items returned per paginated response.
pub const DEFAULT_LIMIT: usize = 50;

/// Hard upper bound on paginated query limits.
pub const MAX_LIMIT: usize = 200;

/// Default bounded Tokio broadcast capacity for WebSocket live events.
pub const DEFAULT_BROADCAST_CAPACITY: usize = 256;

/// Default timeout for a single triggered HTTP scan request.
pub const DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_secs(15);

/// Configuration for the local HTTP + WebSocket API server.
///
/// Trust boundary:
/// - Defaults to loopback (`127.0.0.1:8080`) with no authentication for single-user local MVP use.
/// - Non-loopback binding requires explicit configuration and exposes local network metadata on
///   that interface.
#[derive(Debug, Clone)]
pub struct ApiConfig {
    pub bind_addr: IpAddr,
    pub port: u16,
    pub db_path: PathBuf,
    pub broadcast_capacity: usize,
    pub scan_timeout: Duration,
    pub default_limit: usize,
    pub max_limit: usize,
    pub web_dir: Option<PathBuf>,
}

fn default_web_dir() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("WIFI_NETMAPPER_WEB_DIR") {
        let path = PathBuf::from(custom);
        if path.join("index.html").is_file() {
            return Some(path);
        }
    }
    let workspace_dist = PathBuf::from("web/dist");
    if workspace_dist.join("index.html").is_file() {
        return Some(workspace_dist);
    }
    None
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            bind_addr: DEFAULT_BIND_ADDR,
            port: DEFAULT_PORT,
            db_path: database::default_db_path(),
            broadcast_capacity: DEFAULT_BROADCAST_CAPACITY,
            scan_timeout: DEFAULT_SCAN_TIMEOUT,
            default_limit: DEFAULT_LIMIT,
            max_limit: MAX_LIMIT,
            web_dir: default_web_dir(),
        }
    }
}

impl ApiConfig {
    pub fn socket_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.port)
    }

    pub fn is_loopback(&self) -> bool {
        self.bind_addr.is_loopback()
    }
}

/// Provider abstraction for active network context detection so tests can mock interface state.
pub trait NetworkContextProvider: Send + Sync {
    fn current_context(&self) -> Result<NetworkContext, ScannerError>;
}

/// Production network context provider backed by Linux routing/interface detection.
#[derive(Debug, Default)]
pub struct SystemNetworkContextProvider;

impl NetworkContextProvider for SystemNetworkContextProvider {
    fn current_context(&self) -> Result<NetworkContext, ScannerError> {
        get_active_network_context()
    }
}

/// Abstraction for executing a bounded discovery + correlation + fingerprinting scan.
#[async_trait]
pub trait ScanRunner: Send + Sync {
    async fn run_scan(
        &self,
        ctx: &NetworkContext,
    ) -> Result<(Vec<Device>, ScanDiagnostics), String>;
}

/// Production scan runner reusing `monitor::NetworkScanSource`.
#[derive(Debug, Default)]
pub struct DefaultScanRunner;

#[async_trait]
impl ScanRunner for DefaultScanRunner {
    async fn run_scan(
        &self,
        ctx: &NetworkContext,
    ) -> Result<(Vec<Device>, ScanDiagnostics), String> {
        let source = NetworkScanSource::new(ctx.clone(), DiscoveryConfig::default());
        source.scan().await
    }
}

/// Wrapper around a `monitor::ScanSource` that acquires the shared `scan_lock` so
/// `LiveMonitor` and `POST /api/scan` never execute overlapping network scans.
pub struct CoordinatedScanSource {
    inner: Arc<dyn ScanSource>,
    scan_lock: Arc<Mutex<()>>,
}

impl CoordinatedScanSource {
    pub fn new(inner: Arc<dyn ScanSource>, scan_lock: Arc<Mutex<()>>) -> Self {
        Self { inner, scan_lock }
    }
}

#[async_trait]
impl ScanSource for CoordinatedScanSource {
    async fn scan(&self) -> Result<(Vec<Device>, ScanDiagnostics), String> {
        let _guard = self.scan_lock.lock().await;
        self.inner.scan().await
    }
}

/// Shared application state injected into Axum handlers.
#[derive(Clone)]
pub struct AppState {
    pub config: ApiConfig,
    pub network_provider: Arc<dyn NetworkContextProvider>,
    pub scan_runner: Arc<dyn ScanRunner>,
    pub scan_lock: Arc<Mutex<()>>,
    pub topology_engine: Arc<TopologyEngine>,
    pub event_tx: broadcast::Sender<MonitoringEvent>,
    pub shutdown_rx: watch::Receiver<bool>,
}

impl AppState {
    pub fn new(config: ApiConfig, shutdown_rx: watch::Receiver<bool>) -> Self {
        let capacity = config.broadcast_capacity.max(1);
        let (event_tx, _) = broadcast::channel(capacity);
        Self {
            config,
            network_provider: Arc::new(SystemNetworkContextProvider),
            scan_runner: Arc::new(DefaultScanRunner),
            scan_lock: Arc::new(Mutex::new(())),
            topology_engine: Arc::new(TopologyEngine::new()),
            event_tx,
            shutdown_rx,
        }
    }

    pub fn with_network_provider(mut self, provider: Arc<dyn NetworkContextProvider>) -> Self {
        self.network_provider = provider;
        self
    }

    pub fn with_scan_runner(mut self, runner: Arc<dyn ScanRunner>) -> Self {
        self.scan_runner = runner;
        self
    }

    pub fn with_scan_lock(mut self, lock: Arc<Mutex<()>>) -> Self {
        self.scan_lock = lock;
        self
    }
}

/// Forward meaningful `MonitoringEvent`s emitted by `LiveMonitor` into the bounded
/// broadcast channel consumed by WebSocket clients.
pub fn spawn_event_bridge(
    mut mpsc_rx: mpsc::Receiver<MonitoringEvent>,
    broadcast_tx: broadcast::Sender<MonitoringEvent>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(event) = mpsc_rx.recv().await {
            // `send` only fails when there are zero active WebSocket subscribers, which is normal.
            let _ = broadcast_tx.send(event);
        }
        tracing::debug!("Monitor event bridge terminated after mpsc channel closed");
    })
}
