use clap::{Args, Parser, Subcommand, ValueEnum};
use std::fmt;
use std::net::IpAddr;
use std::path::PathBuf;

/// Global output format for CLI commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

/// Device status filter for `wifi-map devices`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DeviceStatusFilter {
    Online,
    Offline,
    Unknown,
}

impl DeviceStatusFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Offline => "offline",
            Self::Unknown => "unknown",
        }
    }
}

/// Export format for `wifi-map export`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ExportFormat {
    Json,
}

/// Shared monitoring configuration arguments reused by `monitor` and `serve`.
#[derive(Debug, Clone, Args)]
pub struct MonitorOpts {
    /// Polling interval in seconds (must be >= 1)
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u64).range(1..))]
    pub interval_secs: u64,

    /// Consecutive missed scans before declaring a device offline (must be >= 1)
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..))]
    pub missed_threshold: u32,
}

#[derive(Debug, Parser)]
#[command(name = "wifi-map")]
#[command(version)]
#[command(about = "Wi-Fi Network Map CLI & Daemon", long_about = None)]
pub struct Cli {
    /// Path to the SQLite database file (defaults to $XDG_DATA_HOME/wifi-netmapper/devices.db)
    #[arg(long, global = true, value_name = "PATH")]
    pub db: Option<PathBuf>,

    /// Output format for command results
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Text)]
    pub output: OutputFormat,

    /// Suppress non-essential informational banners and status notices
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    pub quiet: bool,

    /// Enable verbose diagnostic logging on stderr
    #[arg(short, long, global = true, conflicts_with = "quiet")]
    pub verbose: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// List available Linux network interfaces and identify the active default route
    Interfaces,
    /// Show the active network context (interface, IP/CIDR, subnet, and gateway)
    Network,
    /// Perform a single network scan, fingerprint devices, persist results, and summarize topology
    Scan,
    /// Run discovery and display the live network topology graph
    Topology,
    /// List persisted devices with pagination, status filtering, and text search
    Devices {
        /// Maximum number of devices to return (1..=200)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u64).range(1..=200))]
        limit: u64,

        /// Number of devices to skip for pagination (0..=100000)
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u64).range(..=100_000))]
        offset: u64,

        /// Filter persisted devices by status
        #[arg(long, value_enum)]
        status: Option<DeviceStatusFilter>,

        /// Case-insensitive search across ID, vendor, hostnames, IP, and MAC
        #[arg(long, value_name = "QUERY")]
        search: Option<String>,
    },
    /// Monitor the network continuously for device arrivals, changes, and offline transitions
    Monitor {
        #[command(flatten)]
        monitor: MonitorOpts,

        /// Maximum number of scans to execute before exiting (defaults to unlimited)
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        max_scans: Option<u64>,
    },
    /// List recorded network monitoring events
    Events {
        /// Optional device ID filter
        #[arg(long, value_name = "DEVICE_ID")]
        device: Option<String>,

        /// Maximum number of events to return (1..=200)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u64).range(1..=200))]
        limit: u64,

        /// Number of events to skip for pagination (0..=100000)
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u64).range(..=100_000))]
        offset: u64,

        /// Show only semantic state change events, excluding raw audit observations
        #[arg(long)]
        changes_only: bool,
    },
    /// Export the persisted network topology graph
    Export {
        /// Export serialization format
        #[arg(long, value_enum, default_value_t = ExportFormat::Json)]
        format: ExportFormat,

        /// Write exported output to a file path instead of stdout
        #[arg(long = "file", visible_alias = "out", value_name = "PATH")]
        file: Option<PathBuf>,

        /// Allow overwriting an existing output file
        #[arg(long)]
        force: bool,
    },
    /// Start the local REST API, WebSocket event stream, and supervised live monitor
    Serve {
        /// Bind address for the HTTP/WebSocket server (default: 127.0.0.1)
        #[arg(long, default_value = "127.0.0.1")]
        bind: IpAddr,

        /// Listening port for the HTTP/WebSocket server (default: 8080)
        #[arg(long, default_value_t = api::DEFAULT_PORT)]
        port: u16,

        #[command(flatten)]
        monitor: MonitorOpts,
    },
}

/// Sanitized CLI error carrying an explicit exit category.
#[derive(Debug)]
pub enum CliError {
    InvalidArgument(String),
    Database(String),
    NetworkUnavailable(String),
    Export(String),
    Runtime(String),
}

impl CliError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::InvalidArgument(_) => 2,
            Self::Database(_) => 3,
            Self::NetworkUnavailable(_) => 4,
            Self::Export(_) => 5,
            Self::Runtime(_) => 1,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(m)
            | Self::Database(m)
            | Self::NetworkUnavailable(m)
            | Self::Export(m)
            | Self::Runtime(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for CliError {}

pub fn validate_device_id(id: &str) -> Result<(), CliError> {
    if id.is_empty() || id.len() > 128 {
        return Err(CliError::InvalidArgument(
            "Invalid device ID: must be 1..=128 characters".to_string(),
        ));
    }
    let valid = id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'_' | b'-'));
    if !valid {
        return Err(CliError::InvalidArgument(
            "Invalid device ID: allowed characters are ASCII alphanumeric and : . _ -".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_search_query(q: &str) -> Result<String, CliError> {
    let trimmed = q.trim();
    if trimmed.is_empty() {
        return Err(CliError::InvalidArgument(
            "Search query cannot be empty or whitespace-only".to_string(),
        ));
    }
    if trimmed.len() > 128 {
        return Err(CliError::InvalidArgument(
            "Search query must be at most 128 characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}
