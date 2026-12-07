# Wi-Fi Network Map (`wifi-map`)

Local-first Linux Wi-Fi/LAN network discovery, device fingerprinting, SQLite history, deterministic topology mapping, live monitoring, and REST/WebSocket API daemon.

## Showcase

| Network topology | Device inventory | Live monitoring |
|---|---|---|
| ![Wi-Fi NetMapper network topology displayed on a laptop](assets/showcase/laptop-network-topology.svg) | ![Wi-Fi NetMapper device inventory displayed on a laptop](assets/showcase/laptop-device-inventory.svg) | ![Wi-Fi NetMapper live monitoring displayed on a laptop](assets/showcase/laptop-live-monitoring.svg) |

## Architecture

- **Platform:** Linux
- **Stack:** Rust · Tokio · SQLite (`rusqlite` bundled WAL) · Axum · React · TypeScript · React Flow
- **Workspace crates & frontend:**
  - `scanner` — Linux interface/route detection, ARP/ICMP/neighbor discovery, Wi-Fi link telemetry (`/proc/net/wireless`, `iw`, `nmcli`), Phase 3 identity correlation
  - `fingerprint` — Embedded IEEE OUI vendor lookup (`data/oui.json`, override via `WIFI_NETMAPPER_OUI_PATH`) and bounded reverse DNS resolution
  - `discovery` — mDNS/DNS-SD discovery, bounded common TCP service probing, and local DHCP lease hostname lookup
  - `database` — SQLite WAL persistence (`devices`, `addresses`, `events`, `services`)
  - `topology` — Evidence-backed deterministic topology graph engine
  - `monitor` — Snapshot diffing and `LiveMonitor` event engine
  - `api` — Loopback-first Axum REST API, WebSocket event stream, monitor lifecycle supervisor, and optional static SPA serving
  - `daemon` — `wifi-map` CLI binary
  - `web/` — React + Vite + TanStack Query + React Flow interactive topology web dashboard

## Build & Installation

Requirements: Rust toolchain (`cargo`, `rustc`) and a C compiler (`gcc`/`cc`, used by bundled SQLite).

```bash
# Build all workspace crates
cargo build --workspace

# Build release binary
cargo build --release -p daemon

# Or install `wifi-map` into ~/.cargo/bin
cargo install --path daemon
```

If running directly from the workspace without installing:

```bash
cargo run -p daemon -- --help
```

## Global Options

| Option | Description | Default |
|---|---|---|
| `--db <PATH>` | Override SQLite database path | `$XDG_DATA_HOME/wifi-netmapper/devices.db` (or `~/.local/share/wifi-netmapper/devices.db`) |
| `--output <text\|json>` | Select human-readable text or machine-readable JSON output | `text` |
| `-q`, `--quiet` | Suppress informational banners and status notices | `false` |
| `-v`, `--verbose` | Enable verbose (`DEBUG`/`INFO`) diagnostic logging on `stderr` | `false` |
| `-h`, `--help` | Print command help | — |
| `-V`, `--version` | Print binary version | — |

In `--output json` mode, `stdout` emits valid JSON only; warnings and diagnostics are written to `stderr`.

## Commands

### `wifi-map interfaces`
List available Linux network interfaces (name, index, state, active default route marker, MAC, IPv4, IPv6). Handles interfaces without IP addresses cleanly.

```bash
wifi-map interfaces
wifi-map --output json interfaces
```

### `wifi-map network`
Show the active network context (`interface`, `address`, `subnet`, and `gateway`). Exits non-zero if no active default route/interface is available.

```bash
wifi-map network
wifi-map --output json network
```

### `wifi-map scan`
Perform a single discovery scan on the active network, exclude the local scanning interface from remote device results, fingerprint devices, persist results to SQLite, and summarize topology. Partial discovery failures (such as missing raw-socket permissions for ARP) are reported to `stderr` without crashing.

```bash
wifi-map scan
wifi-map --db ./netmap.db --output json scan
```

### `wifi-map devices`
List persisted devices from SQLite without triggering a network scan. Supports pagination, status filtering (`online`, `offline`, or `unknown`), and case-insensitive search across device ID, vendor, hostnames, IPs, and MACs.

```bash
wifi-map devices
wifi-map devices --status online --limit 20 --offset 0
wifi-map devices --status offline
wifi-map devices --search "synology" --output json
```

### `wifi-map topology`
Run live discovery on the active network and display the evidence-backed topology graph (`LocalInterface`, `Gateway`, `Device`, `DefaultGateway`, `L2Reachability`).

```bash
wifi-map topology
wifi-map --output json topology
```

### `wifi-map monitor`
Continuously monitor the network using the supervised `LiveMonitor` engine, printing semantic state transitions (`device_first_observed`, `device_reobserved`, `device_changed`, `device_offline`). Automatically reports network disconnection and recovery, and shuts down cleanly on `Ctrl+C`.

```bash
wifi-map monitor --interval-secs 5 --missed-threshold 3
wifi-map monitor --max-scans 2 --output json
```

When `--output json` is used with `monitor`, each emitted event is printed as a compact JSON line on `stdout`, while connection status notices go to `stderr`.

### `wifi-map events`
Query persisted monitoring events from SQLite with bounded pagination and optional filtering.

```bash
wifi-map events --limit 50 --offset 0
wifi-map events --device mac:aa:bb:cc:dd:ee:ff --changes-only --output json
```

### `wifi-map export`
Build the topology graph from persisted SQLite devices (and current network context if available) via `TopologyEngine` and export it as JSON. Writes to `stdout` by default, or to `--file <PATH>`. Refuses to overwrite an existing file unless `--force` is passed.

```bash
# Export to stdout
wifi-map export --format json

# Export to a file (fails if topology.json already exists)
wifi-map export --format json --file topology.json

# Explicitly overwrite an existing file
wifi-map export --format json --file topology.json --force
```

### `wifi-map serve`
Start the local HTTP REST API, WebSocket event stream, and supervised `LiveMonitor`. Binds to `127.0.0.1:8080` by default (loopback-only local trust boundary, no authentication). Non-loopback binding requires explicitly passing `--bind <IP>`.

```bash
# Default loopback-only server (127.0.0.1:8080)
wifi-map serve

# Custom database, port, and monitor cadence
wifi-map --db ./netmap.db serve --port 8080 --interval-secs 5 --missed-threshold 3
```

Available HTTP / WebSocket endpoints (both `/api/*` and `/api/v1/*` routes are served):
- `GET /api/health` (`/api/v1/health`)
- `GET /api/network` (`/api/v1/network`)
- `GET /api/devices` (`/api/v1/devices`)
- `GET /api/devices/{id}` (`/api/v1/devices/{id}`)
- `GET /api/devices/{id}/events` (`/api/v1/devices/{id}/events`)
- `GET /api/events` (`/api/v1/events`)
- `GET /api/topology` (`/api/v1/topology`)
- `POST /api/scan` (`/api/v1/scan`) — single-scan concurrency guard (`409 Conflict` if a scan is already running) and bounded timeout
- `WS /ws` (`/api/v1/ws/events`) — live `MonitoringEvent` stream over a bounded broadcast channel

## Web Dashboard & Interactive Topology (`web/`)

Build the React frontend once to have `wifi-map serve` serve the UI directly on `http://127.0.0.1:8080/` (looks for `./web/dist` or `$WIFI_NETMAPPER_WEB_DIR`):

```bash
npm --prefix web install
npm --prefix web run build
cargo run -p daemon -- serve
```

For hot-reload development (`http://127.0.0.1:5173/`, proxying `/api` and `/ws` to `127.0.0.1:8080`):

```bash
npm --prefix web run dev
```

Run frontend checks:

```bash
npm --prefix web run typecheck
npm --prefix web test
```

## JSON Output Examples

**`wifi-map --output json network`**
```json
{
  "interface": {
    "name": "wlan0",
    "index": 3,
    "mac": "90:0F:0C:1C:D0:7B",
    "state": "up",
    "ipv4": ["192.168.1.42/24"],
    "ipv6": []
  },
  "address": "192.168.1.42/24",
  "subnet": "192.168.1.0/24",
  "gateway": "192.168.1.1"
}
```

**`wifi-map --output json devices --limit 10`**
```json
{
  "devices": [
    {
      "id": "mac:00:11:22:33:44:55",
      "vendor": "Acme Corp",
      "hostnames": ["router.local"],
      "status": "online",
      "first_seen_ms": 1700000000000,
      "last_seen_ms": 1700000005000,
      "first_seen_utc": "2023-11-14 22:13:20 UTC",
      "last_seen_utc": "2023-11-14 22:13:25 UTC",
      "addresses": [
        {
          "ip": "192.168.1.1",
          "mac": "00:11:22:33:44:55",
          "interface": "wlan0",
          "first_seen_ms": 1700000000000,
          "last_seen_ms": 1700000005000,
          "first_seen_utc": "2023-11-14 22:13:20 UTC",
          "last_seen_utc": "2023-11-14 22:13:25 UTC"
        }
      ]
    }
  ],
  "pagination": {
    "limit": 10,
    "offset": 0,
    "total": 1
  }
}
```

**`wifi-map export --format json`**
```json
{
  "nodes": {
    "interface:wlan0": {
      "id": "interface:wlan0",
      "kind": "local_interface",
      "ip_addresses": ["192.168.1.42"],
      "mac_addresses": ["90:0F:0C:1C:D0:7B"],
      "hostnames": [],
      "vendor": null,
      "interface": "wlan0"
    },
    "mac:00:11:22:33:44:55": {
      "id": "mac:00:11:22:33:44:55",
      "kind": "gateway",
      "ip_addresses": ["192.168.1.1"],
      "mac_addresses": ["00:11:22:33:44:55"],
      "hostnames": ["router.local"],
      "vendor": "Acme Corp",
      "interface": "wlan0"
    }
  },
  "edges": {
    "interface:wlan0->mac:00:11:22:33:44:55:defaultgateway": {
      "id": "interface:wlan0->mac:00:11:22:33:44:55:defaultgateway",
      "source": "interface:wlan0",
      "target": "mac:00:11:22:33:44:55",
      "edge_type": "default_gateway",
      "relation": "observed",
      "confidence": { "value": 1.0, "level": "confirmed" },
      "evidence": [
        {
          "source": "kernel_routing_table",
          "detail": "Active IPv4 default route via 192.168.1.1 on dev wlan0",
          "timestamp_ms": null
        }
      ]
    }
  },
  "node_count": 2,
  "edge_count": 1,
  "network_context_available": true
}
```

## Permissions & Troubleshooting

- **Privilege model:** `wifi-map` does **not** require running the whole application as root. Unprivileged runs automatically fall back to netlink neighbor-table inspection and unprivileged ICMP probes (when `net.ipv4.ping_group_range` permits DGRAM ICMP).
- **Enabling full raw ARP/ICMP discovery without `sudo`:**
  ```bash
  sudo setcap cap_net_raw,cap_net_admin+eip ./target/release/wifi-map
  ```
- **Common errors:**
  - `WARN [permission_denied]` during `scan`: ARP raw `AF_PACKET` sockets require `CAP_NET_RAW`. Grant `cap_net_raw,cap_net_admin+eip` or rely on neighbor-table discovery.
  - `No active network interface or default gateway found`: Ensure Wi-Fi/Ethernet is connected with an IPv4 default route (`ip route show default`).
  - `port 8080 is already in use` on `serve`: Another process is using port `8080`; pass `--port <PORT>`.
  - `Output file '...' already exists; pass --force to overwrite`: `export` refuses silent overwrites; pass `--force` or choose a new `--file` path.
  - `Database file does not exist` on `export`: Run `wifi-map scan` first or pass `--db <EXISTING_DB>`.

## Exit Codes

| Code | Meaning |
|---|---|
| `0` | Success (or clean `Ctrl+C` shutdown for `monitor` / `serve`) |
| `1` | General runtime or I/O failure |
| `2` | Invalid CLI arguments or validation failure |
| `3` | Database error (missing DB on `export`, invalid DB path, or SQLite failure) |
| `4` | Active network context unavailable |
| `5` | Export failure (existing file without `--force`, invalid output directory, write error) |
