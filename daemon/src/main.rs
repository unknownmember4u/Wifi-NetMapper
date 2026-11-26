use api::{
    ApiConfig, AppState, MonitorSupervisorConfig, bind_listener, serve_with_listener,
    spawn_monitor_supervisor,
};
use clap::{Parser, Subcommand};
use database::{DbError, DeviceStore, default_db_path, format_timestamp_utc};
use monitor::{LiveMonitor, MonitorConfig, MonitoringEventType, NetworkScanSource};
use scanner::arp::ArpDiscovery;
use scanner::discovery::{DiscoveryConfig, DiscoveryOrchestrator};
use scanner::icmp::IcmpDiscovery;
use scanner::interface::{InterfaceState, get_active_network_context, get_interfaces};
use scanner::neighbor::NeighborDiscovery;
use std::error::Error;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use topology::{TopologyEngine, TopologyGraph};
use tracing::{Level, info, warn};
use tracing_subscriber::FmtSubscriber;

#[derive(Parser)]
#[command(name = "wifi-map")]
#[command(about = "Wi-Fi Network Map Daemon", long_about = None)]
struct Cli {
    /// Path to the SQLite database file.
    /// Defaults to $XDG_DATA_HOME/wifi-netmapper/devices.db
    #[arg(long, global = true, value_name = "PATH")]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Show available interfaces
    Interfaces,
    /// Show the active network context
    Network,
    /// Discover devices, fingerprint them, and persist results
    Scan,
    /// Build and display the network topology graph
    Topology,
    /// List all previously persisted devices
    Devices,
    /// Monitor the network continuously for changes and events
    Monitor {
        /// Polling interval in seconds (default: 5)
        #[arg(long, default_value = "5")]
        interval_secs: u64,

        /// Number of consecutive missed scans before declaring a device offline (default: 3)
        #[arg(long, default_value = "3")]
        missed_threshold: u32,

        /// Maximum number of scans to run before exiting (defaults to unlimited)
        #[arg(long)]
        max_scans: Option<usize>,
    },
    /// List recorded network monitoring events
    Events {
        /// Optional device ID filter
        #[arg(long)]
        device: Option<String>,

        /// Maximum number of events to show (default: 50)
        #[arg(long, default_value = "50")]
        limit: usize,

        /// Show only semantic state change events, excluding raw audit observations
        #[arg(long)]
        changes_only: bool,
    },
    /// Start the local REST API, WebSocket event stream, and live monitor
    Serve {
        /// Bind address for the HTTP/WebSocket server (default: 127.0.0.1)
        #[arg(long, default_value = "127.0.0.1")]
        bind: IpAddr,

        /// Listening port for the HTTP/WebSocket server (default: 8080)
        #[arg(long, default_value_t = api::DEFAULT_PORT)]
        port: u16,

        /// Polling interval in seconds for live monitoring (default: 5)
        #[arg(long, default_value_t = 5)]
        interval_secs: u64,

        /// Consecutive missed scans before declaring a device offline (default: 3)
        #[arg(long, default_value_t = 3)]
        missed_threshold: u32,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let subscriber = FmtSubscriber::builder()
        .with_max_level(Level::INFO)
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("setting default subscriber failed");

    let cli = Cli::parse();

    match &cli.command {
        Commands::Interfaces => {
            info!("Running interfaces enumeration...");
            println!("INTERFACES");
            println!("────────────────────────────────────");
            println!("{:<10} {:<11} MAC", "NAME", "STATE");

            let interfaces = get_interfaces()?;
            for iface in interfaces {
                let state_str = match iface.state {
                    InterfaceState::Up => "UP",
                    InterfaceState::Down => "DOWN",
                    InterfaceState::Unknown => "UNKNOWN",
                };
                let mac_str = iface.mac.unwrap_or_else(|| "...".to_string());
                println!("{:<10} {:<11} {}", iface.name, state_str, mac_str);
            }
        }

        Commands::Network => {
            info!("Detecting active network context...");
            let ctx = get_active_network_context()?;
            println!("NETWORK");
            println!("────────────────────────────────────");
            println!("Interface : {}", ctx.interface.name);
            println!("Address   : {}", ctx.address);
            println!("Gateway   : {}", ctx.gateway);
            println!("Network   : {}", ctx.network);
        }

        Commands::Scan => {
            info!("Detecting active network context...");
            let ctx = get_active_network_context()?;
            println!("NETWORK");
            println!("────────────────────────────────────");
            println!("Interface : {}", ctx.interface.name);
            println!("Address   : {}", ctx.address);
            println!("Gateway   : {}", ctx.gateway);
            println!("Network   : {}", ctx.network);
            println!();

            println!("DISCOVERY");
            println!("────────────────────────────────────");
            let config = DiscoveryConfig::default();
            println!(
                "ARP        : {}",
                if config.arp_enabled {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            println!(
                "ICMP       : {}",
                if config.icmp_enabled {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            println!(
                "Neighbor   : {}",
                if config.neighbor_enabled {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            println!();

            let mut orchestrator = DiscoveryOrchestrator::new();
            if config.arp_enabled {
                orchestrator.add_method(Box::new(ArpDiscovery));
            }
            if config.icmp_enabled {
                orchestrator.add_method(Box::new(IcmpDiscovery));
            }
            if config.neighbor_enabled {
                orchestrator.add_method(Box::new(NeighborDiscovery));
            }

            let observations = orchestrator.run(&ctx, &config).await;

            println!("OBSERVATIONS");
            println!("────────────────────────────────────────────────────");
            println!("{:<12} {:<15} MAC", "SOURCE", "IP");

            for obs in &observations {
                let source = match obs.source {
                    scanner::observation::DiscoverySource::Arp => "ARP",
                    scanner::observation::DiscoverySource::Icmp => "ICMP",
                    scanner::observation::DiscoverySource::NeighborTable => "NEIGHBOR",
                };
                let mac = obs.mac.as_deref().unwrap_or("-");
                println!("{:<12} {:<15} {}", source, obs.ip, mac);
            }
            println!();
            println!("Total observations: {}", observations.len());

            let remote_devices = correlate_remote_devices(&ctx, observations);

            let fingerprint_engine = fingerprint::FingerprintEngine::new();
            let final_devices = fingerprint_engine.fingerprint_devices(remote_devices).await;

            println!("\nCORRELATED DEVICES");
            println!("──────────────────────────────────────────────────────────────────────────");
            println!(
                "{:<25} {:<20} {:<20} {:<15} MAC(s)",
                "ID", "VENDOR", "HOSTNAME(s)", "IP(s)"
            );

            for dev in &final_devices {
                let ips = dev
                    .ip_addresses
                    .iter()
                    .map(|ip| ip.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                let macs = dev
                    .mac_addresses
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(",");
                let hostnames = dev.hostnames.iter().cloned().collect::<Vec<_>>().join(",");

                let macs_str = if macs.is_empty() { "-" } else { &macs };
                let hostnames_str = if hostnames.is_empty() {
                    "-"
                } else {
                    &hostnames
                };
                let vendor_str = dev.vendor.as_deref().unwrap_or("-");

                println!(
                    "{:<25} {:<20} {:<20} {:<15} {}",
                    dev.id, vendor_str, hostnames_str, ips, macs_str
                );
            }
            println!();
            println!("Total correlated devices: {}", final_devices.len());

            // ── Persistence ────────────────────────────────────────────────
            println!("\nPERSISTENCE");
            println!("────────────────────────────────────");
            let db_path = cli.db.clone().unwrap_or_else(default_db_path);
            println!("Database  : {}", db_path.display());

            match persist_scan_devices(&final_devices, &db_path) {
                Err(e) => {
                    eprintln!(
                        "ERROR: Could not open database at {}: {}",
                        db_path.display(),
                        e
                    );
                    eprintln!("Scan results were NOT persisted.");
                }
                Ok((ok_count, err_count)) => {
                    println!("Persisted : {} device(s)", ok_count);
                    if err_count > 0 {
                        println!(
                            "Errors    : {} device(s) failed to persist (see warnings above)",
                            err_count
                        );
                    }
                }
            }

            let topology_engine = TopologyEngine::new();
            let topo_graph = topology_engine.build(Some(&ctx), &final_devices)?;
            print_topology_summary(&topo_graph);
        }

        Commands::Devices => {
            let db_path = cli.db.clone().unwrap_or_else(default_db_path);
            println!("PERSISTED DEVICES");
            println!("────────────────────────────────────");
            println!("Database  : {}", db_path.display());
            println!();

            let store = match DeviceStore::open(&db_path) {
                Ok(s) => s,
                Err(DbError::Path(e)) => {
                    eprintln!("ERROR: Cannot open database: {}", e);
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("ERROR: {}", e);
                    return Ok(());
                }
            };

            let devices = store.list_devices()?;
            if devices.is_empty() {
                println!("No devices persisted yet. Run `scan` first.");
                return Ok(());
            }

            println!(
                "{:<25} {:<20} {:<15} {:<8} {:<24} LAST SEEN",
                "ID", "VENDOR", "HOSTNAME(s)", "STATUS", "FIRST SEEN"
            );
            println!("{}", "─".repeat(110));

            for row in &devices {
                let vendor = row.vendor.as_deref().unwrap_or("-");
                let hostnames = row.hostnames().unwrap_or_default().join(",");
                let hostnames_str = if hostnames.is_empty() {
                    "-".to_string()
                } else {
                    hostnames
                };
                let first_seen_str = format_timestamp_utc(row.first_seen_ms);
                let last_seen_str = format_timestamp_utc(row.last_seen_ms);

                println!(
                    "{:<25} {:<20} {:<15} {:<8} {:<24} {}",
                    row.id, vendor, hostnames_str, row.status, first_seen_str, last_seen_str
                );

                // Show address details
                let addrs = store.list_addresses(&row.id).unwrap_or_default();
                for addr in &addrs {
                    let mac = addr.mac.as_deref().unwrap_or("-");
                    let iface = addr.interface.as_deref().unwrap_or("-");
                    let addr_last_seen = format_timestamp_utc(addr.last_seen_ms);
                    println!(
                        "  IP: {:<16} MAC: {:<18} IFACE: {:<8} LAST SEEN: {}",
                        addr.ip, mac, iface, addr_last_seen
                    );
                }
            }
            println!();
            println!("Total: {} device(s)", devices.len());
        }

        Commands::Topology => {
            info!("Detecting active network context...");
            let ctx = get_active_network_context()?;
            println!("NETWORK");
            println!("────────────────────────────────────");
            println!("Interface : {}", ctx.interface.name);
            println!("Address   : {}", ctx.address);
            println!("Gateway   : {}", ctx.gateway);
            println!("Network   : {}", ctx.network);
            println!();

            println!("Running discovery...");
            let config = DiscoveryConfig::default();
            let mut orchestrator = DiscoveryOrchestrator::new();
            if config.arp_enabled {
                orchestrator.add_method(Box::new(ArpDiscovery));
            }
            if config.icmp_enabled {
                orchestrator.add_method(Box::new(IcmpDiscovery));
            }
            if config.neighbor_enabled {
                orchestrator.add_method(Box::new(NeighborDiscovery));
            }

            let observations = orchestrator.run(&ctx, &config).await;
            let interface_name = Some(ctx.interface.name.clone());
            let correlated_devices =
                scanner::correlation::CorrelationEngine::correlate(observations, interface_name);

            let fingerprint_engine = fingerprint::FingerprintEngine::new();
            let final_devices = fingerprint_engine
                .fingerprint_devices(correlated_devices)
                .await;

            let topology_engine = TopologyEngine::new();
            let topo_graph = topology_engine.build(Some(&ctx), &final_devices)?;
            print_topology_summary(&topo_graph);
        }

        Commands::Monitor {
            interval_secs,
            missed_threshold,
            max_scans,
        } => {
            let db_path = cli.db.clone().unwrap_or_else(default_db_path);
            println!("LIVE NETWORK MONITOR");
            println!("──────────────────────────────────────────────────────────────────────────");
            println!("Database        : {}", db_path.display());
            println!("Scan Interval   : {}s", interval_secs);
            println!("Missed Threshold: {} scans", missed_threshold);
            if let Some(m) = max_scans {
                println!("Max Scans       : {}", m);
            }
            println!("Press Ctrl+C to stop monitoring cleanly.\n");

            let ctx = match get_active_network_context() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("ERROR: Failed to detect active network interface: {}", e);
                    return Ok(());
                }
            };

            let discovery_config = DiscoveryConfig::default();
            let scan_source = Arc::new(NetworkScanSource::new(ctx, discovery_config));
            let monitor_config =
                MonitorConfig::new(Duration::from_secs(*interval_secs), *missed_threshold);
            let live_monitor = LiveMonitor::new(monitor_config, db_path, scan_source);

            let (tx, mut rx) = tokio::sync::mpsc::channel::<monitor::MonitoringEvent>(100);
            let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

            // Spawn Ctrl+C listener
            let s_tx = shutdown_tx.clone();
            tokio::spawn(async move {
                if let Ok(()) = tokio::signal::ctrl_c().await {
                    println!("\nShutdown requested (Ctrl+C). Stopping monitor...");
                    let _ = s_tx.send(true);
                }
            });

            // Spawn event receiver and printer
            let printer_handle = tokio::spawn(async move {
                println!(
                    "{:<23} {:<22} {:<24} DETAILS",
                    "TIMESTAMP", "EVENT TYPE", "DEVICE ID"
                );
                println!("{}", "─".repeat(95));
                while let Some(event) = rx.recv().await {
                    let ts_str = format_timestamp_utc(event.timestamp_ms);
                    let ev_type_str = match event.event_type {
                        MonitoringEventType::DeviceFirstObserved => "[FIRST OBSERVED]",
                        MonitoringEventType::DeviceReobserved => "[REOBSERVED]",
                        MonitoringEventType::DeviceChanged => "[CHANGED]",
                        MonitoringEventType::DeviceOffline => "[OFFLINE]",
                    };
                    let details = serde_json::to_string(&event.metadata).unwrap_or_default();
                    println!(
                        "{:<23} {:<22} {:<24} {}",
                        ts_str, ev_type_str, event.device_id, details
                    );
                }
            });

            if let Err(e) = live_monitor.run(tx, shutdown_rx, *max_scans).await {
                eprintln!("Monitor error: {}", e);
            }

            let _ = printer_handle.await;
            println!("Monitor terminated.");
        }

        Commands::Events {
            device,
            limit,
            changes_only,
        } => {
            let db_path = cli.db.clone().unwrap_or_else(default_db_path);
            println!("MONITORING EVENTS");
            println!("──────────────────────────────────────────────────────────────────────────");
            println!("Database  : {}", db_path.display());
            if *changes_only {
                println!("Filter    : State changes only (excluding raw audit observations)");
            }
            println!();

            let store = match DeviceStore::open(&db_path) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("ERROR: Cannot open database: {}", e);
                    return Ok(());
                }
            };

            let events = if let Some(d) = device {
                store.list_events(d, *limit)?
            } else {
                store.list_all_events(*limit)?
            };

            let events: Vec<_> = if *changes_only {
                events
                    .into_iter()
                    .filter(|ev| ev.event_type != "observed")
                    .collect()
            } else {
                events
            };

            if events.is_empty() {
                println!("No matching events recorded yet.");
                return Ok(());
            }

            println!(
                "{:<23} {:<28} {:<24} METADATA",
                "TIMESTAMP", "EVENT TYPE", "DEVICE ID"
            );
            println!("{}", "─".repeat(100));
            for ev in &events {
                let ts_str = format_timestamp_utc(ev.timestamp_ms);
                let dev_id = ev.device_id.as_deref().unwrap_or("-");
                let ev_label = match ev.event_type.as_str() {
                    "device_first_observed" => "[CHANGE] First Observed",
                    "device_reobserved" => "[CHANGE] Reobserved",
                    "device_changed" => "[CHANGE] Attributes Changed",
                    "device_offline" => "[CHANGE] Offline",
                    "observed" => "[AUDIT] Raw Observation",
                    other => other,
                };
                println!(
                    "{:<23} {:<28} {:<24} {}",
                    ts_str, ev_label, dev_id, ev.metadata_json
                );
            }
        }

        Commands::Serve {
            bind,
            port,
            interval_secs,
            missed_threshold,
        } => {
            if *interval_secs == 0 {
                return Err("interval-secs must be at least 1".into());
            }
            if *missed_threshold == 0 {
                return Err("missed-threshold must be at least 1".into());
            }

            let db_path = cli.db.clone().unwrap_or_else(default_db_path);
            // Initialize schema eagerly so health/read endpoints succeed immediately.
            let _ = DeviceStore::open(&db_path)?;

            let config = ApiConfig {
                bind_addr: *bind,
                port: *port,
                db_path: db_path.clone(),
                ..ApiConfig::default()
            };

            let listener = bind_listener(config.socket_addr()).await?;
            let bound_addr = listener.local_addr()?;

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
                    Duration::from_secs(*interval_secs),
                    *missed_threshold,
                ),
                scan_timeout: config.scan_timeout,
                ..MonitorSupervisorConfig::default()
            };
            let supervisor_handle = spawn_monitor_supervisor(state.clone(), supervisor_config);

            println!("WIFI-NETMAPPER API SERVER");
            println!("──────────────────────────────────────────────────────────────────────────");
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
            println!("Monitor   : supervised (auto-starts/restarts with active network context)");
            println!("Press Ctrl+C to shut down cleanly.\n");

            let s_tx = shutdown_tx.clone();
            tokio::spawn(async move {
                if let Ok(()) = tokio::signal::ctrl_c().await {
                    info!("Shutdown requested (Ctrl+C). Stopping API server and monitor...");
                    let _ = s_tx.send(true);
                }
            });

            serve_with_listener(listener, state, shutdown_rx).await?;
            let _ = shutdown_tx.send(true);
            let _ = supervisor_handle.await;
            info!("API server terminated cleanly.");
        }
    }

    Ok(())
}

fn print_topology_summary(graph: &TopologyGraph) {
    println!("\nTOPOLOGY GRAPH");
    println!("──────────────────────────────────────────────────────────────────────────");
    let mut gw_count = 0;
    let mut iface_count = 0;
    let mut dev_count = 0;
    for node in graph.nodes.values() {
        match node.kind {
            topology::NodeKind::Gateway => gw_count += 1,
            topology::NodeKind::LocalInterface => iface_count += 1,
            topology::NodeKind::Device => dev_count += 1,
        }
    }

    let mut obs_count = 0;
    let mut inf_count = 0;
    for edge in graph.edges.values() {
        match edge.relation {
            topology::RelationKind::Observed => obs_count += 1,
            topology::RelationKind::Inferred => inf_count += 1,
        }
    }

    println!(
        "Nodes: {} ({} Gateway, {} Local Interface, {} Device)",
        graph.nodes.len(),
        gw_count,
        iface_count,
        dev_count
    );
    println!(
        "Edges: {} ({} Observed, {} Inferred)",
        graph.edges.len(),
        obs_count,
        inf_count
    );
    println!();

    if !graph.nodes.is_empty() {
        println!(
            "{:<25} {:<16} {:<18} {:<18} HOSTNAME(s)",
            "NODE ID", "KIND", "IP(s)", "MAC(s)"
        );
        println!("{}", "─".repeat(95));
        for node in graph.nodes.values() {
            let kind_str = match node.kind {
                topology::NodeKind::Gateway => "Gateway",
                topology::NodeKind::LocalInterface => "LocalInterface",
                topology::NodeKind::Device => "Device",
            };
            let ips = node
                .ip_addresses
                .iter()
                .map(|ip| ip.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let macs = node
                .mac_addresses
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            let hostnames = node.hostnames.iter().cloned().collect::<Vec<_>>().join(",");

            let ips_str = if ips.is_empty() { "-" } else { &ips };
            let macs_str = if macs.is_empty() { "-" } else { &macs };
            let hostnames_str = if hostnames.is_empty() {
                "-"
            } else {
                &hostnames
            };

            println!(
                "{:<25} {:<16} {:<18} {:<18} {}",
                node.id, kind_str, ips_str, macs_str, hostnames_str
            );
        }
        println!();
    }

    if !graph.edges.is_empty() {
        println!("{:<11} {:<18} {:<6} RELATIONSHIP", "STATUS", "TYPE", "CONF");
        println!("{}", "─".repeat(95));
        for edge in graph.edges.values() {
            let status_str = match edge.relation {
                topology::RelationKind::Observed => "[OBSERVED]",
                topology::RelationKind::Inferred => "[INFERRED]",
            };
            let type_str = match edge.edge_type {
                topology::EdgeType::DefaultGateway => "DefaultGateway",
                topology::EdgeType::L2Reachability => "L2Reachability",
            };
            let conf_pct = format!("{:.0}%", edge.confidence.value() * 100.0);

            println!(
                "{:<11} {:<18} {:<6} {} -> {}",
                status_str, type_str, conf_pct, edge.source, edge.target
            );
            for ev in &edge.evidence {
                println!("            ↳ Evidence: {} ({})", ev.detail, ev.source);
            }
        }
        println!();
    }
}

fn correlate_remote_devices(
    ctx: &scanner::interface::NetworkContext,
    observations: Vec<scanner::observation::Observation>,
) -> Vec<scanner::device::Device> {
    let interface_name = Some(ctx.interface.name.clone());
    scanner::correlation::CorrelationEngine::correlate(observations, interface_name)
        .into_iter()
        .filter(|dev| !ctx.is_local_device(dev))
        .collect()
}

fn persist_scan_devices(
    devices: &[scanner::device::Device],
    db_path: &std::path::Path,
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
                eprintln!("WARN: Failed to persist {}: {}", dev.id, e);
            }
        }
    }
    Ok((ok_count, err_count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ipnet::IpNet;
    use scanner::interface::{NetworkContext, NetworkInterface};
    use scanner::observation::{DiscoverySource, Observation};
    use std::net::Ipv4Addr;
    use tempfile::TempDir;

    #[test]
    fn test_serve_cli_defaults_to_loopback_8080() {
        let cli = Cli::try_parse_from(["wifi-map", "serve"]).unwrap();
        match cli.command {
            Commands::Serve {
                bind,
                port,
                interval_secs,
                missed_threshold,
            } => {
                assert_eq!(bind, IpAddr::V4(Ipv4Addr::LOCALHOST));
                assert_eq!(port, 8080);
                assert_eq!(interval_secs, 5);
                assert_eq!(missed_threshold, 3);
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
                interval_secs,
                missed_threshold,
            } => {
                assert_eq!(bind, IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)));
                assert_eq!(port, 9090);
                assert_eq!(interval_secs, 10);
                assert_eq!(missed_threshold, 4);
            }
            _ => panic!("Expected Serve command"),
        }
    }

    #[tokio::test]
    async fn test_cli_scan_pipeline_excludes_local_interface_before_persistence() {
        let address = IpNet::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 18)), 24).unwrap();
        let ctx = NetworkContext {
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
        };

        let observations = vec![
            // Local interface IP-only observation (e.g. kernel loopback reply)
            Observation::new(
                DiscoverySource::Icmp,
                Ipv4Addr::new(10, 0, 0, 18),
                None,
                None,
            ),
            // Local interface MAC observation
            Observation::new(
                DiscoverySource::Arp,
                Ipv4Addr::new(10, 0, 0, 18),
                Some("90:0F:0C:1C:D0:7B".to_string()),
                None,
            ),
            // Legitimate remote IP-only device
            Observation::new(
                DiscoverySource::Icmp,
                Ipv4Addr::new(10, 0, 0, 42),
                None,
                None,
            ),
            // Legitimate remote MAC-identified gateway
            Observation::new(
                DiscoverySource::NeighborTable,
                Ipv4Addr::new(10, 0, 0, 1),
                Some("00:11:22:33:44:55".to_string()),
                Some("REACHABLE".to_string()),
            ),
        ];

        let remote_devices = correlate_remote_devices(&ctx, observations);
        let fp = fingerprint::FingerprintEngine::new()
            .with_oui_db(Default::default())
            .with_resolver(|_| None);
        let final_devices = fp.fingerprint_devices(remote_devices).await;

        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("cli_scan.db");
        let (ok_count, err_count) = persist_scan_devices(&final_devices, &db_path).unwrap();
        assert_eq!(ok_count, 2);
        assert_eq!(err_count, 0);

        let store = DeviceStore::open(&db_path).unwrap();
        let persisted = store.list_devices().unwrap();
        assert_eq!(persisted.len(), 2);

        // Local machine must NOT be persisted as IP-only or MAC device
        assert!(matches!(
            store.get_device("ip:10.0.0.18"),
            Err(DbError::NotFound(_))
        ));
        assert!(matches!(
            store.get_device("mac:90:0f:0c:1c:d0:7b"),
            Err(DbError::NotFound(_))
        ));

        // Remote IP-only and remote MAC devices MUST preserve Phase 3 identities
        assert!(store.get_device("ip:10.0.0.42").is_ok());
        assert!(store.get_device("mac:00:11:22:33:44:55").is_ok());
    }
}
