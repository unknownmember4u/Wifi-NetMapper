use crate::cli::OutputFormat;
use api::{
    DeviceResponse, DevicesListResponse, EventsListResponse, InterfaceSummary, NetworkResponse,
    ScanMethodFailure, TopologyResponse, WsEventMessage,
};
use database::format_timestamp_utc;
use monitor::MonitoringEvent;
use scanner::device::{Device, DeviceStatus};
use scanner::interface::{InterfaceState, NetworkContext, NetworkInterface};
use serde::Serialize;
use std::io::Write;
use topology::TopologyGraph;

#[derive(Debug, Serialize)]
pub struct InterfacesOutput {
    pub active_interface: Option<String>,
    pub default_gateway: Option<String>,
    pub interfaces: Vec<InterfaceEntryOutput>,
}

#[derive(Debug, Serialize)]
pub struct InterfaceEntryOutput {
    #[serde(flatten)]
    pub summary: InterfaceSummary,
    pub active: bool,
}

#[derive(Debug, Serialize)]
pub struct ScanServiceSummary {
    pub protocol: String,
    pub port: u16,
    pub name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ScanDeviceSummary {
    pub id: String,
    pub status: String,
    pub vendor: Option<String>,
    pub hostnames: Vec<String>,
    pub ip_addresses: Vec<String>,
    pub mac_addresses: Vec<String>,
    pub interface: Option<String>,
    pub services: Vec<ScanServiceSummary>,
}

impl From<&Device> for ScanDeviceSummary {
    fn from(dev: &Device) -> Self {
        let status = match dev.status {
            DeviceStatus::Online => "online",
            DeviceStatus::Offline => "offline",
            DeviceStatus::Unknown => "unknown",
        }
        .to_string();
        Self {
            id: dev.id.clone(),
            status,
            vendor: dev.vendor.clone(),
            hostnames: dev.hostnames.iter().cloned().collect(),
            ip_addresses: dev.ip_addresses.iter().map(ToString::to_string).collect(),
            mac_addresses: dev.mac_addresses.iter().cloned().collect(),
            interface: dev.interface.clone(),
            services: dev
                .services
                .iter()
                .map(|s| ScanServiceSummary {
                    protocol: s.protocol.clone(),
                    port: s.port,
                    name: s.name.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ScanOutput {
    pub network: NetworkResponse,
    pub devices_discovered: usize,
    pub persisted: usize,
    pub failed_persists: usize,
    pub degraded: bool,
    pub failed_methods: Vec<ScanMethodFailure>,
    pub duration_ms: u64,
    pub devices: Vec<ScanDeviceSummary>,
    pub topology: TopologyResponse,
}

#[derive(Debug, Serialize)]
pub struct ExportSummaryOutput {
    pub status: String,
    pub format: String,
    pub file: String,
    pub node_count: usize,
    pub edge_count: usize,
}

pub fn interface_to_summary(iface: &NetworkInterface) -> InterfaceSummary {
    let state = match iface.state {
        InterfaceState::Up => "up",
        InterfaceState::Down => "down",
        InterfaceState::Unknown => "unknown",
    }
    .to_string();

    InterfaceSummary {
        name: iface.name.clone(),
        index: iface.index,
        mac: iface.mac.clone(),
        state,
        ipv4: iface.ipv4.iter().map(ToString::to_string).collect(),
        ipv6: iface.ipv6.iter().map(ToString::to_string).collect(),
    }
}

pub fn write_json<T: Serialize, W: Write>(value: &T, out: &mut W) -> std::io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, value).map_err(std::io::Error::other)?;
    writeln!(out)
}

pub fn render_interfaces<W: Write>(
    out: &mut W,
    format: OutputFormat,
    quiet: bool,
    interfaces: &[NetworkInterface],
    active_route: Option<&(String, std::net::IpAddr)>,
) -> std::io::Result<()> {
    let active_name = active_route.map(|(n, _)| n.as_str());
    let payload = InterfacesOutput {
        active_interface: active_route.map(|(n, _)| n.clone()),
        default_gateway: active_route.map(|(_, g)| g.to_string()),
        interfaces: interfaces
            .iter()
            .map(|iface| InterfaceEntryOutput {
                summary: interface_to_summary(iface),
                active: active_name == Some(iface.name.as_str()),
            })
            .collect(),
    };

    if format == OutputFormat::Json {
        return write_json(&payload, out);
    }

    if !quiet {
        writeln!(out, "INTERFACES")?;
        writeln!(
            out,
            "──────────────────────────────────────────────────────────────────────────────────────────"
        )?;
        if let Some((iface, gw)) = active_route {
            writeln!(out, "Active default route: {iface} (via {gw})")?;
            writeln!(out)?;
        }
        writeln!(
            out,
            "{:<10} {:<5} {:<8} {:<6} {:<18} {:<18} IPV6",
            "NAME", "IDX", "STATE", "ACTIVE", "MAC", "IPV4"
        )?;
    }

    for entry in &payload.interfaces {
        let idx = entry
            .summary
            .index
            .map(|i| i.to_string())
            .unwrap_or_else(|| "-".to_string());
        let active_mark = if entry.active { "*" } else { "-" };
        let mac = entry.summary.mac.as_deref().unwrap_or("-");
        let ipv4 = if entry.summary.ipv4.is_empty() {
            "-".to_string()
        } else {
            entry.summary.ipv4.join(",")
        };
        let ipv6 = if entry.summary.ipv6.is_empty() {
            "-".to_string()
        } else {
            entry.summary.ipv6.join(",")
        };
        writeln!(
            out,
            "{:<10} {:<5} {:<8} {:<6} {:<18} {:<18} {}",
            entry.summary.name,
            idx,
            entry.summary.state.to_uppercase(),
            active_mark,
            mac,
            ipv4,
            ipv6
        )?;
    }

    Ok(())
}

pub fn render_network<W: Write>(
    out: &mut W,
    format: OutputFormat,
    quiet: bool,
    ctx: &NetworkContext,
) -> std::io::Result<()> {
    let resp = NetworkResponse::from(ctx);
    if format == OutputFormat::Json {
        return write_json(&resp, out);
    }

    if !quiet {
        writeln!(out, "NETWORK")?;
        writeln!(out, "────────────────────────────────────")?;
    }
    writeln!(out, "Interface : {}", resp.interface.name)?;
    writeln!(out, "Address   : {}", resp.address)?;
    writeln!(out, "Gateway   : {}", resp.gateway)?;
    writeln!(out, "Subnet    : {}", resp.subnet)?;
    if let Some(w) = &resp.wireless {
        if let Some(ssid) = &w.ssid {
            writeln!(out, "Wi-Fi SSID: {ssid}")?;
        }
        if let Some(bssid) = &w.bssid {
            writeln!(out, "Wi-Fi BSSID: {bssid}")?;
        }
        if let Some(sig) = w.signal_dbm {
            writeln!(out, "Signal    : {sig} dBm")?;
        }
        if let Some(freq) = w.frequency_mhz {
            writeln!(out, "Frequency : {freq} MHz")?;
        }
    }
    Ok(())
}

pub fn render_scan_text<W: Write, E: Write>(
    out: &mut W,
    err: &mut E,
    quiet: bool,
    output: &ScanOutput,
    db_path: &std::path::Path,
) -> std::io::Result<()> {
    if !quiet {
        writeln!(out, "NETWORK")?;
        writeln!(out, "────────────────────────────────────")?;
        writeln!(out, "Interface : {}", output.network.interface.name)?;
        writeln!(out, "Address   : {}", output.network.address)?;
        writeln!(out, "Subnet    : {}", output.network.subnet)?;
        writeln!(out, "Gateway   : {}", output.network.gateway)?;
        writeln!(out)?;
    }

    if output.degraded && !quiet {
        emit_scan_degraded_diagnostics(err, &output.failed_methods)?;
    }

    if !quiet {
        writeln!(
            out,
            "DISCOVERED DEVICES ({} found in {}ms)",
            output.devices_discovered, output.duration_ms
        )?;
        writeln!(
            out,
            "──────────────────────────────────────────────────────────────────────────────────────────"
        )?;
        writeln!(
            out,
            "{:<25} {:<8} {:<18} {:<16} {:<18} HOSTNAME(s)",
            "ID", "STATUS", "VENDOR", "IP(s)", "MAC(s)"
        )?;
    }

    for dev in &output.devices {
        let ips = if dev.ip_addresses.is_empty() {
            "-".to_string()
        } else {
            dev.ip_addresses.join(",")
        };
        let macs = if dev.mac_addresses.is_empty() {
            "-".to_string()
        } else {
            dev.mac_addresses.join(",")
        };
        let hostnames = if dev.hostnames.is_empty() {
            "-".to_string()
        } else {
            dev.hostnames.join(",")
        };
        let vendor = dev.vendor.as_deref().unwrap_or("-");
        writeln!(
            out,
            "{:<25} {:<8} {:<18} {:<16} {:<18} {}",
            dev.id, dev.status, vendor, ips, macs, hostnames
        )?;
    }

    if !quiet {
        writeln!(out)?;
        writeln!(out, "PERSISTENCE")?;
        writeln!(out, "────────────────────────────────────")?;
        writeln!(out, "Database  : {}", db_path.display())?;
        writeln!(out, "Persisted : {} device(s)", output.persisted)?;
        if output.failed_persists > 0 {
            writeln!(
                out,
                "Errors    : {} device(s) failed to persist",
                output.failed_persists
            )?;
        }
        writeln!(
            out,
            "Topology  : {} node(s), {} edge(s)",
            output.topology.node_count, output.topology.edge_count
        )?;
    }

    Ok(())
}

pub fn emit_scan_degraded_diagnostics<E: Write>(
    err: &mut E,
    failures: &[ScanMethodFailure],
) -> std::io::Result<()> {
    for failure in failures {
        writeln!(err, "WARN [{}]: {}", failure.code, failure.message)?;
        if failure.code == "permission_denied" {
            writeln!(
                err,
                "Hint: Raw ARP/ICMP discovery requires CAP_NET_RAW or CAP_NET_ADMIN capabilities; continuing with available probes."
            )?;
        }
    }
    Ok(())
}

pub fn render_devices<W: Write>(
    out: &mut W,
    format: OutputFormat,
    quiet: bool,
    resp: &DevicesListResponse,
) -> std::io::Result<()> {
    if format == OutputFormat::Json {
        return write_json(resp, out);
    }

    if resp.devices.is_empty() {
        if !quiet {
            if resp.pagination.total == 0 {
                writeln!(out, "No matching persisted devices found.")?;
            } else {
                writeln!(
                    out,
                    "No devices on this page (offset={}, total={}).",
                    resp.pagination.offset, resp.pagination.total
                )?;
            }
        }
        return Ok(());
    }

    if !quiet {
        writeln!(
            out,
            "{:<25} {:<18} {:<18} {:<8} {:<24} LAST SEEN",
            "ID", "VENDOR", "HOSTNAME(s)", "STATUS", "FIRST SEEN"
        )?;
        writeln!(out, "{}", "─".repeat(110))?;
    }

    for dev in &resp.devices {
        print_device_row_text(out, dev)?;
    }

    if !quiet {
        writeln!(out)?;
        writeln!(
            out,
            "Showing {} of {} device(s) (limit={}, offset={})",
            resp.devices.len(),
            resp.pagination.total,
            resp.pagination.limit,
            resp.pagination.offset
        )?;
    }
    Ok(())
}

fn print_device_row_text<W: Write>(out: &mut W, dev: &DeviceResponse) -> std::io::Result<()> {
    let vendor = dev.vendor.as_deref().unwrap_or("-");
    let hostnames = if dev.hostnames.is_empty() {
        "-".to_string()
    } else {
        dev.hostnames.join(",")
    };
    writeln!(
        out,
        "{:<25} {:<18} {:<18} {:<8} {:<24} {}",
        dev.id, vendor, hostnames, dev.status, dev.first_seen_utc, dev.last_seen_utc
    )?;
    for addr in &dev.addresses {
        let mac = addr.mac.as_deref().unwrap_or("-");
        let iface = addr.interface.as_deref().unwrap_or("-");
        writeln!(
            out,
            "  IP: {:<16} MAC: {:<18} IFACE: {:<8} LAST SEEN: {}",
            addr.ip, mac, iface, addr.last_seen_utc
        )?;
    }
    Ok(())
}

pub fn render_events<W: Write>(
    out: &mut W,
    format: OutputFormat,
    quiet: bool,
    resp: &EventsListResponse,
) -> std::io::Result<()> {
    if format == OutputFormat::Json {
        return write_json(resp, out);
    }

    if resp.events.is_empty() {
        if !quiet {
            writeln!(out, "No matching events recorded yet.")?;
        }
        return Ok(());
    }

    if !quiet {
        writeln!(
            out,
            "{:<23} {:<28} {:<24} METADATA",
            "TIMESTAMP", "EVENT TYPE", "DEVICE ID"
        )?;
        writeln!(out, "{}", "─".repeat(100))?;
    }

    for ev in &resp.events {
        let dev_id = ev.device_id.as_deref().unwrap_or("-");
        let ev_label = match ev.event_type.as_str() {
            "device_first_observed" => "[CHANGE] First Observed",
            "device_reobserved" => "[CHANGE] Reobserved",
            "device_changed" => "[CHANGE] Attributes Changed",
            "device_offline" => "[CHANGE] Offline",
            "observed" => "[AUDIT] Raw Observation",
            other => other,
        };
        let meta = serde_json::to_string(&ev.metadata).unwrap_or_else(|_| "{}".to_string());
        writeln!(
            out,
            "{:<23} {:<28} {:<24} {}",
            ev.timestamp_utc, ev_label, dev_id, meta
        )?;
    }

    if !quiet {
        writeln!(out)?;
        writeln!(
            out,
            "Returned {} event(s) (limit={}, offset={})",
            resp.returned, resp.limit, resp.offset
        )?;
    }
    Ok(())
}

pub fn render_monitor_event<W: Write>(
    out: &mut W,
    format: OutputFormat,
    ev: MonitoringEvent,
) -> std::io::Result<()> {
    if format == OutputFormat::Json {
        let msg = WsEventMessage::from(ev);
        let line = serde_json::to_string(&msg).map_err(std::io::Error::other)?;
        return writeln!(out, "{line}");
    }

    let ts_str = format_timestamp_utc(ev.timestamp_ms);
    let ev_type_str = match ev.event_type {
        monitor::MonitoringEventType::DeviceFirstObserved => "[FIRST OBSERVED]",
        monitor::MonitoringEventType::DeviceReobserved => "[REOBSERVED]",
        monitor::MonitoringEventType::DeviceChanged => "[CHANGED]",
        monitor::MonitoringEventType::DeviceOffline => "[OFFLINE]",
    };
    let details = serde_json::to_string(&ev.metadata).unwrap_or_default();
    writeln!(
        out,
        "{:<23} {:<22} {:<24} {}",
        ts_str, ev_type_str, ev.device_id, details
    )
}

pub fn render_topology_summary<W: Write>(
    out: &mut W,
    graph: &TopologyGraph,
    quiet: bool,
) -> std::io::Result<()> {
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

    if !quiet {
        writeln!(out, "TOPOLOGY GRAPH")?;
        writeln!(
            out,
            "──────────────────────────────────────────────────────────────────────────"
        )?;
        writeln!(
            out,
            "Nodes: {} ({} Gateway, {} Local Interface, {} Device)",
            graph.nodes.len(),
            gw_count,
            iface_count,
            dev_count
        )?;
        writeln!(
            out,
            "Edges: {} ({} Observed, {} Inferred)",
            graph.edges.len(),
            obs_count,
            inf_count
        )?;
        writeln!(out)?;
    }

    if !graph.nodes.is_empty() {
        if !quiet {
            writeln!(
                out,
                "{:<25} {:<16} {:<18} {:<18} HOSTNAME(s)",
                "NODE ID", "KIND", "IP(s)", "MAC(s)"
            )?;
            writeln!(out, "{}", "─".repeat(95))?;
        }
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

            writeln!(
                out,
                "{:<25} {:<16} {:<18} {:<18} {}",
                node.id, kind_str, ips_str, macs_str, hostnames_str
            )?;
        }
        writeln!(out)?;
    }

    if !graph.edges.is_empty() {
        if !quiet {
            writeln!(
                out,
                "{:<11} {:<18} {:<6} RELATIONSHIP",
                "STATUS", "TYPE", "CONF"
            )?;
            writeln!(out, "{}", "─".repeat(95))?;
        }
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

            writeln!(
                out,
                "{:<11} {:<18} {:<6} {} -> {}",
                status_str, type_str, conf_pct, edge.source, edge.target
            )?;
            if !quiet {
                for ev in &edge.evidence {
                    writeln!(out, "            ↳ Evidence: {} ({})", ev.detail, ev.source)?;
                }
            }
        }
    }

    Ok(())
}
