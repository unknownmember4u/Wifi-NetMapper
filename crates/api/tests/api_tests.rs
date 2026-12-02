use api::{
    ApiConfig, ApiServerError, AppState, CoordinatedScanSource, MonitorSupervisorConfig,
    NetworkContextProvider, ScanRunner, bind_listener, build_router, serve_with_listener,
    spawn_event_bridge, spawn_monitor_supervisor,
};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use database::DeviceStore;
use futures::StreamExt;
use http_body_util::BodyExt;
use ipnet::IpNet;
use monitor::{
    LiveMonitor, MonitorConfig, MonitoringEvent, MonitoringEventType, ScanDiagnostics, ScanSource,
};
use scanner::device::Device;
use scanner::interface::{InterfaceState, NetworkContext, NetworkInterface, ScannerError};
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tempfile::TempDir;
use tokio::sync::{Notify, mpsc, watch};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tower::ServiceExt;

fn mock_context() -> NetworkContext {
    let address = IpNet::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 10)), 24).unwrap();
    let network = address.trunc();
    NetworkContext {
        interface: NetworkInterface {
            name: "wlan0".to_string(),
            index: Some(2),
            mac: Some("90:0F:0C:1C:D0:7B".to_string()),
            ipv4: vec![address],
            ipv6: Vec::new(),
            state: InterfaceState::Up,
        },
        address,
        gateway: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
        network,
    }
}

fn make_device(id: &str, ip: Ipv4Addr, mac: Option<&str>, ts_secs: u64) -> Device {
    let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(ts_secs);
    let mut d = Device::new(id.to_string(), Some("wlan0".to_string()), ts);
    d.add_ip(ip);
    if let Some(m) = mac {
        d.add_mac(m.to_string());
    }
    d.status = scanner::device::DeviceStatus::Online;
    d
}

struct MockNetworkProvider {
    result: Result<NetworkContext, ScannerError>,
}

impl MockNetworkProvider {
    fn available(ctx: NetworkContext) -> Self {
        Self { result: Ok(ctx) }
    }

    fn unavailable() -> Self {
        Self {
            result: Err(ScannerError::NoActiveInterface),
        }
    }
}

impl NetworkContextProvider for MockNetworkProvider {
    fn current_context(&self) -> Result<NetworkContext, ScannerError> {
        match &self.result {
            Ok(ctx) => Ok(ctx.clone()),
            Err(ScannerError::NoActiveInterface) => Err(ScannerError::NoActiveInterface),
            Err(ScannerError::GatewayNotFound) => Err(ScannerError::GatewayNotFound),
            Err(_) => Err(ScannerError::InvalidNetwork),
        }
    }
}

struct MockScanRunner {
    devices: Vec<Device>,
    delay: Duration,
    started_notify: Option<Arc<Notify>>,
    release_notify: Option<Arc<Notify>>,
}

#[async_trait]
impl ScanRunner for MockScanRunner {
    async fn run_scan(
        &self,
        _ctx: &NetworkContext,
    ) -> Result<(Vec<Device>, ScanDiagnostics), String> {
        if let Some(n) = &self.started_notify {
            n.notify_one();
        }
        if let Some(n) = &self.release_notify {
            n.notified().await;
        }
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        Ok((self.devices.clone(), ScanDiagnostics::default()))
    }
}

struct ScriptedScanSource {
    scans: Mutex<Vec<(Vec<Device>, ScanDiagnostics)>>,
    call_count: Arc<AtomicUsize>,
}

#[async_trait]
impl ScanSource for ScriptedScanSource {
    async fn scan(&self) -> Result<(Vec<Device>, ScanDiagnostics), String> {
        self.call_count.fetch_add(1, Ordering::SeqCst);
        let mut guard = self.scans.lock().unwrap();
        if guard.is_empty() {
            Ok((Vec::new(), ScanDiagnostics::default()))
        } else {
            Ok(guard.remove(0))
        }
    }
}

fn setup_temp_db() -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("test.db");
    let _store = DeviceStore::open(&db_path).unwrap();
    (dir, db_path)
}

async fn json_body(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn test_default_loopback_bind_configuration() {
    let cfg = ApiConfig::default();
    assert_eq!(cfg.bind_addr, IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_eq!(cfg.port, 8080);
    assert_eq!(cfg.socket_addr(), SocketAddr::from(([127, 0, 0, 1], 8080)));
    assert!(cfg.is_loopback());

    let lan_cfg = ApiConfig {
        bind_addr: IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)),
        ..ApiConfig::default()
    };
    assert!(!lan_cfg.is_loopback());
}

#[tokio::test]
async fn test_health_endpoint() {
    let (_dir, db_path) = setup_temp_db();
    let (_shutdown_tx, shutdown_rx) = watch::channel(false);
    let cfg = ApiConfig {
        db_path,
        ..ApiConfig::default()
    };
    let app = build_router(AppState::new(cfg, shutdown_rx));

    for path in ["/api/health", "/api/v1/health"] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = json_body(resp).await;
        assert_eq!(body["status"], "ok");
        assert_eq!(body["database"], "ok");
        assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    }
}

#[tokio::test]
async fn test_network_endpoint_available_and_unavailable() {
    let (_dir, db_path) = setup_temp_db();
    let (_shutdown_tx, shutdown_rx) = watch::channel(false);
    let cfg = ApiConfig {
        db_path: db_path.clone(),
        ..ApiConfig::default()
    };

    let state_ok = AppState::new(cfg.clone(), shutdown_rx.clone())
        .with_network_provider(Arc::new(MockNetworkProvider::available(mock_context())));
    let app_ok = build_router(state_ok);

    for path in ["/api/network", "/api/v1/network"] {
        let resp = app_ok
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = json_body(resp).await;
        assert_eq!(body["interface"]["name"], "wlan0");
        assert_eq!(body["address"], "10.0.0.10/24");
        assert_eq!(body["subnet"], "10.0.0.0/24");
        assert_eq!(body["gateway"], "10.0.0.1");
    }

    let state_err = AppState::new(cfg, shutdown_rx)
        .with_network_provider(Arc::new(MockNetworkProvider::unavailable()));
    let resp = build_router(state_err)
        .oneshot(
            Request::builder()
                .uri("/api/v1/network")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = json_body(resp).await;
    assert_eq!(body["error"]["code"], "network_unavailable");
}

#[tokio::test]
async fn test_devices_list_detail_pagination_and_not_found() {
    let (_dir, db_path) = setup_temp_db();
    {
        let mut store = DeviceStore::open(&db_path).unwrap();
        let mut d1 = make_device(
            "mac:00:11:22:33:44:01",
            Ipv4Addr::new(10, 0, 0, 11),
            Some("00:11:22:33:44:01"),
            1_700_000_001,
        );
        d1.hostnames.insert("printer.local".to_string());
        d1.vendor = Some("Brother".to_string());

        let d2 = make_device(
            "mac:00:11:22:33:44:02",
            Ipv4Addr::new(10, 0, 0, 12),
            Some("00:11:22:33:44:02"),
            1_700_000_002,
        );
        let d3 = make_device(
            "mac:00:11:22:33:44:03",
            Ipv4Addr::new(10, 0, 0, 13),
            Some("00:11:22:33:44:03"),
            1_700_000_003,
        );
        store.upsert_device(&d1).unwrap();
        store.upsert_device(&d2).unwrap();
        store.upsert_device(&d3).unwrap();
    }

    let (_shutdown_tx, shutdown_rx) = watch::channel(false);
    let app = build_router(AppState::new(
        ApiConfig {
            db_path,
            ..ApiConfig::default()
        },
        shutdown_rx,
    ));

    // Paginated list
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/devices?limit=2&offset=0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_body(resp).await;
    assert_eq!(body["pagination"]["total"], 3);
    assert_eq!(body["pagination"]["limit"], 2);
    assert_eq!(body["devices"].as_array().unwrap().len(), 2);

    // Second page
    let resp2 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/devices?limit=2&offset=2")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let body2 = json_body(resp2).await;
    assert_eq!(body2["devices"].as_array().unwrap().len(), 1);
    assert_eq!(body2["devices"][0]["id"], "mac:00:11:22:33:44:01");

    // Device detail including addresses and hostnames
    let detail = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/devices/mac:00:11:22:33:44:01")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail.status(), StatusCode::OK);
    let detail_json = json_body(detail).await;
    assert_eq!(detail_json["vendor"], "Brother");
    assert_eq!(detail_json["hostnames"][0], "printer.local");
    assert_eq!(detail_json["addresses"][0]["ip"], "10.0.0.11");

    // Not found
    let missing = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/devices/mac:ff:ff:ff:ff:ff:00")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let missing_json = json_body(missing).await;
    assert_eq!(missing_json["error"]["code"], "not_found");
}

#[tokio::test]
async fn test_events_retrieval_device_events_and_limits() {
    let (_dir, db_path) = setup_temp_db();
    {
        let mut store = DeviceStore::open(&db_path).unwrap();
        let d = make_device(
            "mac:aa:bb:cc:dd:ee:01",
            Ipv4Addr::new(10, 0, 0, 50),
            Some("aa:bb:cc:dd:ee:01"),
            1_700_000_000,
        );
        // Inserts an 'observed' audit event
        store.upsert_device(&d).unwrap();
        // Insert semantic events
        store
            .insert_event(
                Some("mac:aa:bb:cc:dd:ee:01"),
                "device_first_observed",
                1_700_000_010_000,
                &serde_json::json!({"ip": "10.0.0.50"}),
            )
            .unwrap();
        store
            .insert_event(
                Some("mac:aa:bb:cc:dd:ee:01"),
                "device_changed",
                1_700_000_020_000,
                &serde_json::json!({"changes": ["hostname_added"]}),
            )
            .unwrap();
    }

    let (_shutdown_tx, shutdown_rx) = watch::channel(false);
    let app = build_router(AppState::new(
        ApiConfig {
            db_path,
            ..ApiConfig::default()
        },
        shutdown_rx,
    ));

    // Bounded limit
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/events?limit=2")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_body(resp).await;
    assert_eq!(body["returned"], 2);
    assert_eq!(body["events"][0]["event_type"], "device_changed");

    // changes_only excludes 'observed'
    let resp_changes = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/events?changes_only=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_changes.status(), StatusCode::OK);
    let body_changes = json_body(resp_changes).await;
    assert_eq!(body_changes["returned"], 2);

    // Per-device events
    let dev_ev = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/devices/mac:aa:bb:cc:dd:ee:01/events?limit=1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dev_ev.status(), StatusCode::OK);
    let dev_ev_json = json_body(dev_ev).await;
    assert_eq!(dev_ev_json["device_id"], "mac:aa:bb:cc:dd:ee:01");
    assert_eq!(dev_ev_json["returned"], 1);

    // Per-device events for missing device -> 404
    let missing_ev = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/devices/mac:11:11:11:11:11:11/events")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_ev.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_topology_endpoint_with_and_without_context() {
    let (_dir, db_path) = setup_temp_db();
    {
        let mut store = DeviceStore::open(&db_path).unwrap();
        let gw = make_device(
            "mac:00:11:22:00:00:01",
            Ipv4Addr::new(10, 0, 0, 1),
            Some("00:11:22:00:00:01"),
            1_700_000_000,
        );
        let client = make_device(
            "mac:00:11:22:00:00:55",
            Ipv4Addr::new(10, 0, 0, 55),
            Some("00:11:22:00:00:55"),
            1_700_000_000,
        );
        store.upsert_device_record(&gw).unwrap();
        store.upsert_device_record(&client).unwrap();
    }

    let (_shutdown_tx, shutdown_rx) = watch::channel(false);
    let cfg = ApiConfig {
        db_path,
        ..ApiConfig::default()
    };

    let state_with_ctx = AppState::new(cfg.clone(), shutdown_rx.clone())
        .with_network_provider(Arc::new(MockNetworkProvider::available(mock_context())));
    let resp = build_router(state_with_ctx)
        .oneshot(
            Request::builder()
                .uri("/api/topology")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_body(resp).await;
    assert_eq!(body["network_context_available"], true);
    assert_eq!(body["node_count"], 3); // interface:wlan0, gateway, client
    assert_eq!(body["nodes"]["mac:00:11:22:00:00:01"]["kind"], "gateway");
    assert_eq!(body["nodes"]["interface:wlan0"]["kind"], "local_interface");
    assert_eq!(body["edge_count"], 3); // DefaultGateway + 2x L2Reachability

    // Without network context: still builds device nodes cleanly
    let state_no_ctx = AppState::new(cfg, shutdown_rx)
        .with_network_provider(Arc::new(MockNetworkProvider::unavailable()));
    let resp_no_ctx = build_router(state_no_ctx)
        .oneshot(
            Request::builder()
                .uri("/api/v1/topology")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_no_ctx.status(), StatusCode::OK);
    let body_no_ctx = json_body(resp_no_ctx).await;
    assert_eq!(body_no_ctx["network_context_available"], false);
    assert_eq!(body_no_ctx["node_count"], 2);
}

#[tokio::test]
async fn test_invalid_parameters_and_sanitized_errors() {
    let (_dir, db_path) = setup_temp_db();
    let (_shutdown_tx, shutdown_rx) = watch::channel(false);
    let app = build_router(AppState::new(
        ApiConfig {
            db_path,
            ..ApiConfig::default()
        },
        shutdown_rx.clone(),
    ));

    let bad_queries = [
        "/api/devices?limit=0",
        "/api/devices?limit=999",
        "/api/devices?limit=abc",
        "/api/devices?offset=100001",
        "/api/events?limit=0",
        "/api/events?device_id=bad$id",
        "/api/devices/bad$id",
    ];

    for uri in bad_queries {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "Expected 400 for {uri}"
        );
        let body = json_body(resp).await;
        assert_eq!(body["error"]["code"], "bad_request");
    }

    // Internal DB errors must NOT leak filesystem paths
    let bad_db_path = std::path::PathBuf::from("/proc/self/mem/secret/path/devices.db");
    let bad_app = build_router(AppState::new(
        ApiConfig {
            db_path: bad_db_path,
            ..ApiConfig::default()
        },
        shutdown_rx,
    ));
    let resp = bad_app
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let raw = serde_json::to_string(&json_body(resp).await).unwrap();
    assert!(!raw.contains("/proc/self/mem"));
    assert!(!raw.contains("devices.db"));
}

#[tokio::test]
async fn test_post_scan_success_conflict_and_timeout() {
    let (_dir, db_path) = setup_temp_db();
    let (_shutdown_tx, shutdown_rx) = watch::channel(false);

    // 1. Successful scan persists devices
    let discovered = make_device(
        "mac:12:34:56:78:90:ab",
        Ipv4Addr::new(10, 0, 0, 77),
        Some("12:34:56:78:90:ab"),
        1_700_000_000,
    );
    let cfg = ApiConfig {
        db_path: db_path.clone(),
        scan_timeout: Duration::from_secs(2),
        ..ApiConfig::default()
    };
    let state = AppState::new(cfg.clone(), shutdown_rx.clone())
        .with_network_provider(Arc::new(MockNetworkProvider::available(mock_context())))
        .with_scan_runner(Arc::new(MockScanRunner {
            devices: vec![discovered],
            delay: Duration::ZERO,
            started_notify: None,
            release_notify: None,
        }));
    let app = build_router(state);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/scan")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_body(resp).await;
    assert_eq!(body["status"], "completed");
    assert_eq!(body["devices_discovered"], 1);
    assert_eq!(body["persisted"], 1);

    let store = DeviceStore::open(&db_path).unwrap();
    assert!(store.get_device("mac:12:34:56:78:90:ab").is_ok());

    // 2. Invalid JSON body rejected with 400
    let bad_body_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/scan")
                .body(Body::from("not-json"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_body_resp.status(), StatusCode::BAD_REQUEST);

    // 3. Concurrent scan returns 409 Conflict
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let slow_state = AppState::new(cfg.clone(), shutdown_rx.clone())
        .with_network_provider(Arc::new(MockNetworkProvider::available(mock_context())))
        .with_scan_runner(Arc::new(MockScanRunner {
            devices: vec![],
            delay: Duration::ZERO,
            started_notify: Some(started.clone()),
            release_notify: Some(release.clone()),
        }));
    let slow_app = build_router(slow_state);

    let first_req = tokio::spawn({
        let app = slow_app.clone();
        async move {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/scan")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
        }
    });

    started.notified().await;

    let second_resp = slow_app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/scan")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(second_resp.status(), StatusCode::CONFLICT);
    let conflict_json = json_body(second_resp).await;
    assert_eq!(conflict_json["error"]["code"], "scan_in_progress");

    release.notify_one();
    assert_eq!(first_req.await.unwrap().status(), StatusCode::OK);

    // 4. Scan timeout returns 504 Gateway Timeout
    let timeout_state = AppState::new(
        ApiConfig {
            db_path,
            scan_timeout: Duration::from_millis(30),
            ..ApiConfig::default()
        },
        shutdown_rx,
    )
    .with_network_provider(Arc::new(MockNetworkProvider::available(mock_context())))
    .with_scan_runner(Arc::new(MockScanRunner {
        devices: vec![],
        delay: Duration::from_millis(200),
        started_notify: None,
        release_notify: None,
    }));
    let timeout_resp = build_router(timeout_state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/scan")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(timeout_resp.status(), StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(
        json_body(timeout_resp).await["error"]["code"],
        "scan_timeout"
    );
}

#[tokio::test]
async fn test_websocket_receives_live_monitor_events_and_shuts_down() {
    let (_dir, db_path) = setup_temp_db();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let cfg = ApiConfig {
        bind_addr: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        db_path: db_path.clone(),
        ..ApiConfig::default()
    };

    let state = AppState::new(cfg.clone(), shutdown_rx.clone());
    let listener = bind_listener(cfg.socket_addr()).await.unwrap();
    let addr = listener.local_addr().unwrap();

    // Wire a real LiveMonitor using CoordinatedScanSource + ScriptedScanSource
    let dev1 = make_device(
        "mac:00:aa:bb:cc:dd:01",
        Ipv4Addr::new(10, 0, 0, 21),
        Some("00:aa:bb:cc:dd:01"),
        1_700_000_000,
    );
    let mut dev1_updated = dev1.clone();
    dev1_updated.hostnames.insert("laptop.local".to_string());

    let scripted = Arc::new(ScriptedScanSource {
        scans: Mutex::new(vec![
            (vec![dev1.clone()], ScanDiagnostics::default()), // FirstObserved
            (vec![dev1.clone()], ScanDiagnostics::default()), // Unchanged -> 0 events
            (vec![dev1_updated], ScanDiagnostics::default()), // DeviceChanged
        ]),
        call_count: Arc::new(AtomicUsize::new(0)),
    });
    let coordinated = Arc::new(CoordinatedScanSource::new(
        scripted,
        state.scan_lock.clone(),
    ));
    let monitor = LiveMonitor::new(
        MonitorConfig::new(Duration::from_millis(40), 2),
        db_path,
        coordinated,
    );

    let (mpsc_tx, mpsc_rx) = mpsc::channel(32);
    let bridge_handle = spawn_event_bridge(mpsc_rx, state.event_tx.clone());

    let server_handle = tokio::spawn(serve_with_listener(
        listener,
        state.clone(),
        shutdown_rx.clone(),
    ));

    // Connect WebSocket client before starting monitor
    let ws_url = format!("ws://{addr}/ws");
    let (mut ws_stream, _) = connect_async(&ws_url).await.unwrap();

    let monitor_handle = tokio::spawn({
        let s_rx = shutdown_rx.clone();
        async move { monitor.run(mpsc_tx, s_rx, Some(3)).await.unwrap() }
    });

    // Expect device_first_observed
    let msg1 = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let ev1: Value = serde_json::from_str(msg1.to_text().unwrap()).unwrap();
    assert_eq!(ev1["event_type"], "device_first_observed");
    assert_eq!(ev1["device_id"], "mac:00:aa:bb:cc:dd:01");
    assert!(ev1["timestamp"].is_number());
    assert!(ev1["metadata"].is_object());

    // Expect device_changed (scan 2 unchanged snapshot must NOT emit an event)
    let msg2 = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let ev2: Value = serde_json::from_str(msg2.to_text().unwrap()).unwrap();
    assert_eq!(ev2["event_type"], "device_changed");
    assert_eq!(ev2["device_id"], "mac:00:aa:bb:cc:dd:01");

    monitor_handle.await.unwrap();

    // Verify graceful shutdown closes WebSocket and server task
    shutdown_tx.send(true).unwrap();

    let close_res = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap();
    if let Some(Ok(frame)) = close_res {
        assert!(matches!(frame, WsMsg::Close(_)));
    }

    tokio::time::timeout(Duration::from_secs(2), server_handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    bridge_handle.await.unwrap();
}

#[tokio::test]
async fn test_websocket_lag_and_disconnect_handling() {
    let (_dir, db_path) = setup_temp_db();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let cfg = ApiConfig {
        bind_addr: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        db_path,
        broadcast_capacity: 2, // Tiny bounded channel to exercise lag cleanly
        ..ApiConfig::default()
    };
    let state = AppState::new(cfg.clone(), shutdown_rx.clone());
    let listener = bind_listener(cfg.socket_addr()).await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server_handle = tokio::spawn(serve_with_listener(listener, state.clone(), shutdown_rx));

    let ws_url = format!("ws://{addr}/api/v1/ws/events");
    let (mut ws_stream, _) = connect_async(&ws_url).await.unwrap();

    // Send 5 events immediately so a slow reader lags behind capacity=2
    for i in 0..5 {
        let _ = state.event_tx.send(MonitoringEvent::new(
            format!("mac:00:00:00:00:00:{i:02}"),
            MonitoringEventType::DeviceFirstObserved,
            1_700_000_000_000 + i,
            serde_json::json!({ "seq": i }),
        ));
    }

    // First frame received should be stream_lagged, followed by the remaining buffered events
    let first = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let first_json: Value = serde_json::from_str(first.to_text().unwrap()).unwrap();
    assert_eq!(first_json["event_type"], "stream_lagged");
    assert!(first_json["metadata"]["skipped_events"].as_u64().unwrap() >= 1);

    let second = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let second_json: Value = serde_json::from_str(second.to_text().unwrap()).unwrap();
    assert_eq!(second_json["event_type"], "device_first_observed");

    // Disconnect client abruptly and verify server stays healthy
    drop(ws_stream);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let _ = state.event_tx.send(MonitoringEvent::new(
        "mac:00:00:00:00:00:ff",
        MonitoringEventType::DeviceOffline,
        1_700_000_001_000,
        serde_json::json!({}),
    ));

    shutdown_tx.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(2), server_handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn test_bind_port_conflict_error() {
    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let first = bind_listener(addr).await.unwrap();
    let bound_addr = first.local_addr().unwrap();

    let err = bind_listener(bound_addr).await.unwrap_err();
    match err {
        ApiServerError::Bind { reason, .. } => {
            assert!(reason.contains("already in use"));
        }
        other => panic!("Unexpected error variant: {other:?}"),
    }
}

struct DynamicNetworkProvider {
    current: Mutex<Option<NetworkContext>>,
}

impl NetworkContextProvider for DynamicNetworkProvider {
    fn current_context(&self) -> Result<NetworkContext, ScannerError> {
        self.current
            .lock()
            .unwrap()
            .clone()
            .ok_or(ScannerError::NoActiveInterface)
    }
}

struct ContextAwareMockScanner {
    interfaces_seen: Mutex<Vec<String>>,
    active_scans: AtomicUsize,
    max_concurrent_scans: AtomicUsize,
}

#[async_trait]
impl ScanRunner for ContextAwareMockScanner {
    async fn run_scan(
        &self,
        ctx: &NetworkContext,
    ) -> Result<(Vec<Device>, ScanDiagnostics), String> {
        let concurrent = self.active_scans.fetch_add(1, Ordering::SeqCst) + 1;
        let mut prev_max = self.max_concurrent_scans.load(Ordering::SeqCst);
        while concurrent > prev_max {
            let _ = self.max_concurrent_scans.compare_exchange(
                prev_max,
                concurrent,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
            prev_max = self.max_concurrent_scans.load(Ordering::SeqCst);
        }

        self.interfaces_seen
            .lock()
            .unwrap()
            .push(ctx.interface.name.clone());

        let dev = if ctx.interface.name == "wlan0" {
            make_device(
                "mac:00:11:22:33:44:aa",
                Ipv4Addr::new(10, 0, 0, 44),
                Some("00:11:22:33:44:aa"),
                1_700_000_000,
            )
        } else {
            make_device(
                "mac:00:11:22:33:44:bb",
                Ipv4Addr::new(192, 168, 50, 44),
                Some("00:11:22:33:44:bb"),
                1_700_000_010,
            )
        };

        tokio::time::sleep(Duration::from_millis(10)).await;
        self.active_scans.fetch_sub(1, Ordering::SeqCst);
        Ok((vec![dev], ScanDiagnostics::default()))
    }
}

fn mock_eth_context() -> NetworkContext {
    let address = IpNet::new(IpAddr::V4(Ipv4Addr::new(192, 168, 50, 10)), 24).unwrap();
    let network = address.trunc();
    NetworkContext {
        interface: NetworkInterface {
            name: "eth0".to_string(),
            index: Some(3),
            mac: Some("AA:BB:CC:DD:EE:01".to_string()),
            ipv4: vec![address],
            ipv6: Vec::new(),
            state: InterfaceState::Up,
        },
        address,
        gateway: IpAddr::V4(Ipv4Addr::new(192, 168, 50, 1)),
        network,
    }
}

#[tokio::test]
async fn test_supervisor_starts_on_network_recovery_switches_interfaces_and_avoids_duplicates() {
    let (_dir, db_path) = setup_temp_db();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let provider = Arc::new(DynamicNetworkProvider {
        current: Mutex::new(None),
    });
    let scanner = Arc::new(ContextAwareMockScanner {
        interfaces_seen: Mutex::new(Vec::new()),
        active_scans: AtomicUsize::new(0),
        max_concurrent_scans: AtomicUsize::new(0),
    });

    let cfg = ApiConfig {
        db_path,
        ..ApiConfig::default()
    };
    let state = AppState::new(cfg, shutdown_rx)
        .with_network_provider(provider.clone())
        .with_scan_runner(scanner.clone());

    let mut ws_rx = state.event_tx.subscribe();

    let supervisor_cfg = MonitorSupervisorConfig {
        monitor_config: MonitorConfig::new(Duration::from_millis(40), 2),
        context_poll_interval: Duration::from_millis(15),
        scan_timeout: Duration::from_secs(2),
        event_channel_capacity: 32,
        ..MonitorSupervisorConfig::default()
    };
    let sup_handle = spawn_monitor_supervisor(state, supervisor_cfg);

    // 1. Initially unavailable: no scans run
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(scanner.interfaces_seen.lock().unwrap().is_empty());

    // 2. Network becomes available (wlan0): monitor spawns and emits event
    *provider.current.lock().unwrap() = Some(mock_context());
    let ev1 = tokio::time::timeout(Duration::from_secs(2), ws_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ev1.event_type, MonitoringEventType::DeviceFirstObserved);
    assert_eq!(ev1.device_id, "mac:00:11:22:33:44:aa");

    // Wait across multiple poll cycles to verify no duplicate monitor tasks run concurrently
    tokio::time::sleep(Duration::from_millis(90)).await;
    assert_eq!(scanner.max_concurrent_scans.load(Ordering::SeqCst), 1);

    // 3. Switch interface / default route to eth0: monitor restarts on eth0
    *provider.current.lock().unwrap() = Some(mock_eth_context());
    let ev2 = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let ev = ws_rx.recv().await.unwrap();
            if ev.device_id == "mac:00:11:22:33:44:bb" {
                return ev;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(ev2.event_type, MonitoringEventType::DeviceFirstObserved);
    assert!(
        scanner
            .interfaces_seen
            .lock()
            .unwrap()
            .iter()
            .any(|i| i == "eth0")
    );
    assert_eq!(scanner.max_concurrent_scans.load(Ordering::SeqCst), 1);

    // 4. Network drops: monitor stops cleanly and stops scanning
    *provider.current.lock().unwrap() = None;
    tokio::time::sleep(Duration::from_millis(60)).await;
    let count_after_drop = scanner.interfaces_seen.lock().unwrap().len();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(
        scanner.interfaces_seen.lock().unwrap().len(),
        count_after_drop
    );

    // 5. Clean shutdown
    shutdown_tx.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(2), sup_handle)
        .await
        .unwrap()
        .unwrap();
}

struct DegradedScanRunner;

#[async_trait]
impl ScanRunner for DegradedScanRunner {
    async fn run_scan(
        &self,
        _ctx: &NetworkContext,
    ) -> Result<(Vec<Device>, ScanDiagnostics), String> {
        Ok((
            Vec::new(),
            ScanDiagnostics {
                failed_methods: vec![
                    "Permission denied (are you root?)".to_string(),
                    "Socket error: /var/run/netns/secret errno 13".to_string(),
                    "Timeout occurred".to_string(),
                ],
            },
        ))
    }
}

#[tokio::test]
async fn test_post_scan_sanitizes_failed_methods() {
    let (_dir, db_path) = setup_temp_db();
    let (_shutdown_tx, shutdown_rx) = watch::channel(false);
    let state = AppState::new(
        ApiConfig {
            db_path,
            ..ApiConfig::default()
        },
        shutdown_rx,
    )
    .with_network_provider(Arc::new(MockNetworkProvider::available(mock_context())))
    .with_scan_runner(Arc::new(DegradedScanRunner));

    let resp = build_router(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/scan")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_body(resp).await;
    let raw_text = serde_json::to_string(&body).unwrap();

    assert_eq!(body["degraded"], true);
    assert_eq!(body["failed_methods"][0]["code"], "permission_denied");
    assert_eq!(body["failed_methods"][1]["code"], "socket_error");
    assert_eq!(body["failed_methods"][2]["code"], "timeout");
    assert!(!raw_text.contains("are you root"));
    assert!(!raw_text.contains("/var/run/netns/secret"));
    assert!(!raw_text.contains("errno 13"));
}

#[tokio::test]
async fn test_devices_status_search_filtering_and_loopback_cors() {
    let (_dir, db_path) = setup_temp_db();
    {
        let mut store = DeviceStore::open(&db_path).unwrap();
        let mut online_dev = make_device(
            "mac:00:11:22:33:44:01",
            Ipv4Addr::new(10, 0, 0, 11),
            Some("00:11:22:33:44:01"),
            1_700_000_001,
        );
        online_dev.vendor = Some("Synology".to_string());

        let mut online_dev_2 = make_device(
            "mac:00:11:22:33:44:03",
            Ipv4Addr::new(10, 0, 0, 13),
            Some("00:11:22:33:44:03"),
            1_700_000_003,
        );
        online_dev_2.vendor = Some("Ubiquiti".to_string());

        let mut offline_dev = make_device(
            "mac:00:11:22:33:44:02",
            Ipv4Addr::new(10, 0, 0, 12),
            Some("00:11:22:33:44:02"),
            1_700_000_002,
        );
        offline_dev.status = scanner::device::DeviceStatus::Offline;
        offline_dev.vendor = Some("Raspberry Pi".to_string());

        let mut unknown_dev = make_device(
            "ip:10.0.0.44",
            Ipv4Addr::new(10, 0, 0, 44),
            None,
            1_700_000_004,
        );
        unknown_dev.status = scanner::device::DeviceStatus::Unknown;

        store.upsert_device_record(&online_dev).unwrap();
        store.upsert_device_record(&online_dev_2).unwrap();
        store.upsert_device_record(&offline_dev).unwrap();
        store.upsert_device_record(&unknown_dev).unwrap();
    }

    let (_shutdown_tx, shutdown_rx) = watch::channel(false);
    let app = build_router(AppState::new(
        ApiConfig {
            db_path,
            ..ApiConfig::default()
        },
        shutdown_rx,
    ));

    // Mixed device statuses + limit=1 pagination returns accurate totals across all pages
    for (query, expected_total) in [
        ("/api/devices?limit=1&offset=0", 4),
        ("/api/devices?limit=1&offset=0&status=online", 2),
        ("/api/devices?limit=1&offset=0&status=offline", 1),
        ("/api/devices?limit=1&offset=0&status=unknown", 1),
    ] {
        let r = app
            .clone()
            .oneshot(Request::builder().uri(query).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let b = json_body(r).await;
        assert_eq!(b["devices"].as_array().unwrap().len(), 1);
        assert_eq!(b["pagination"]["total"], expected_total);
    }

    // Status filter + search + allowed Vite loopback origin
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/devices?status=offline&search=raspberry")
                .header("Origin", "http://localhost:5173")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("http://localhost:5173")
    );
    let body = json_body(resp).await;
    assert_eq!(body["pagination"]["total"], 1);
    assert_eq!(body["devices"][0]["id"], "mac:00:11:22:33:44:02");
    assert_eq!(body["devices"][0]["status"], "offline");

    // OPTIONS preflight for allowed Vite dev/preview origins
    for allowed_origin in ["http://127.0.0.1:5173", "http://127.0.0.1:4173"] {
        let preflight = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/api/scan")
                    .header("Origin", allowed_origin)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(preflight.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            preflight
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some(allowed_origin)
        );
        assert_eq!(
            preflight
                .headers()
                .get("access-control-allow-methods")
                .and_then(|v| v.to_str().ok()),
            Some("GET, POST, OPTIONS")
        );
    }

    // Invalid status filter -> 400
    let bad = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/devices?status=bogus")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    // Arbitrary loopback ports and untrusted origins receive no CORS headers
    for rejected_origin in [
        "http://127.0.0.1:9999",
        "http://localhost:3000",
        "http://localhost.evil.com:5173",
        "https://evil.example",
    ] {
        let ext = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .header("Origin", rejected_origin)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ext.status(), StatusCode::OK);
        assert!(
            ext.headers().get("access-control-allow-origin").is_none(),
            "Expected no CORS header for origin {rejected_origin}"
        );
    }
}

#[tokio::test]
async fn test_manual_scan_emits_ws_events_persists_services_and_serves_spa() {
    let (_dir, db_path) = setup_temp_db();
    let web_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(web_dir.path().join("assets")).unwrap();
    std::fs::write(
        web_dir.path().join("index.html"),
        "<!doctype html><div id=\"root\"></div>",
    )
    .unwrap();
    std::fs::write(
        web_dir.path().join("assets/app.js"),
        "console.log('netmapper');",
    )
    .unwrap();

    let (_shutdown_tx, shutdown_rx) = watch::channel(false);

    let mut discovered = make_device(
        "mac:00:11:22:33:44:55",
        Ipv4Addr::new(10, 0, 0, 50),
        Some("00:11:22:33:44:55"),
        1_700_000_000,
    );
    discovered.vendor = Some("Synology".to_string());
    discovered.add_service("tcp", 443, Some("https".to_string()));
    discovered.add_service("tcp", 22, Some("ssh".to_string()));

    let state = AppState::new(
        ApiConfig {
            db_path: db_path.clone(),
            web_dir: Some(web_dir.path().to_path_buf()),
            ..ApiConfig::default()
        },
        shutdown_rx,
    )
    .with_network_provider(Arc::new(MockNetworkProvider::available(mock_context())))
    .with_scan_runner(Arc::new(MockScanRunner {
        devices: vec![discovered],
        delay: Duration::ZERO,
        started_notify: None,
        release_notify: None,
    }));

    let mut ws_rx = state.event_tx.subscribe();
    let app = build_router(state);

    let scan_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/scan")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(scan_resp.status(), StatusCode::OK);

    // Manual scan emits device_first_observed onto WebSocket broadcast channel & persists services
    let ev = ws_rx.try_recv().unwrap();
    assert_eq!(ev.device_id, "mac:00:11:22:33:44:55");
    assert_eq!(
        ev.event_type,
        monitor::MonitoringEventType::DeviceFirstObserved
    );

    let dev_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/devices/mac:00:11:22:33:44:55")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dev_resp.status(), StatusCode::OK);
    let dev_json = json_body(dev_resp).await;
    let services = dev_json["services"].as_array().unwrap();
    assert_eq!(services.len(), 2);
    assert_eq!(services[0]["port"], 22);
    assert_eq!(services[0]["name"], "ssh");
    assert_eq!(services[1]["port"], 443);

    // SPA static serving & client-side route fallback + path confinement
    let root_resp = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(root_resp.status(), StatusCode::OK);
    let root_bytes = axum::body::to_bytes(root_resp.into_body(), usize::MAX)
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&root_bytes).contains("id=\"root\""));

    let route_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/topology")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(route_resp.status(), StatusCode::OK);

    let js_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/assets/app.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(js_resp.status(), StatusCode::OK);
    assert!(
        js_resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .contains("javascript")
    );

    let missing_api = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/does-not-exist")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_api.status(), StatusCode::NOT_FOUND);

    let traversal = app
        .oneshot(
            Request::builder()
                .uri("/../../etc/passwd")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(traversal.status(), StatusCode::BAD_REQUEST);
}
