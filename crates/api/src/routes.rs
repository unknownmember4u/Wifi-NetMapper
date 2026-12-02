use crate::error::ApiError;
use crate::models::{
    DeviceEventsResponse, DeviceResponse, DevicesListResponse, EventResponse, EventsListResponse,
    HealthResponse, NetworkResponse, PaginationMeta, ScanMethodFailure, ScanResponse,
    TopologyResponse,
};
use crate::state::AppState;
use crate::websocket::ws_events_handler;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, Request, State};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    CONTENT_TYPE, ORIGIN, VARY,
};
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use database::DeviceStore;
use monitor::{MonitoringEvent, MonitoringEventType};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeSet;
use std::path::{Path as StdPath, PathBuf};
use std::time::{Instant, SystemTime};
use tokio::task;

const MAX_DEVICE_ID_LEN: usize = 128;
const MAX_OFFSET: usize = 100_000;
const MAX_SCAN_BODY_BYTES: usize = 1024;

/// Custom Query extractor that turns deserialization failures into structured JSON `400 Bad Request`.
pub struct ValidatedQuery<T>(pub T);

impl<S, T> FromRequestParts<S> for ValidatedQuery<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        Query::<T>::from_request_parts(parts, state)
            .await
            .map(|Query(inner)| ValidatedQuery(inner))
            .map_err(|_| ApiError::BadRequest("Invalid query parameters".to_string()))
    }
}

#[derive(Debug, Deserialize)]
pub struct DevicesParams {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub status: Option<String>,
    pub search: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EventsParams {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub changes_only: Option<bool>,
    pub device_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DeviceEventsParams {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub changes_only: Option<bool>,
}

/// Build the Axum router exposing both PRD (`/api/*`, `/ws`) and versioned (`/api/v1/*`) endpoints.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        // PRD endpoints
        .route("/api/health", get(get_health))
        .route("/api/network", get(get_network))
        .route("/api/devices", get(list_devices))
        .route("/api/devices/{id}", get(get_device))
        .route("/api/devices/{id}/events", get(get_device_events))
        .route("/api/events", get(list_events))
        .route("/api/topology", get(get_topology))
        .route(
            "/api/scan",
            post(trigger_scan).layer(DefaultBodyLimit::max(MAX_SCAN_BODY_BYTES)),
        )
        .route("/ws", get(ws_events_handler))
        // Versioned /api/v1 endpoints
        .route("/api/v1/health", get(get_health))
        .route("/api/v1/network", get(get_network))
        .route("/api/v1/devices", get(list_devices))
        .route("/api/v1/devices/{id}", get(get_device))
        .route("/api/v1/devices/{id}/events", get(get_device_events))
        .route("/api/v1/events", get(list_events))
        .route("/api/v1/topology", get(get_topology))
        .route(
            "/api/v1/scan",
            post(trigger_scan).layer(DefaultBodyLimit::max(MAX_SCAN_BODY_BYTES)),
        )
        .route("/api/v1/ws/events", get(ws_events_handler))
        .fallback(serve_spa)
        .layer(middleware::from_fn(loopback_cors))
        .with_state(state)
}

fn content_type_for_path(path: &StdPath) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

async fn serve_spa(State(state): State<AppState>, method: Method, uri: Uri) -> Response {
    let raw_path = uri.path();
    if raw_path == "/api" || raw_path.starts_with("/api/") || raw_path == "/ws" {
        return ApiError::NotFound("API endpoint not found".to_string()).into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }

    let Some(web_dir) = state.config.web_dir.clone() else {
        return ApiError::NotFound("Frontend UI bundle is not configured".to_string())
            .into_response();
    };

    let rel = raw_path.trim_start_matches('/').to_owned();
    if rel.contains("..") || rel.contains('\\') {
        return StatusCode::BAD_REQUEST.into_response();
    }

    let served = task::spawn_blocking(move || -> Option<(&'static str, Vec<u8>)> {
        let canonical_root = std::fs::canonicalize(&web_dir).ok()?;
        let candidate = if rel.is_empty() {
            canonical_root.join("index.html")
        } else {
            canonical_root.join(rel)
        };

        let target = if let Ok(canon) = std::fs::canonicalize(&candidate)
            && canon.starts_with(&canonical_root)
            && canon.is_file()
        {
            canon
        } else {
            let index = std::fs::canonicalize(canonical_root.join("index.html")).ok()?;
            if !index.starts_with(&canonical_root) || !index.is_file() {
                return None;
            }
            index
        };

        let bytes = std::fs::read(&target).ok()?;
        Some((content_type_for_path(&target), bytes))
    })
    .await
    .ok()
    .flatten();

    let Some((mime, bytes)) = served else {
        return ApiError::NotFound("Frontend UI bundle is not available".to_string())
            .into_response();
    };

    let body = if method == Method::HEAD {
        axum::body::Body::empty()
    } else {
        axum::body::Body::from(bytes)
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, HeaderValue::from_static(mime))
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

const ALLOWED_LOOPBACK_PORTS: &[&str] = &["5173", "4173", "8080"];

fn is_loopback_origin(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://") else {
        return false;
    };
    if rest.contains('/') {
        return false;
    }
    let valid_host_and_port = |host: &str| -> bool {
        let Some(port_str) = rest.strip_prefix(host).and_then(|s| s.strip_prefix(':')) else {
            return false;
        };
        ALLOWED_LOOPBACK_PORTS.contains(&port_str)
    };
    valid_host_and_port("localhost")
        || valid_host_and_port("127.0.0.1")
        || valid_host_and_port("[::1]")
}

async fn loopback_cors(req: Request, next: Next) -> Response {
    let origin = req
        .headers()
        .get(ORIGIN)
        .and_then(|v| v.to_str().ok())
        .filter(|v| is_loopback_origin(v))
        .and_then(|v| HeaderValue::from_str(v).ok());

    if req.method() == Method::OPTIONS
        && let Some(origin_val) = origin
    {
        return (
            StatusCode::NO_CONTENT,
            [
                (ACCESS_CONTROL_ALLOW_ORIGIN, origin_val),
                (
                    ACCESS_CONTROL_ALLOW_METHODS,
                    HeaderValue::from_static("GET, POST, OPTIONS"),
                ),
                (
                    ACCESS_CONTROL_ALLOW_HEADERS,
                    HeaderValue::from_static("Content-Type"),
                ),
                (VARY, HeaderValue::from_static("Origin")),
            ],
        )
            .into_response();
    }

    let mut response = next.run(req).await;
    if let Some(origin_val) = origin {
        let headers = response.headers_mut();
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin_val);
        headers.insert(VARY, HeaderValue::from_static("Origin"));
    }
    response
}

fn validate_device_id(id: &str) -> Result<(), ApiError> {
    if id.is_empty() || id.len() > MAX_DEVICE_ID_LEN {
        return Err(ApiError::BadRequest("Invalid device ID".to_string()));
    }
    let valid = id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'_' | b'-'));
    if !valid {
        return Err(ApiError::BadRequest("Invalid device ID".to_string()));
    }
    Ok(())
}

fn validate_pagination(
    limit: Option<usize>,
    offset: Option<usize>,
    default_limit: usize,
    max_limit: usize,
) -> Result<(usize, usize), ApiError> {
    let limit = limit.unwrap_or(default_limit);
    if limit == 0 || limit > max_limit {
        return Err(ApiError::BadRequest(format!(
            "limit must be between 1 and {max_limit}"
        )));
    }
    let offset = offset.unwrap_or(0);
    if offset > MAX_OFFSET {
        return Err(ApiError::BadRequest(format!(
            "offset must be at most {MAX_OFFSET}"
        )));
    }
    Ok((limit, offset))
}

async fn run_db<F, T>(db_path: PathBuf, f: F) -> Result<T, ApiError>
where
    F: FnOnce(DeviceStore) -> Result<T, ApiError> + Send + 'static,
    T: Send + 'static,
{
    task::spawn_blocking(move || {
        let store = DeviceStore::open(&db_path).map_err(ApiError::from_db)?;
        f(store)
    })
    .await
    .map_err(|e| {
        tracing::error!("Database blocking task failed: {}", e);
        ApiError::Internal("Database operation failed".to_string())
    })?
}

async fn get_health(State(state): State<AppState>) -> Result<Json<HealthResponse>, ApiError> {
    let version = run_db(state.config.db_path.clone(), |store| {
        store.schema_version().map_err(ApiError::from_db)
    })
    .await?;

    if version < 1 {
        return Err(ApiError::Internal(
            "Database schema is not initialized".to_string(),
        ));
    }

    Ok(Json(HealthResponse {
        status: "ok".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        database: "ok".to_string(),
    }))
}

async fn get_network(State(state): State<AppState>) -> Result<Json<NetworkResponse>, ApiError> {
    let provider = state.network_provider.clone();
    let ctx = task::spawn_blocking(move || provider.current_context())
        .await
        .map_err(|e| {
            tracing::error!("Network detection task failed: {}", e);
            ApiError::Internal("Failed to detect network context".to_string())
        })?
        .map_err(ApiError::from_scanner)?;

    Ok(Json(NetworkResponse::from(&ctx)))
}

async fn list_devices(
    State(state): State<AppState>,
    ValidatedQuery(params): ValidatedQuery<DevicesParams>,
) -> Result<Json<DevicesListResponse>, ApiError> {
    let (limit, offset) = validate_pagination(
        params.limit,
        params.offset,
        state.config.default_limit,
        state.config.max_limit,
    )?;

    let status_filter = match params
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => {
            let norm = s.to_ascii_lowercase();
            if !matches!(norm.as_str(), "online" | "offline" | "unknown") {
                return Err(ApiError::BadRequest(
                    "status must be one of: online, offline, unknown".to_string(),
                ));
            }
            Some(norm)
        }
        None => None,
    };

    let search_filter = match params
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => {
            if s.len() > MAX_DEVICE_ID_LEN {
                return Err(ApiError::BadRequest(format!(
                    "search must be at most {MAX_DEVICE_ID_LEN} characters"
                )));
            }
            Some(s.to_string())
        }
        None => None,
    };

    let (devices, total) = run_db(state.config.db_path.clone(), move |store| {
        let (rows, total) = store
            .query_devices(
                status_filter.as_deref(),
                search_filter.as_deref(),
                limit,
                offset,
            )
            .map_err(ApiError::from_db)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let addrs = store.list_addresses(&row.id).map_err(ApiError::from_db)?;
            let svcs = store.list_services(&row.id).unwrap_or_default();
            items.push(DeviceResponse::from_rows_with_services(row, addrs, svcs));
        }
        Ok((items, total))
    })
    .await?;

    Ok(Json(DevicesListResponse {
        devices,
        pagination: PaginationMeta {
            limit,
            offset,
            total,
        },
    }))
}

async fn get_device(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<DeviceResponse>, ApiError> {
    validate_device_id(&id)?;

    let device = run_db(state.config.db_path.clone(), move |store| {
        let row = store.get_device(&id).map_err(ApiError::from_db)?;
        let addrs = store.list_addresses(&row.id).map_err(ApiError::from_db)?;
        let svcs = store.list_services(&row.id).unwrap_or_default();
        Ok(DeviceResponse::from_rows_with_services(row, addrs, svcs))
    })
    .await?;

    Ok(Json(device))
}

async fn get_device_events(
    State(state): State<AppState>,
    Path(id): Path<String>,
    ValidatedQuery(params): ValidatedQuery<DeviceEventsParams>,
) -> Result<Json<DeviceEventsResponse>, ApiError> {
    validate_device_id(&id)?;
    let (limit, offset) = validate_pagination(
        params.limit,
        params.offset,
        state.config.default_limit,
        state.config.max_limit,
    )?;
    let changes_only = params.changes_only.unwrap_or(false);
    let device_id_resp = id.clone();

    let events = run_db(state.config.db_path.clone(), move |store| {
        // Ensure device exists so unknown device IDs return 404.
        let _ = store.get_device(&id).map_err(ApiError::from_db)?;
        let rows = store
            .list_events_paginated(&id, limit, offset, changes_only)
            .map_err(ApiError::from_db)?;
        Ok(rows
            .into_iter()
            .map(EventResponse::from)
            .collect::<Vec<_>>())
    })
    .await?;

    let returned = events.len();
    Ok(Json(DeviceEventsResponse {
        device_id: device_id_resp,
        events,
        limit,
        offset,
        returned,
    }))
}

async fn list_events(
    State(state): State<AppState>,
    ValidatedQuery(params): ValidatedQuery<EventsParams>,
) -> Result<Json<EventsListResponse>, ApiError> {
    let (limit, offset) = validate_pagination(
        params.limit,
        params.offset,
        state.config.default_limit,
        state.config.max_limit,
    )?;
    if let Some(ref dev_id) = params.device_id {
        validate_device_id(dev_id)?;
    }
    let changes_only = params.changes_only.unwrap_or(false);
    let device_id_filter = params.device_id;

    let events = run_db(state.config.db_path.clone(), move |store| {
        let rows = if let Some(ref dev_id) = device_id_filter {
            store
                .list_events_paginated(dev_id, limit, offset, changes_only)
                .map_err(ApiError::from_db)?
        } else {
            store
                .list_all_events_paginated(limit, offset, changes_only)
                .map_err(ApiError::from_db)?
        };
        Ok(rows
            .into_iter()
            .map(EventResponse::from)
            .collect::<Vec<_>>())
    })
    .await?;

    let returned = events.len();
    Ok(Json(EventsListResponse {
        events,
        limit,
        offset,
        returned,
    }))
}

async fn get_topology(State(state): State<AppState>) -> Result<Json<TopologyResponse>, ApiError> {
    let devices = run_db(state.config.db_path.clone(), |store| {
        store.load_all_devices().map_err(ApiError::from_db)
    })
    .await?;

    let provider = state.network_provider.clone();
    let ctx = task::spawn_blocking(move || provider.current_context().ok())
        .await
        .map_err(|e| {
            tracing::error!("Network context check failed during topology build: {}", e);
            ApiError::Internal("Failed to build topology".to_string())
        })?;

    let graph = state
        .topology_engine
        .build(ctx.as_ref(), &devices)
        .map_err(|e| {
            tracing::error!("Topology generation failed: {}", e);
            ApiError::Internal("Failed to build topology".to_string())
        })?;

    Ok(Json(TopologyResponse::from_graph(graph, ctx.is_some())))
}

async fn trigger_scan(
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Json<ScanResponse>, ApiError> {
    if body.len() > MAX_SCAN_BODY_BYTES {
        return Err(ApiError::PayloadTooLarge(
            "Request body too large".to_string(),
        ));
    }
    if !body.is_empty() {
        let parsed: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|_| ApiError::BadRequest("Invalid JSON request body".to_string()))?;
        if !parsed.is_object() {
            return Err(ApiError::BadRequest(
                "Request body must be a JSON object".to_string(),
            ));
        }
    }

    // Prevent concurrent scans (both overlapping HTTP POST /scan calls and active LiveMonitor scans).
    let _guard = state
        .scan_lock
        .try_lock()
        .map_err(|_| ApiError::Conflict("A network scan is already in progress".to_string()))?;

    let provider = state.network_provider.clone();
    let ctx = task::spawn_blocking(move || provider.current_context())
        .await
        .map_err(|e| {
            tracing::error!("Network detection task failed during scan: {}", e);
            ApiError::Internal("Failed to detect network context".to_string())
        })?
        .map_err(ApiError::from_scanner)?;

    let started = Instant::now();
    let scan_fut = state.scan_runner.run_scan(&ctx);
    let (devices, diagnostics) = tokio::time::timeout(state.config.scan_timeout, scan_fut)
        .await
        .map_err(|_| ApiError::GatewayTimeout("Network scan timed out".to_string()))?
        .map_err(|e| {
            tracing::error!("Triggered scan execution failed: {}", e);
            ApiError::Internal("Network scan failed".to_string())
        })?;

    let devices_discovered = devices.len();
    let degraded = diagnostics.is_degraded();
    if degraded {
        tracing::warn!(
            failed_methods = ?diagnostics.failed_methods,
            "Triggered network scan completed in degraded mode"
        );
    }
    let failed_methods: Vec<ScanMethodFailure> = diagnostics
        .failed_methods
        .iter()
        .map(|raw| sanitize_scan_failure(raw))
        .collect();

    let timestamp_ms = database::system_time_to_ms(SystemTime::now()).unwrap_or(0);

    let (persisted, failed_persists, emitted_events) =
        run_db(state.config.db_path.clone(), move |mut store| {
            let mut ok_count = 0usize;
            let mut err_count = 0usize;
            let mut events = Vec::new();

            for dev in &devices {
                let prev_row = store.get_device(&dev.id).ok();
                let prev_ips: BTreeSet<String> = if prev_row.is_some() {
                    store
                        .list_addresses(&dev.id)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|a| a.ip)
                        .collect()
                } else {
                    BTreeSet::new()
                };

                match store.upsert_device(dev) {
                    Ok(()) => {
                        ok_count += 1;
                        let new_ips: BTreeSet<String> =
                            dev.ip_addresses.iter().map(ToString::to_string).collect();
                        if let Some(prev) = prev_row {
                            let prev_hosts: BTreeSet<String> =
                                prev.hostnames().unwrap_or_default().into_iter().collect();
                            let hosts_changed =
                                dev.hostnames.iter().any(|h| !prev_hosts.contains(h));
                            let vendor_changed = dev.vendor.is_some() && dev.vendor != prev.vendor;
                            let ips_changed = new_ips.iter().any(|ip| !prev_ips.contains(ip));
                            let was_offline = prev.status != "online";
                            if hosts_changed || vendor_changed || ips_changed || was_offline {
                                let meta = serde_json::json!({
                                    "source": "manual_scan",
                                    "vendor": dev.vendor,
                                    "hostnames": dev.hostnames,
                                    "ip_addresses": new_ips,
                                });
                                let ev = MonitoringEvent::new(
                                    dev.id.clone(),
                                    MonitoringEventType::DeviceChanged,
                                    timestamp_ms,
                                    meta,
                                );
                                let _ = store.insert_event(
                                    Some(&ev.device_id),
                                    ev.event_type.as_str(),
                                    ev.timestamp_ms,
                                    &ev.metadata,
                                );
                                events.push(ev);
                            }
                        } else {
                            let meta = serde_json::json!({
                                "source": "manual_scan",
                                "vendor": dev.vendor,
                                "hostnames": dev.hostnames,
                                "ip_addresses": new_ips,
                            });
                            let ev = MonitoringEvent::new(
                                dev.id.clone(),
                                MonitoringEventType::DeviceFirstObserved,
                                timestamp_ms,
                                meta,
                            );
                            let _ = store.insert_event(
                                Some(&ev.device_id),
                                ev.event_type.as_str(),
                                ev.timestamp_ms,
                                &ev.metadata,
                            );
                            events.push(ev);
                        }
                    }
                    Err(e) => {
                        err_count += 1;
                        tracing::warn!("Failed to persist scanned device: {}", e);
                    }
                }
            }

            Ok((ok_count, err_count, events))
        })
        .await?;

    for ev in emitted_events {
        let _ = state.event_tx.send(ev);
    }

    let duration_ms = started.elapsed().as_millis() as u64;

    Ok(Json(ScanResponse {
        status: "completed".to_string(),
        devices_discovered,
        persisted,
        failed_persists,
        degraded,
        failed_methods,
        duration_ms,
        timestamp_ms,
        timestamp_utc: database::format_timestamp_utc(timestamp_ms),
    }))
}

pub fn sanitize_scan_failure(raw: &str) -> ScanMethodFailure {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("permission denied") {
        ScanMethodFailure {
            code: "permission_denied".to_string(),
            message: "Discovery method lacked required network socket permissions".to_string(),
        }
    } else if lower.contains("timeout") {
        ScanMethodFailure {
            code: "timeout".to_string(),
            message: "Discovery method timed out".to_string(),
        }
    } else if lower.contains("unsupported interface") {
        ScanMethodFailure {
            code: "unsupported_interface".to_string(),
            message: "Active interface is unsupported for this discovery method".to_string(),
        }
    } else if lower.contains("socket error") {
        ScanMethodFailure {
            code: "socket_error".to_string(),
            message: "Discovery method encountered a network socket error".to_string(),
        }
    } else {
        ScanMethodFailure {
            code: "method_failed".to_string(),
            message: "Discovery method failed".to_string(),
        }
    }
}
