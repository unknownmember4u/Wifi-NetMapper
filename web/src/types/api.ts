export type DeviceStatus = 'online' | 'offline' | 'unknown';

export interface ApiErrorDetail {
  code: string;
  message: string;
}

export interface ApiErrorResponse {
  error: ApiErrorDetail;
}

export interface HealthResponse {
  status: string;
  version: string;
  database: string;
}

export interface InterfaceSummary {
  name: string;
  index: number | null;
  mac: string | null;
  state: 'up' | 'down' | 'unknown' | string;
  ipv4: string[];
  ipv6: string[];
}

export interface WirelessSummary {
  ssid: string | null;
  bssid: string | null;
  frequency_mhz: number | null;
  signal_dbm: number | null;
  link_quality: number | null;
  tx_bitrate: string | null;
}

export interface NetworkResponse {
  interface: InterfaceSummary;
  address: string;
  subnet: string;
  gateway: string;
  wireless?: WirelessSummary | null;
}

export interface ServiceResponse {
  protocol: string;
  port: number;
  name: string | null;
  first_seen_ms: number;
  last_seen_ms: number;
  first_seen_utc: string;
  last_seen_utc: string;
}

export interface AddressResponse {
  ip: string;
  mac: string | null;
  interface: string | null;
  first_seen_ms: number;
  last_seen_ms: number;
  first_seen_utc: string;
  last_seen_utc: string;
}

export interface DeviceResponse {
  id: string;
  vendor: string | null;
  hostnames: string[];
  status: DeviceStatus | string;
  first_seen_ms: number;
  last_seen_ms: number;
  first_seen_utc: string;
  last_seen_utc: string;
  addresses: AddressResponse[];
  services?: ServiceResponse[];
}

export interface PaginationMeta {
  limit: number;
  offset: number;
  total: number;
}

export interface DevicesListResponse {
  devices: DeviceResponse[];
  pagination: PaginationMeta;
}

export interface EventResponse {
  id: number;
  device_id: string | null;
  event_type: string;
  timestamp_ms: number;
  timestamp_utc: string;
  metadata: Record<string, unknown>;
}

export interface EventsListResponse {
  events: EventResponse[];
  limit: number;
  offset: number;
  returned: number;
}

export interface DeviceEventsResponse {
  device_id: string;
  events: EventResponse[];
  limit: number;
  offset: number;
  returned: number;
}

export interface TopologyNode {
  id: string;
  kind: 'device' | 'gateway' | 'local_interface' | string;
  ip_addresses: string[];
  mac_addresses: string[];
  hostnames: string[];
  vendor: string | null;
  interface: string | null;
}

export interface TopologyConfidence {
  value: number;
  level: 'confirmed' | 'inferred' | string;
}

export interface EdgeEvidence {
  source: string;
  detail: string;
  timestamp_ms: number | null;
}

export interface TopologyEdge {
  id: string;
  source: string;
  target: string;
  edge_type: 'default_gateway' | 'l2_reachability' | string;
  relation: 'observed' | 'inferred' | string;
  confidence: TopologyConfidence;
  evidence: EdgeEvidence[];
}

export interface TopologyResponse {
  nodes: Record<string, TopologyNode>;
  edges: Record<string, TopologyEdge>;
  node_count: number;
  edge_count: number;
  network_context_available: boolean;
}

export interface ScanMethodFailure {
  code: string;
  message: string;
}

export interface ScanResponse {
  status: string;
  devices_discovered: number;
  persisted: number;
  failed_persists: number;
  degraded: boolean;
  failed_methods: ScanMethodFailure[];
  duration_ms: number;
  timestamp_ms: number;
  timestamp_utc: string;
}

export type MonitoringEventType =
  | 'device_first_observed'
  | 'device_reobserved'
  | 'device_changed'
  | 'device_offline'
  | 'stream_lagged';

export interface WsEventMessage {
  event_type: MonitoringEventType | string;
  device_id: string | null;
  timestamp: number;
  timestamp_utc: string;
  metadata: Record<string, unknown>;
}

export interface DevicesQueryParams {
  limit?: number;
  offset?: number;
  status?: DeviceStatus;
  search?: string;
}

export interface EventsQueryParams {
  limit?: number;
  offset?: number;
  changes_only?: boolean;
  device_id?: string;
}
