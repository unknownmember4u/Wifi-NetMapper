use database::{AddressRow, DeviceRow, EventRow, ServiceRow, format_timestamp_utc};
use monitor::{MonitoringEvent, MonitoringEventType};
use scanner::interface::{InterfaceState, NetworkContext, get_wireless_info};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use topology::{TopologyEdge, TopologyGraph, TopologyNode};

#[derive(Debug, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
    pub database: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InterfaceSummary {
    pub name: String,
    pub index: Option<u32>,
    pub mac: Option<String>,
    pub state: String,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WirelessSummary {
    pub ssid: Option<String>,
    pub bssid: Option<String>,
    pub frequency_mhz: Option<u32>,
    pub signal_dbm: Option<i32>,
    pub link_quality: Option<u32>,
    pub tx_bitrate: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NetworkResponse {
    pub interface: InterfaceSummary,
    pub address: String,
    pub subnet: String,
    pub gateway: String,
    #[serde(default)]
    pub wireless: Option<WirelessSummary>,
}

impl From<&NetworkContext> for NetworkResponse {
    fn from(ctx: &NetworkContext) -> Self {
        let state = match ctx.interface.state {
            InterfaceState::Up => "up",
            InterfaceState::Down => "down",
            InterfaceState::Unknown => "unknown",
        }
        .to_string();

        let wireless = get_wireless_info(&ctx.interface.name).map(|w| WirelessSummary {
            ssid: w.ssid,
            bssid: w.bssid,
            frequency_mhz: w.frequency_mhz,
            signal_dbm: w.signal_dbm,
            link_quality: w.link_quality,
            tx_bitrate: w.tx_bitrate,
        });

        Self {
            interface: InterfaceSummary {
                name: ctx.interface.name.clone(),
                index: ctx.interface.index,
                mac: ctx.interface.mac.clone(),
                state,
                ipv4: ctx.interface.ipv4.iter().map(ToString::to_string).collect(),
                ipv6: ctx.interface.ipv6.iter().map(ToString::to_string).collect(),
            },
            address: ctx.address.to_string(),
            subnet: ctx.network.to_string(),
            gateway: ctx.gateway.to_string(),
            wireless,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AddressResponse {
    pub ip: String,
    pub mac: Option<String>,
    pub interface: Option<String>,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
    pub first_seen_utc: String,
    pub last_seen_utc: String,
}

impl From<AddressRow> for AddressResponse {
    fn from(row: AddressRow) -> Self {
        Self {
            ip: row.ip,
            mac: row.mac,
            interface: row.interface,
            first_seen_ms: row.first_seen_ms,
            last_seen_ms: row.last_seen_ms,
            first_seen_utc: format_timestamp_utc(row.first_seen_ms),
            last_seen_utc: format_timestamp_utc(row.last_seen_ms),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ServiceResponse {
    pub protocol: String,
    pub port: u16,
    pub name: Option<String>,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
    pub first_seen_utc: String,
    pub last_seen_utc: String,
}

impl From<ServiceRow> for ServiceResponse {
    fn from(row: ServiceRow) -> Self {
        Self {
            protocol: row.protocol,
            port: row.port,
            name: row.name,
            first_seen_ms: row.first_seen_ms,
            last_seen_ms: row.last_seen_ms,
            first_seen_utc: format_timestamp_utc(row.first_seen_ms),
            last_seen_utc: format_timestamp_utc(row.last_seen_ms),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceResponse {
    pub id: String,
    pub vendor: Option<String>,
    pub hostnames: Vec<String>,
    pub status: String,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
    pub first_seen_utc: String,
    pub last_seen_utc: String,
    pub addresses: Vec<AddressResponse>,
    #[serde(default)]
    pub services: Vec<ServiceResponse>,
}

impl DeviceResponse {
    pub fn from_rows(row: DeviceRow, addresses: Vec<AddressRow>) -> Self {
        Self::from_rows_with_services(row, addresses, Vec::new())
    }

    pub fn from_rows_with_services(
        row: DeviceRow,
        addresses: Vec<AddressRow>,
        services: Vec<ServiceRow>,
    ) -> Self {
        let hostnames = row.hostnames().unwrap_or_default();
        Self {
            id: row.id,
            vendor: row.vendor,
            hostnames,
            status: row.status,
            first_seen_ms: row.first_seen_ms,
            last_seen_ms: row.last_seen_ms,
            first_seen_utc: format_timestamp_utc(row.first_seen_ms),
            last_seen_utc: format_timestamp_utc(row.last_seen_ms),
            addresses: addresses.into_iter().map(AddressResponse::from).collect(),
            services: services.into_iter().map(ServiceResponse::from).collect(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaginationMeta {
    pub limit: usize,
    pub offset: usize,
    pub total: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DevicesListResponse {
    pub devices: Vec<DeviceResponse>,
    pub pagination: PaginationMeta,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EventResponse {
    pub id: i64,
    pub device_id: Option<String>,
    pub event_type: String,
    pub timestamp_ms: i64,
    pub timestamp_utc: String,
    pub metadata: serde_json::Value,
}

impl From<EventRow> for EventResponse {
    fn from(row: EventRow) -> Self {
        let metadata = row.metadata().unwrap_or_else(|_| serde_json::json!({}));
        Self {
            id: row.id,
            device_id: row.device_id,
            event_type: row.event_type,
            timestamp_ms: row.timestamp_ms,
            timestamp_utc: format_timestamp_utc(row.timestamp_ms),
            metadata,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EventsListResponse {
    pub events: Vec<EventResponse>,
    pub limit: usize,
    pub offset: usize,
    pub returned: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceEventsResponse {
    pub device_id: String,
    pub events: Vec<EventResponse>,
    pub limit: usize,
    pub offset: usize,
    pub returned: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TopologyResponse {
    pub nodes: BTreeMap<String, TopologyNode>,
    pub edges: BTreeMap<String, TopologyEdge>,
    pub node_count: usize,
    pub edge_count: usize,
    pub network_context_available: bool,
}

impl TopologyResponse {
    pub fn from_graph(graph: TopologyGraph, network_context_available: bool) -> Self {
        let node_count = graph.nodes.len();
        let edge_count = graph.edges.len();
        Self {
            nodes: graph.nodes,
            edges: graph.edges,
            node_count,
            edge_count,
            network_context_available,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScanMethodFailure {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ScanResponse {
    pub status: String,
    pub devices_discovered: usize,
    pub persisted: usize,
    pub failed_persists: usize,
    pub degraded: bool,
    pub failed_methods: Vec<ScanMethodFailure>,
    pub duration_ms: u64,
    pub timestamp_ms: i64,
    pub timestamp_utc: String,
}

/// Live WebSocket event frame derived directly from `monitor::MonitoringEvent`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsEventMessage {
    pub event_type: String,
    pub device_id: Option<String>,
    pub timestamp: i64,
    pub timestamp_utc: String,
    pub metadata: serde_json::Value,
}

impl From<MonitoringEvent> for WsEventMessage {
    fn from(ev: MonitoringEvent) -> Self {
        let event_type = match ev.event_type {
            MonitoringEventType::DeviceFirstObserved => "device_first_observed",
            MonitoringEventType::DeviceReobserved => "device_reobserved",
            MonitoringEventType::DeviceChanged => "device_changed",
            MonitoringEventType::DeviceOffline => "device_offline",
        }
        .to_string();

        Self {
            event_type,
            device_id: Some(ev.device_id),
            timestamp: ev.timestamp_ms,
            timestamp_utc: format_timestamp_utc(ev.timestamp_ms),
            metadata: ev.metadata,
        }
    }
}

impl WsEventMessage {
    /// Lag notification sent to a WebSocket client when its broadcast receiver falls behind.
    pub fn lagged(skipped: u64, timestamp_ms: i64) -> Self {
        Self {
            event_type: "stream_lagged".to_string(),
            device_id: None,
            timestamp: timestamp_ms,
            timestamp_utc: format_timestamp_utc(timestamp_ms),
            metadata: serde_json::json!({
                "skipped_events": skipped,
                "reason": "broadcast_receiver_lagged",
                "message": "Client fell behind and missed broadcast events; query /api/events for persisted history.",
            }),
        }
    }
}
