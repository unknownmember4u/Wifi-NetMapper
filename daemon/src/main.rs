use clap::{Parser, Subcommand};
use database::{DbError, DeviceStore, default_db_path};
use scanner::arp::ArpDiscovery;
use scanner::discovery::{DiscoveryConfig, DiscoveryOrchestrator};
use scanner::icmp::IcmpDiscovery;
use scanner::interface::{InterfaceState, get_active_network_context, get_interfaces};
use scanner::neighbor::NeighborDiscovery;
use std::error::Error;
use std::path::PathBuf;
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
                "{:<25} {:<20} {:<15} {:<8} FIRST SEEN",
                "ID", "VENDOR", "HOSTNAME(s)", "STATUS"
            );
            println!("{}", "─".repeat(90));

            for row in &devices {
                let vendor = row.vendor.as_deref().unwrap_or("-");
                let hostnames = row.hostnames().unwrap_or_default().join(",");
                let hostnames_str = if hostnames.is_empty() {
                    "-".to_string()
                } else {
                    hostnames
                };
                let first_seen = row.first_seen();
                let first_seen_str = format_system_time(first_seen);

                println!(
                    "{:<25} {:<20} {:<15} {:<8} {}",
                    row.id, vendor, hostnames_str, row.status, first_seen_str
                );

                // Show address details
                let addrs = store.list_addresses(&row.id).unwrap_or_default();
                for addr in &addrs {
                    let mac = addr.mac.as_deref().unwrap_or("-");
                    println!("  IP: {:<18} MAC: {}", addr.ip, mac);
                }
            }
            println!();
            println!("Total: {} device(s)", devices.len());
        }
    }

    Ok(())
}

fn format_system_time(t: std::time::SystemTime) -> String {
    match t.duration_since(std::time::SystemTime::UNIX_EPOCH) {
        Ok(d) => {
            let secs = d.as_secs();
            // Simple UTC formatting: YYYY-MM-DD HH:MM:SS
            let s = secs % 60;
            let m = (secs / 60) % 60;
            let h = (secs / 3600) % 24;
            let total_days = secs / 86400;
            // Simplified calendar calculation for display purposes
            let year_approx = 1970 + total_days / 365;
            format!(
                "{}-??-?? {:02}:{:02}:{:02} UTC (approx year {})",
                year_approx, h, m, s, year_approx
            )
        }
        Err(_) => "unknown".to_string(),
    }
}
