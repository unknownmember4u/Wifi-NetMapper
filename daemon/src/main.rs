use clap::{Parser, Subcommand};
use scanner::arp::ArpDiscovery;
use scanner::discovery::{DiscoveryConfig, DiscoveryOrchestrator};
use scanner::icmp::IcmpDiscovery;
use scanner::interface::{InterfaceState, get_active_network_context, get_interfaces};
use scanner::neighbor::NeighborDiscovery;
use std::error::Error;
use tracing::{Level, info};
use tracing_subscriber::FmtSubscriber;

#[derive(Parser)]
#[command(name = "wifi-map")]
#[command(about = "Wi-Fi Network Map Daemon", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Show available interfaces
    Interfaces,
    /// Watch the network continuously (Phase 1: just shows network context)
    Network,
    /// Discover reachable devices on the local IPv4 network
    Scan,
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
        }
    }

    Ok(())
}
