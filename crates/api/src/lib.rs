pub mod error;
pub mod models;
pub mod routes;
pub mod state;
pub mod supervisor;
pub mod websocket;

pub use error::{ApiError, ErrorDetail, ErrorResponse};
pub use models::{
    AddressResponse, DeviceEventsResponse, DeviceResponse, DevicesListResponse, EventResponse,
    EventsListResponse, HealthResponse, InterfaceSummary, NetworkResponse, PaginationMeta,
    ScanMethodFailure, ScanResponse, ServiceResponse, TopologyResponse, WirelessSummary,
    WsEventMessage,
};
pub use routes::{build_router, sanitize_scan_failure};
pub use state::{
    ApiConfig, AppState, CoordinatedScanSource, DEFAULT_BIND_ADDR, DEFAULT_BROADCAST_CAPACITY,
    DEFAULT_LIMIT, DEFAULT_PORT, DEFAULT_SCAN_TIMEOUT, DefaultScanRunner, MAX_LIMIT,
    NetworkContextProvider, ScanRunner, SystemNetworkContextProvider, spawn_event_bridge,
};
pub use supervisor::{MonitorSupervisorConfig, SupervisorEvent, spawn_monitor_supervisor};

use std::io::ErrorKind;
use std::net::SocketAddr;
use thiserror::Error;
use tokio::net::TcpListener;
use tokio::sync::watch;

#[derive(Debug, Error)]
pub enum ApiServerError {
    #[error("Failed to bind HTTP server on {addr}: {reason}")]
    Bind { addr: SocketAddr, reason: String },

    #[error("HTTP server error: {0}")]
    Serve(#[from] std::io::Error),
}

/// Bind a TCP listener for the API server, producing actionable errors on port conflicts
/// or insufficient permissions.
pub async fn bind_listener(addr: SocketAddr) -> Result<TcpListener, ApiServerError> {
    TcpListener::bind(addr).await.map_err(|e| {
        let reason = match e.kind() {
            ErrorKind::AddrInUse => format!(
                "port {} is already in use (another process or daemon may be listening)",
                addr.port()
            ),
            ErrorKind::PermissionDenied => format!(
                "permission denied binding to {} (privileged ports <1024 require elevated capabilities)",
                addr
            ),
            ErrorKind::AddrNotAvailable => format!(
                "address {} is not available on this host",
                addr.ip()
            ),
            _ => e.to_string(),
        };
        ApiServerError::Bind { addr, reason }
    })
}

/// Serve the API router using an already-bound `TcpListener` until `shutdown_rx` signals `true`.
pub async fn serve_with_listener(
    listener: TcpListener,
    state: AppState,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<(), ApiServerError> {
    let router = build_router(state);
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            if *shutdown_rx.borrow() {
                return;
            }
            while shutdown_rx.changed().await.is_ok() {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
        })
        .await?;
    Ok(())
}

/// Convenience helper to bind `state.config.socket_addr()` and run the API server until shutdown.
pub async fn serve(
    state: AppState,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<(), ApiServerError> {
    let addr = state.config.socket_addr();
    let listener = bind_listener(addr).await?;
    serve_with_listener(listener, state, shutdown_rx).await
}
