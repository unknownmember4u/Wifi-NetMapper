use clap::{Parser, Subcommand};
use database::{DbError, DeviceStore, default_db_path, format_timestamp_utc};
use scanner::arp::ArpDiscovery;
use scanner::discovery::{DiscoveryConfig, DiscoveryOrchestrator};
use scanner::icmp::IcmpDiscovery;
use scanner::interface::{InterfaceState, get_active_network_context, get_interfaces};
use scanner::neighbor::NeighborDiscovery;
use std::error::Error;
use std::path::PathBuf;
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

            let interface_name = Some(ctx.interface.name.clone());
            let correlated_devices = scanner::correlation::CorrelationEngine::correlate(
                observations.clone(),
                interface_name,
            );

            let fingerprint_engine = fingerprint::FingerprintEngine::new();
            let final_devices = fingerprint_engine
                .fingerprint_devices(correlated_devices)
                .await;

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

            match DeviceStore::open(&db_path) {
                Err(e) => {
                    eprintln!(
                        "ERROR: Could not open database at {}: {}",
                        db_path.display(),
                        e
                    );
                    eprintln!("Scan results were NOT persisted.");
                }
                Ok(mut store) => {
                    let results = store.upsert_devices(&final_devices);
                    let mut ok_count = 0usize;
                    let mut err_count = 0usize;
                    for (dev, result) in final_devices.iter().zip(results.iter()) {
                        match result {
                            Ok(()) => ok_count += 1,
                            Err(e) => {
                                err_count += 1;
                                warn!("Failed to persist device {}: {}", dev.id, e);
                                eprintln!("WARN: Failed to persist {}: {}", dev.id, e);
                            }
                        }
                    }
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
                topology::EdgeType::BroadcastDomain => "BroadcastDomain",
                topology::EdgeType::RoutesViaGateway => "RoutesViaGateway",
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
