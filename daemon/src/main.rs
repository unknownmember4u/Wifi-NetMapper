mod cli;
mod present;

use api::{
    ApiConfig, AppState, DeviceResponse, DevicesListResponse, EventResponse, EventsListResponse,
    MonitorSupervisorConfig, NetworkContextProvider, NetworkResponse, PaginationMeta,
    SupervisorEvent, SystemNetworkContextProvider, TopologyResponse, bind_listener,
    sanitize_scan_failure, serve_with_listener, spawn_monitor_supervisor,
};
use clap::Parser;
use cli::{
    Cli, CliError, Commands, ExportFormat, OutputFormat, validate_device_id, validate_search_query,
};
use database::{DbError, DeviceStore, default_db_path};
use monitor::{MonitorConfig, NetworkScanSource, ScanSource};
use present::{
    ExportSummaryOutput, ScanDeviceSummary, ScanOutput, render_devices, render_events,
    render_interfaces, render_monitor_event, render_network, render_scan_text,
    render_topology_summary, write_json,
};
use scanner::discovery::DiscoveryConfig;
use scanner::interface::{
    NetworkContext, get_active_network_context, get_default_gateway, get_interfaces,
};
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};
use topology::TopologyEngine;
use tracing::{Level, info, warn};
use tracing_subscriber::FmtSubscriber;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();

    let log_level = if cli.quiet {
        Level::ERROR
    } else if cli.verbose {
        Level::DEBUG
    } else if matches!(cli.command, Commands::Serve { .. }) {
        Level::INFO
    } else {
        Level::ERROR
    };

    let subscriber = FmtSubscriber::builder()
        .with_max_level(log_level)
        .with_writer(io::stderr)
        .finish();
    let _ = tracing::subscriber::set_global_default(subscriber);

    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ERROR: {err}");
            ExitCode::from(err.exit_code())
        }
    }
}

async fn run(cli: Cli) -> Result<(), CliError> {
    let db_path = cli.db.clone().unwrap_or_else(default_db_path);
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();

    match &cli.command {
        Commands::Interfaces => {
            info!("Enumerating Linux network interfaces...");
            let interfaces = get_interfaces()
                .map_err(|e| CliError::Runtime(format!("Failed to enumerate interfaces: {e}")))?;
            let active_route = get_default_gateway().ok();
            render_interfaces(
                &mut stdout,
                cli.output,
                cli.quiet,
                &interfaces,
                active_route.as_ref(),
            )
            .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
        }

        Commands::Network => {
            info!("Detecting active network context...");
            let ctx = get_active_network_context().map_err(|_| {
                CliError::NetworkUnavailable(
                    "No active network interface or default gateway found.".to_string(),
                )
            })?;
            render_network(&mut stdout, cli.output, cli.quiet, &ctx)
                .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
        }

        Commands::Scan => {
            info!("Detecting active network context...");
            let ctx = get_active_network_context().map_err(|_| {
                CliError::NetworkUnavailable(
                    "No active network interface or default gateway found.".to_string(),
                )
            })?;
            let scan_source = NetworkScanSource::new(ctx.clone(), DiscoveryConfig::default());
            let scan_output = execute_scan(&ctx, &scan_source, &db_path).await?;

            if cli.output == OutputFormat::Json {
                if scan_output.degraded && !cli.quiet {
                    present::emit_scan_degraded_diagnostics(
                        &mut stderr,
                        &scan_output.failed_methods,
                    )
                    .map_err(|e| CliError::Runtime(format!("Failed to write stderr: {e}")))?;
                }
                write_json(&scan_output, &mut stdout)
                    .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
            } else {
                render_scan_text(&mut stdout, &mut stderr, cli.quiet, &scan_output, &db_path)
                    .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
            }
        }

        Commands::Topology => {
            info!("Detecting active network context...");
            let ctx = get_active_network_context().map_err(|_| {
                CliError::NetworkUnavailable(
                    "No active network interface or default gateway found.".to_string(),
                )
            })?;

            let scan_source = NetworkScanSource::new(ctx.clone(), DiscoveryConfig::default());
            let (final_devices, diagnostics) = scan_source
                .scan()
                .await
                .map_err(|e| CliError::Runtime(format!("Discovery scan failed: {e}")))?;

            if diagnostics.is_degraded() && !cli.quiet {
                let failures: Vec<_> = diagnostics
                    .failed_methods
                    .iter()
                    .map(|raw| sanitize_scan_failure(raw))
                    .collect();
                present::emit_scan_degraded_diagnostics(&mut stderr, &failures)
                    .map_err(|e| CliError::Runtime(format!("Failed to write stderr: {e}")))?;
            }

            let topo_graph = TopologyEngine::new()
                .build(Some(&ctx), &final_devices)
                .map_err(|e| CliError::Runtime(format!("Topology generation failed: {e}")))?;

            if cli.output == OutputFormat::Json {
                let resp = TopologyResponse::from_graph(topo_graph, true);
                write_json(&resp, &mut stdout)
                    .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
            } else {
                if !cli.quiet {
                    render_network(&mut stdout, OutputFormat::Text, false, &ctx)
                        .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
                    writeln!(stdout)
                        .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
                }
                render_topology_summary(&mut stdout, &topo_graph, cli.quiet)
                    .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
            }
        }

        Commands::Devices {
            limit,
            offset,
            status,
            search,
        } => {
            let search_trimmed = match search {
                Some(q) => Some(validate_search_query(q)?),
                None => None,
            };
            let resp = query_persisted_devices(
                &db_path,
                status.map(|s| s.as_str()),
                search_trimmed.as_deref(),
                *limit as usize,
                *offset as usize,
            )?;
            render_devices(&mut stdout, cli.output, cli.quiet, &resp)
                .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
        }

        Commands::Events {
            device,
            limit,
            offset,
            changes_only,
        } => {
            if let Some(id) = device {
                validate_device_id(id)?;
            }
            let resp = query_persisted_events(
                &db_path,
                device.as_deref(),
                *limit as usize,
                *offset as usize,
                *changes_only,
            )?;
            render_events(&mut stdout, cli.output, cli.quiet, &resp)
                .map_err(|e| CliError::Runtime(format!("Failed to write output: {e}")))?;
        }

        Commands::Monitor { monitor, max_scans } => {
            drop(stdout);
            drop(stderr);
            run_cli_monitor(
                &db_path,
                cli.output,
                cli.quiet,
                monitor.interval_secs,
                monitor.missed_threshold,
                max_scans.map(|m| m as usize),
            )
            .await?;
        }

        Commands::Export {
            format,
            file,
            force,
        } => {
            let provider = SystemNetworkContextProvider;
            let topo_resp = build_persisted_topology(&db_path, &provider)?;
            match format {
                ExportFormat::Json => {
                    if let Some(target_path) = file {
                        write_topology_export_file(&topo_resp, target_path, *force)?;
                        if cli.output == OutputFormat::Json {
                            let summary = ExportSummaryOutput {
                                status: "exported".to_string(),
                                format: "json".to_string(),
                                file: target_path.display().to_string(),
                                node_count: topo_resp.node_count,
                                edge_count: topo_resp.edge_count,
                            };
                            write_json(&summary, &mut stdout).map_err(|e| {
                                CliError::Runtime(format!("Failed to write output: {e}"))
                            })?;
                        } else if !cli.quiet {
                            writeln!(
                                stdout,
                                "Exported topology ({} node(s), {} edge(s)) to {}",
                                topo_resp.node_count,
                                topo_resp.edge_count,
                                target_path.display()
                            )
                            .map_err(|e| {
                                CliError::Runtime(format!("Failed to write output: {e}"))
                            })?;
                        }
                    } else {
                        write_json(&topo_resp, &mut stdout).map_err(|e| {
                            CliError::Runtime(format!("Failed to write output: {e}"))
                        })?;
                    }
                }
            }
        }

        Commands::Serve {
            bind,
            port,
            monitor,
        } => {
            drop(stdout);
            drop(stderr);

            // Initialize schema eagerly so health/read endpoints succeed immediately.
            DeviceStore::open(&db_path).map_err(|e| map_db_error("open database", e))?;

            let config = ApiConfig {
                bind_addr: *bind,
                port: *port,
                db_path: db_path.clone(),
                ..ApiConfig::default()
            };

            let listener = bind_listener(config.socket_addr())
                .await
                .map_err(|e| CliError::Runtime(e.to_string()))?;
            let bound_addr = listener
                .local_addr()
                .map_err(|e| CliError::Runtime(format!("Failed to inspect bound address: {e}")))?;

            if !config.is_loopback() {
                warn!(
                    "Binding API server to non-loopback address {}. Endpoints are unauthenticated and accessible beyond localhost.",
                    bound_addr
                );
            }

            let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
            let state = AppState::new(config.clone(), shutdown_rx.clone());

            let supervisor_config = MonitorSupervisorConfig {
                monitor_config: MonitorConfig::new(
                    Duration::from_secs(monitor.interval_secs),
                    monitor.missed_threshold,
                ),
                scan_timeout: config.scan_timeout,
                ..MonitorSupervisorConfig::default()
            };
            let supervisor_handle = spawn_monitor_supervisor(state.clone(), supervisor_config);

            if !cli.quiet {
                println!("WIFI-NETMAPPER API SERVER");
                println!(
                    "──────────────────────────────────────────────────────────────────────────"
                );
                println!("Listen    : http://{}", bound_addr);
                println!("WebSocket : ws://{}/ws (and /api/v1/ws/events)", bound_addr);
                println!("Database  : {}", db_path.display());
                println!(
                    "Security  : {}",
                    if config.is_loopback() {
                        "loopback-only (local trust boundary)"
                    } else {
                        "NON-LOOPBACK (exposed beyond localhost)"
                    }
                );
                println!(
                    "Monitor   : supervised (auto-starts/restarts with active network context)"
                );
                println!("Press Ctrl+C to shut down cleanly.\n");
            }

            let s_tx = shutdown_tx.clone();
            tokio::spawn(async move {
                if let Ok(()) = tokio::signal::ctrl_c().await {
                    info!("Shutdown requested (Ctrl+C). Stopping API server and monitor...");
                    let _ = s_tx.send(true);
                }
            });

            serve_with_listener(listener, state, shutdown_rx)
                .await
                .map_err(|e| CliError::Runtime(e.to_string()))?;
            let _ = shutdown_tx.send(true);
            let _ = supervisor_handle.await;
            info!("API server terminated cleanly.");
        }
    }

    Ok(())
}

fn map_db_error(action: &str, err: DbError) -> CliError {
    match err {
        DbError::NotFound(id) => CliError::Database(format!("Device not found: {id}")),
        DbError::Path(_) => CliError::Database(format!("Cannot {action}: invalid database path")),
        other => {
            tracing::error!("Database error during {action}: {}", other);
            CliError::Database(format!("Database failure while trying to {action}"))
        }
    }
}

async fn execute_scan(
    ctx: &NetworkContext,
    scan_source: &dyn ScanSource,
    db_path: &Path,
) -> Result<ScanOutput, CliError> {
    let started = Instant::now();
    let (final_devices, diagnostics) = scan_source
        .scan()
        .await
        .map_err(|e| CliError::Runtime(format!("Discovery scan failed: {e}")))?;
    let duration_ms = started.elapsed().as_millis() as u64;

    let (persisted, failed_persists) = persist_scan_devices(&final_devices, db_path)
        .map_err(|e| map_db_error("persist scan results", e))?;

    let topo_graph = TopologyEngine::new()
        .build(Some(ctx), &final_devices)
        .map_err(|e| CliError::Runtime(format!("Topology generation failed: {e}")))?;

    let degraded = diagnostics.is_degraded();
    let failed_methods = diagnostics
        .failed_methods
        .iter()
        .map(|raw| sanitize_scan_failure(raw))
        .collect();

    Ok(ScanOutput {
        network: NetworkResponse::from(ctx),
        devices_discovered: final_devices.len(),
        persisted,
        failed_persists,
        degraded,
        failed_methods,
        duration_ms,
        devices: final_devices.iter().map(ScanDeviceSummary::from).collect(),
        topology: TopologyResponse::from_graph(topo_graph, true),
    })
}

fn persist_scan_devices(
    devices: &[scanner::device::Device],
    db_path: &Path,
) -> Result<(usize, usize), DbError> {
    let mut store = DeviceStore::open(db_path)?;
    let results = store.upsert_devices(devices);
    let mut ok_count = 0usize;
    let mut err_count = 0usize;
    for (dev, result) in devices.iter().zip(results.iter()) {
        match result {
            Ok(()) => ok_count += 1,
            Err(e) => {
                err_count += 1;
                warn!("Failed to persist device {}: {}", dev.id, e);
            }
        }
    }
    Ok((ok_count, err_count))
}

fn query_persisted_devices(
    db_path: &Path,
    status: Option<&str>,
    search: Option<&str>,
    limit: usize,
    offset: usize,
) -> Result<DevicesListResponse, CliError> {
    let store = DeviceStore::open(db_path).map_err(|e| map_db_error("open database", e))?;
    let (rows, total) = store
        .query_devices(status, search, limit, offset)
        .map_err(|e| map_db_error("query devices", e))?;

    let mut devices = Vec::with_capacity(rows.len());
    for row in rows {
        let addrs = store
            .list_addresses(&row.id)
            .map_err(|e| map_db_error("read device addresses", e))?;
        let svcs = store.list_services(&row.id).unwrap_or_default();
        devices.push(DeviceResponse::from_rows_with_services(row, addrs, svcs));
    }

    Ok(DevicesListResponse {
        devices,
        pagination: PaginationMeta {
            limit,
            offset,
            total,
        },
    })
}

fn query_persisted_events(
    db_path: &Path,
    device: Option<&str>,
    limit: usize,
    offset: usize,
    changes_only: bool,
) -> Result<EventsListResponse, CliError> {
    let store = DeviceStore::open(db_path).map_err(|e| map_db_error("open database", e))?;
    let rows = if let Some(dev_id) = device {
        store
            .list_events_paginated(dev_id, limit, offset, changes_only)
            .map_err(|e| map_db_error("query device events", e))?
    } else {
        store
            .list_all_events_paginated(limit, offset, changes_only)
            .map_err(|e| map_db_error("query events", e))?
    };

    let events: Vec<EventResponse> = rows.into_iter().map(EventResponse::from).collect();
    let returned = events.len();
    Ok(EventsListResponse {
        events,
        limit,
        offset,
        returned,
    })
}

fn build_persisted_topology(
    db_path: &Path,
    network_provider: &dyn NetworkContextProvider,
) -> Result<TopologyResponse, CliError> {
    if !db_path.exists() {
        return Err(CliError::Database(
            "Database file does not exist; run `scan` first or pass an existing --db path"
                .to_string(),
        ));
    }
    let store = DeviceStore::open(db_path).map_err(|e| map_db_error("open database", e))?;
    let devices = store
        .load_all_devices()
        .map_err(|e| map_db_error("load persisted devices", e))?;
    let ctx = network_provider.current_context().ok();
    let graph = TopologyEngine::new()
        .build(ctx.as_ref(), &devices)
        .map_err(|e| CliError::Runtime(format!("Topology generation failed: {e}")))?;

    Ok(TopologyResponse::from_graph(graph, ctx.is_some()))
}

fn write_topology_export_file(
    topo: &TopologyResponse,
    target_path: &Path,
    force: bool,
) -> Result<(), CliError> {
    let payload = serde_json::to_string_pretty(topo)
        .map_err(|e| CliError::Export(format!("Failed to serialize topology JSON: {e}")))?;

    let mut opts = OpenOptions::new();
    opts.write(true);
    if force {
        opts.create(true).truncate(true);
    } else {
        opts.create_new(true);
    }

    let mut file = opts.open(target_path).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => CliError::Export(format!(
            "Output file '{}' already exists; pass --force to overwrite",
            target_path.display()
        )),
        ErrorKind::NotFound => CliError::Export(format!(
            "Output directory for '{}' does not exist",
            target_path.display()
        )),
        ErrorKind::PermissionDenied => CliError::Export(format!(
            "Permission denied writing to '{}'",
            target_path.display()
        )),
        _ => CliError::Export(format!(
            "Cannot write export file '{}': {e}",
            target_path.display()
        )),
    })?;

    writeln!(file, "{payload}")
        .and_then(|()| file.flush())
        .map_err(|e| CliError::Export(format!("Failed writing export file: {e}")))
}

async fn run_cli_monitor(
    db_path: &Path,
    output: OutputFormat,
    quiet: bool,
    interval_secs: u64,
    missed_threshold: u32,
    max_scans: Option<usize>,
) -> Result<(), CliError> {
    // Validate/initialize database upfront so invalid --db paths fail loudly.
    DeviceStore::open(db_path).map_err(|e| map_db_error("open database", e))?;

    if output == OutputFormat::Text && !quiet {
        println!("LIVE NETWORK MONITOR");
        println!("──────────────────────────────────────────────────────────────────────────");
        println!("Database        : {}", db_path.display());
        println!("Scan Interval   : {}s", interval_secs);
        println!("Missed Threshold: {} scans", missed_threshold);
        if let Some(m) = max_scans {
            println!("Max Scans       : {}", m);
        }
        println!("Press Ctrl+C to stop monitoring cleanly.\n");
        println!(
            "{:<23} {:<22} {:<24} DETAILS",
            "TIMESTAMP", "EVENT TYPE", "DEVICE ID"
        );
        println!("{}", "─".repeat(95));
    }

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let config = ApiConfig {
        db_path: db_path.to_path_buf(),
        ..ApiConfig::default()
    };
    let state = AppState::new(config, shutdown_rx.clone());
    let mut event_rx = state.event_tx.subscribe();
    let (status_tx, mut status_rx) = tokio::sync::mpsc::channel::<SupervisorEvent>(32);

    let supervisor_config = MonitorSupervisorConfig {
        monitor_config: MonitorConfig::new(Duration::from_secs(interval_secs), missed_threshold),
        max_scans,
        status_tx: Some(status_tx),
        ..MonitorSupervisorConfig::default()
    };
    let supervisor_handle = spawn_monitor_supervisor(state, supervisor_config);

    let s_tx = shutdown_tx.clone();
    tokio::spawn(async move {
        if let Ok(()) = tokio::signal::ctrl_c().await {
            if !quiet {
                eprintln!("\nShutdown requested (Ctrl+C). Stopping monitor...");
            }
            let _ = s_tx.send(true);
        }
    });

    let mut mon_shutdown = shutdown_rx;
    loop {
        tokio::select! {
            biased;
            changed = mon_shutdown.changed() => {
                if changed.is_err() || *mon_shutdown.borrow() {
                    break;
                }
            }
            status_opt = status_rx.recv() => {
                match status_opt {
                    Some(SupervisorEvent::WaitingForNetwork) => {
                        if !quiet {
                            eprintln!("Status: Network unavailable; waiting for active interface/default route...");
                        }
                    }
                    Some(SupervisorEvent::MonitorStarted { interface, address, gateway, subnet }) => {
                        if !quiet {
                            eprintln!("Status: Monitoring active on {interface} ({address}, subnet {subnet}, gateway {gateway})");
                        }
                    }
                    Some(SupervisorEvent::NetworkChanged { old_interface, new_interface, gateway }) => {
                        if !quiet {
                            eprintln!("Status: Network changed ({old_interface} -> {new_interface}, gateway {gateway}); restarted monitor");
                        }
                    }
                    Some(SupervisorEvent::NetworkDisconnected) => {
                        if !quiet {
                            eprintln!("Status: Network disconnected; pausing monitor until connection recovers");
                        }
                    }
                    Some(SupervisorEvent::MonitorCompleted) => {
                        let _ = shutdown_tx.send(true);
                        break;
                    }
                    None => break,
                }
            }
            ev_res = event_rx.recv() => {
                match ev_res {
                    Ok(ev) => {
                        let mut out = io::stdout().lock();
                        if let Err(e) = render_monitor_event(&mut out, output, ev) {
                            return Err(CliError::Runtime(format!("Failed to write monitor event: {e}")));
                        }
                        let _ = out.flush();
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        eprintln!("WARN: Monitor display lagged; skipped {skipped} event(s)");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }

    // Drain any buffered events emitted right before completion/shutdown.
    while let Ok(ev) = event_rx.try_recv() {
        let mut out = io::stdout().lock();
        let _ = render_monitor_event(&mut out, output, ev);
    }

    let _ = supervisor_handle.await;
    if output == OutputFormat::Text && !quiet {
        println!("Monitor terminated.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use clap::CommandFactory;
    use ipnet::IpNet;
    use monitor::ScanDiagnostics;
    use scanner::correlation::CorrelationEngine;
    use scanner::device::{Device, DeviceStatus};
    use scanner::interface::{InterfaceState, NetworkContext, NetworkInterface, ScannerError};
    use scanner::observation::{DiscoverySource, Observation};
    use std::net::{IpAddr, Ipv4Addr};
    use std::path::PathBuf;
    use std::time::SystemTime;
    use tempfile::TempDir;

    struct MockNetProvider(Option<NetworkContext>);

    impl NetworkContextProvider for MockNetProvider {
        fn current_context(&self) -> Result<NetworkContext, ScannerError> {
            self.0.clone().ok_or(ScannerError::NoActiveInterface)
        }
    }

    struct MockScanSource {
        observations: Vec<Observation>,
        ctx: NetworkContext,
        failed_methods: Vec<String>,
    }

    #[async_trait]
    impl ScanSource for MockScanSource {
        async fn scan(&self) -> Result<(Vec<Device>, ScanDiagnostics), String> {
            let correlated = CorrelationEngine::correlate(
                self.observations.clone(),
                Some(self.ctx.interface.name.clone()),
            );
            let remote: Vec<Device> = correlated
                .into_iter()
                .filter(|d| !self.ctx.is_local_device(d))
                .collect();
            let fp = fingerprint::FingerprintEngine::new()
                .with_oui_db(Default::default())
                .with_resolver(|_| None);
            let enriched = fp.fingerprint_devices(remote).await;
            Ok((
                enriched,
                ScanDiagnostics {
                    failed_methods: self.failed_methods.clone(),
                },
            ))
        }
    }

    fn sample_context() -> NetworkContext {
        let address = IpNet::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 18)), 24).unwrap();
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
            network: address.trunc(),
        }
    }

    #[test]
    fn test_cli_help_and_required_subcommands() {
        let mut cmd = Cli::command();
        let help_text = cmd.render_help().to_string();
        for sub in [
            "interfaces",
            "network",
            "scan",
            "topology",
            "devices",
            "monitor",
            "events",
            "export",
            "serve",
        ] {
            assert!(
                help_text.contains(sub),
                "Expected subcommand '{sub}' in --help output"
            );
        }
    }

    #[test]
    fn test_cli_argument_validation() {
        // Invalid values rejected by Clap
        assert!(Cli::try_parse_from(["wifi-map", "devices", "--limit", "0"]).is_err());
        assert!(Cli::try_parse_from(["wifi-map", "devices", "--limit", "201"]).is_err());
        assert!(Cli::try_parse_from(["wifi-map", "devices", "--status", "bogus"]).is_err());
        assert!(Cli::try_parse_from(["wifi-map", "monitor", "--interval-secs", "0"]).is_err());
        assert!(Cli::try_parse_from(["wifi-map", "monitor", "--missed-threshold", "0"]).is_err());
        assert!(Cli::try_parse_from(["wifi-map", "monitor", "--max-scans", "0"]).is_err());
        assert!(Cli::try_parse_from(["wifi-map", "events", "--limit", "0"]).is_err());
        assert!(Cli::try_parse_from(["wifi-map", "export", "--format", "xml"]).is_err());
        assert!(Cli::try_parse_from(["wifi-map", "--quiet", "--verbose", "devices"]).is_err());

        // Custom validation helpers
        assert!(validate_device_id("").is_err());
        assert!(validate_device_id("bad$id").is_err());
        assert!(validate_device_id("mac:aa:bb:cc:dd:ee:ff").is_ok());
        assert!(validate_search_query("   ").is_err());
        assert_eq!(validate_search_query("  nas ").unwrap(), "nas");
    }

    #[test]
    fn test_serve_cli_defaults_to_loopback_8080() {
        let cli = Cli::try_parse_from(["wifi-map", "serve"]).unwrap();
        match cli.command {
            Commands::Serve {
                bind,
                port,
                monitor,
            } => {
                assert_eq!(bind, IpAddr::V4(Ipv4Addr::LOCALHOST));
                assert_eq!(port, 8080);
                assert_eq!(monitor.interval_secs, 5);
                assert_eq!(monitor.missed_threshold, 3);
            }
            _ => panic!("Expected Serve command"),
        }
    }

    #[test]
    fn test_serve_cli_custom_options() {
        let cli = Cli::try_parse_from([
            "wifi-map",
            "--db",
            "/tmp/custom.db",
            "serve",
            "--bind",
            "0.0.0.0",
            "--port",
            "9090",
            "--interval-secs",
            "10",
            "--missed-threshold",
            "4",
        ])
        .unwrap();

        assert_eq!(cli.db, Some(PathBuf::from("/tmp/custom.db")));
        match cli.command {
            Commands::Serve {
                bind,
                port,
                monitor,
            } => {
                assert_eq!(bind, IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)));
                assert_eq!(port, 9090);
                assert_eq!(monitor.interval_secs, 10);
                assert_eq!(monitor.missed_threshold, 4);
            }
            _ => panic!("Expected Serve command"),
        }
    }

    #[test]
    fn test_devices_empty_and_populated_with_filters_and_clean_json() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("devices.db");

        // Empty DB produces valid JSON with empty devices array and clean stdout
        let _ = DeviceStore::open(&db_path).unwrap();
        let empty_resp = query_persisted_devices(&db_path, None, None, 50, 0).unwrap();
        let mut buf = Vec::new();
        render_devices(&mut buf, OutputFormat::Json, false, &empty_resp).unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(parsed["devices"].as_array().unwrap().len(), 0);
        assert_eq!(parsed["pagination"]["total"], 0);

        // Seed online, offline, and unknown devices
        {
            let mut store = DeviceStore::open(&db_path).unwrap();
            let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
            let mut d1 = Device::new(
                "mac:aa:bb:cc:00:00:01".to_string(),
                Some("wlan0".into()),
                ts,
            );
            d1.add_ip(Ipv4Addr::new(10, 0, 0, 10));
            d1.add_mac("aa:bb:cc:00:00:01".to_string());
            d1.vendor = Some("Synology".to_string());
            d1.hostnames.insert("nas.local".to_string());
            d1.status = DeviceStatus::Online;

            let mut d2 = Device::new(
                "mac:aa:bb:cc:00:00:02".to_string(),
                Some("wlan0".into()),
                ts,
            );
            d2.add_ip(Ipv4Addr::new(10, 0, 0, 20));
            d2.add_mac("aa:bb:cc:00:00:02".to_string());
            d2.status = DeviceStatus::Unknown;

            let mut d3 = Device::new(
                "mac:aa:bb:cc:00:00:03".to_string(),
                Some("wlan0".into()),
                ts,
            );
            d3.add_ip(Ipv4Addr::new(10, 0, 0, 30));
            d3.add_mac("aa:bb:cc:00:00:03".to_string());
            d3.vendor = Some("Raspberry Pi".to_string());
            d3.status = DeviceStatus::Offline;

            store.upsert_device_record(&d1).unwrap();
            store.upsert_device_record(&d2).unwrap();
            store.upsert_device_record(&d3).unwrap();
        }

        // CLI parses --status offline, online, and unknown
        assert!(Cli::try_parse_from(["wifi-map", "devices", "--status", "offline"]).is_ok());
        assert!(Cli::try_parse_from(["wifi-map", "devices", "--status", "online"]).is_ok());
        assert!(Cli::try_parse_from(["wifi-map", "devices", "--status", "unknown"]).is_ok());

        let online = query_persisted_devices(&db_path, Some("online"), None, 50, 0).unwrap();
        assert_eq!(online.pagination.total, 1);
        assert_eq!(online.devices[0].id, "mac:aa:bb:cc:00:00:01");

        let offline = query_persisted_devices(&db_path, Some("offline"), None, 50, 0).unwrap();
        assert_eq!(offline.pagination.total, 1);
        assert_eq!(offline.devices[0].id, "mac:aa:bb:cc:00:00:03");
        assert_eq!(offline.devices[0].status, "offline");

        let unknown = query_persisted_devices(&db_path, Some("unknown"), None, 50, 0).unwrap();
        assert_eq!(unknown.pagination.total, 1);
        assert_eq!(unknown.devices[0].id, "mac:aa:bb:cc:00:00:02");

        let searched = query_persisted_devices(&db_path, None, Some("nas.local"), 50, 0).unwrap();
        assert_eq!(searched.pagination.total, 1);
        assert_eq!(searched.devices[0].vendor.as_deref(), Some("Synology"));

        let offline_searched =
            query_persisted_devices(&db_path, Some("offline"), Some("raspberry"), 10, 0).unwrap();
        assert_eq!(offline_searched.pagination.total, 1);
        assert_eq!(offline_searched.devices[0].id, "mac:aa:bb:cc:00:00:03");

        let mut json_buf = Vec::new();
        render_devices(&mut json_buf, OutputFormat::Json, false, &searched).unwrap();
        let json_val: serde_json::Value = serde_json::from_slice(&json_buf).unwrap();
        assert_eq!(json_val["devices"][0]["addresses"][0]["ip"], "10.0.0.10");
    }

    #[test]
    fn test_export_json_structure_overwrite_protection_and_error_exit_codes() {
        let dir = TempDir::new().unwrap();
        let missing_db = dir.path().join("does_not_exist.db");
        let ctx = sample_context();

        // Missing DB fails with Database exit code (3)
        let missing_err =
            build_persisted_topology(&missing_db, &MockNetProvider(Some(ctx.clone()))).unwrap_err();
        assert_eq!(missing_err.exit_code(), 3);

        // Seed real DB
        let db_path = dir.path().join("topo.db");
        {
            let mut store = DeviceStore::open(&db_path).unwrap();
            let ts = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
            let mut gw = Device::new(
                "mac:00:11:22:33:44:55".to_string(),
                Some("wlan0".into()),
                ts,
            );
            gw.add_ip(Ipv4Addr::new(10, 0, 0, 1));
            gw.add_mac("00:11:22:33:44:55".to_string());
            gw.status = DeviceStatus::Online;
            store.upsert_device_record(&gw).unwrap();
        }

        let topo = build_persisted_topology(&db_path, &MockNetProvider(Some(ctx))).unwrap();
        assert_eq!(topo.node_count, 2);
        assert_eq!(topo.edge_count, 2);

        // Export to new file succeeds and contains nodes, edges, confidence, evidence
        let export_path = dir.path().join("topology.json");
        write_topology_export_file(&topo, &export_path, false).unwrap();

        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&export_path).unwrap()).unwrap();
        assert!(written["nodes"]["interface:wlan0"].is_object());
        assert!(written["nodes"]["mac:00:11:22:33:44:55"].is_object());
        let edge = &written["edges"]["interface:wlan0->mac:00:11:22:33:44:55:defaultgateway"];
        assert_eq!(edge["confidence"]["value"], 1.0);
        assert!(edge["evidence"].as_array().unwrap().len() == 1);

        // Refuses overwrite when --force is false
        let overwrite_err = write_topology_export_file(&topo, &export_path, false).unwrap_err();
        assert_eq!(overwrite_err.exit_code(), 5);
        assert!(overwrite_err.to_string().contains("--force"));

        // Allows overwrite when --force is true
        write_topology_export_file(&topo, &export_path, true).unwrap();

        // Invalid parent directory fails cleanly with Export exit code (5)
        let bad_out = dir.path().join("nonexistent_dir/topology.json");
        let path_err = write_topology_export_file(&topo, &bad_out, false).unwrap_err();
        assert_eq!(path_err.exit_code(), 5);
    }

    #[tokio::test]
    async fn test_cli_scan_excludes_local_interface_emits_clean_json_and_handles_degraded_probes() {
        let ctx = sample_context();
        let observations = vec![
            Observation::new(
                DiscoverySource::Icmp,
                Ipv4Addr::new(10, 0, 0, 18),
                None,
                None,
            ),
            Observation::new(
                DiscoverySource::Arp,
                Ipv4Addr::new(10, 0, 0, 18),
                Some("90:0F:0C:1C:D0:7B".to_string()),
                None,
            ),
            Observation::new(
                DiscoverySource::Icmp,
                Ipv4Addr::new(10, 0, 0, 42),
                None,
                None,
            ),
            Observation::new(
                DiscoverySource::NeighborTable,
                Ipv4Addr::new(10, 0, 0, 1),
                Some("00:11:22:33:44:55".to_string()),
                Some("REACHABLE".to_string()),
            ),
        ];

        let mock_source = MockScanSource {
            observations,
            ctx: ctx.clone(),
            failed_methods: vec!["Permission denied (are you root?)".to_string()],
        };

        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("cli_scan.db");
        let output = execute_scan(&ctx, &mock_source, &db_path).await.unwrap();

        assert_eq!(output.devices_discovered, 2);
        assert_eq!(output.persisted, 2);
        assert!(output.degraded);
        assert_eq!(output.failed_methods[0].code, "permission_denied");

        // Verify JSON stdout is clean and valid
        let mut json_stdout = Vec::new();
        write_json(&output, &mut json_stdout).unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&json_stdout).unwrap();
        assert_eq!(parsed["devices_discovered"], 2);
        assert_eq!(parsed["failed_methods"][0]["code"], "permission_denied");

        // Verify degraded diagnostics on stderr explain missing capability without raw internal strings
        let mut diag_stderr = Vec::new();
        present::emit_scan_degraded_diagnostics(&mut diag_stderr, &output.failed_methods).unwrap();
        let diag_text = String::from_utf8(diag_stderr).unwrap();
        assert!(diag_text.contains("WARN [permission_denied]"));
        assert!(diag_text.contains("CAP_NET_RAW or CAP_NET_ADMIN"));
        assert!(!diag_text.contains("are you root"));

        // Verify SQLite excluded local interface while keeping remote IP-only and MAC identities
        let store = DeviceStore::open(&db_path).unwrap();
        assert_eq!(store.list_devices().unwrap().len(), 2);
        assert!(matches!(
            store.get_device("ip:10.0.0.18"),
            Err(DbError::NotFound(_))
        ));
        assert!(matches!(
            store.get_device("mac:90:0f:0c:1c:d0:7b"),
            Err(DbError::NotFound(_))
        ));
        assert!(store.get_device("ip:10.0.0.42").is_ok());
        assert!(store.get_device("mac:00:11:22:33:44:55").is_ok());
    }

    #[test]
    fn test_interfaces_and_events_json_output_validity() {
        let ifaces = vec![
            NetworkInterface {
                name: "lo".to_string(),
                index: Some(1),
                mac: None,
                ipv4: vec![],
                ipv6: vec![],
                state: InterfaceState::Up,
            },
            NetworkInterface {
                name: "wlan0".to_string(),
                index: Some(3),
                mac: Some("90:0F:0C:1C:D0:7B".to_string()),
                ipv4: vec![IpNet::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 18)), 24).unwrap()],
                ipv6: vec![],
                state: InterfaceState::Up,
            },
        ];
        let active = ("wlan0".to_string(), IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)));

        let mut iface_json = Vec::new();
        render_interfaces(
            &mut iface_json,
            OutputFormat::Json,
            false,
            &ifaces,
            Some(&active),
        )
        .unwrap();
        let iface_val: serde_json::Value = serde_json::from_slice(&iface_json).unwrap();
        assert_eq!(iface_val["active_interface"], "wlan0");
        assert_eq!(iface_val["interfaces"][0]["active"], false);
        assert_eq!(iface_val["interfaces"][1]["active"], true);

        // Also check monitor NDJSON output is valid JSON per line
        let ev = monitor::MonitoringEvent::new(
            "mac:aa:bb:cc:dd:ee:ff",
            monitor::MonitoringEventType::DeviceFirstObserved,
            1_700_000_000_000,
            serde_json::json!({"vendor": "Acme"}),
        );
        let mut mon_json = Vec::new();
        render_monitor_event(&mut mon_json, OutputFormat::Json, ev).unwrap();
        let mon_val: serde_json::Value = serde_json::from_slice(&mon_json).unwrap();
        assert_eq!(mon_val["event_type"], "device_first_observed");
        assert_eq!(mon_val["device_id"], "mac:aa:bb:cc:dd:ee:ff");
    }
}
