use crate::device::Device;
use ipnet::IpNet;
use nix::ifaddrs::getifaddrs;
use nix::net::if_::InterfaceFlags;
use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ScannerError {
    #[error("No active interface found")]
    NoActiveInterface,
    #[error("Gateway not found")]
    GatewayNotFound,
    #[error("Interface enumeration failed: {0}")]
    InterfaceEnumerationFailed(String),
    #[error("Invalid network configuration")]
    InvalidNetwork,
    #[error("Permission denied")]
    PermissionDenied,
    #[error("Routing information unavailable: {0}")]
    RoutingInformationUnavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterfaceState {
    Up,
    Down,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct NetworkInterface {
    pub name: String,
    pub index: Option<u32>,
    pub mac: Option<String>,
    pub ipv4: Vec<IpNet>,
    pub ipv6: Vec<IpNet>,
    pub state: InterfaceState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WirelessInfo {
    pub ssid: Option<String>,
    pub bssid: Option<String>,
    pub frequency_mhz: Option<u32>,
    pub signal_dbm: Option<i32>,
    pub link_quality: Option<u32>,
    pub tx_bitrate: Option<String>,
}

/// Parse `/proc/net/wireless` to extract link quality and signal level (dBm) for `interface_name`.
pub fn parse_proc_net_wireless(
    content: &str,
    interface_name: &str,
) -> Option<(Option<u32>, Option<i32>)> {
    for line in content.lines().skip(2) {
        let Some((iface_part, metrics_part)) = line.split_once(':') else {
            continue;
        };
        if iface_part.trim() != interface_name {
            continue;
        }
        let cols: Vec<&str> = metrics_part.split_whitespace().collect();
        // Columns after `:`: status, link, level, noise, ...
        if cols.len() >= 3 {
            let link_quality = cols[1]
                .trim_end_matches('.')
                .parse::<f32>()
                .ok()
                .map(|v| v.round().max(0.0) as u32);
            let signal_dbm = cols[2]
                .trim_end_matches('.')
                .parse::<f32>()
                .ok()
                .map(|v| v.round() as i32);
            return Some((link_quality, signal_dbm));
        }
    }
    None
}

/// Parse `iw dev <iface> link` output when `iw` is installed on the host.
pub fn parse_iw_link(output: &str) -> Option<WirelessInfo> {
    if output.contains("Not connected.") {
        return None;
    }
    let mut info = WirelessInfo {
        ssid: None,
        bssid: None,
        frequency_mhz: None,
        signal_dbm: None,
        link_quality: None,
        tx_bitrate: None,
    };
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Connected to ") {
            info.bssid = rest.split_whitespace().next().map(str::to_string);
        } else if let Some(rest) = trimmed.strip_prefix("SSID:") {
            let s = rest.trim();
            if !s.is_empty() {
                info.ssid = Some(s.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("freq:") {
            info.frequency_mhz = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| v.round() as u32);
        } else if let Some(rest) = trimmed.strip_prefix("signal:") {
            info.signal_dbm = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<i32>().ok());
        } else if let Some(rest) = trimmed.strip_prefix("tx bitrate:") {
            let br = rest.trim();
            if !br.is_empty() {
                info.tx_bitrate = Some(br.to_string());
            }
        }
    }

    if info.ssid.is_some()
        || info.bssid.is_some()
        || info.frequency_mhz.is_some()
        || info.signal_dbm.is_some()
        || info.tx_bitrate.is_some()
    {
        Some(info)
    } else {
        None
    }
}

/// Split a single `nmcli -t` terse line respecting backslash-escaped `:` (`\:`) and `\\`.
fn split_nmcli_terse_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                current.push(next);
            }
        } else if c == ':' {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    fields.push(current);
    fields
}

/// Parse `nmcli -t -f IN-USE,BSSID,SSID,FREQ,RATE dev wifi list --rescan no ifname <iface>` output.
pub fn parse_nmcli_wifi_list(output: &str) -> Option<WirelessInfo> {
    for line in output.lines() {
        let fields = split_nmcli_terse_fields(line.trim());
        if fields.len() >= 5 && fields[0] == "*" {
            let bssid = (!fields[1].is_empty()).then(|| fields[1].clone());
            let ssid = (!fields[2].is_empty() && fields[2] != "--").then(|| fields[2].clone());
            let frequency_mhz = fields[3]
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u32>().ok());
            let tx_bitrate = (!fields[4].is_empty()).then(|| fields[4].clone());
            return Some(WirelessInfo {
                ssid,
                bssid,
                frequency_mhz,
                signal_dbm: None,
                link_quality: None,
                tx_bitrate,
            });
        }
    }
    None
}

/// Best-effort read of Wi-Fi link telemetry for `interface_name` from `/proc/net/wireless`
/// (and `iw dev <iface> link` or `nmcli` when available). Returns `None` on wired/non-wireless interfaces.
pub fn get_wireless_info(interface_name: &str) -> Option<WirelessInfo> {
    let proc_metrics = fs::read_to_string("/proc/net/wireless")
        .ok()
        .and_then(|raw| parse_proc_net_wireless(&raw, interface_name));

    let iw_info = std::process::Command::new("iw")
        .args(["dev", interface_name, "link"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|txt| parse_iw_link(&txt));

    let link_details = iw_info.or_else(|| {
        proc_metrics?;
        std::process::Command::new("nmcli")
            .args([
                "-t",
                "-f",
                "IN-USE,BSSID,SSID,FREQ,RATE",
                "dev",
                "wifi",
                "list",
                "--rescan",
                "no",
                "ifname",
                interface_name,
            ])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|txt| parse_nmcli_wifi_list(&txt))
    });

    match (proc_metrics, link_details) {
        (Some((link_quality, proc_signal)), Some(mut details)) => {
            details.link_quality = link_quality;
            if details.signal_dbm.is_none() {
                details.signal_dbm = proc_signal;
            }
            Some(details)
        }
        (Some((link_quality, signal_dbm)), None) => Some(WirelessInfo {
            ssid: None,
            bssid: None,
            frequency_mhz: None,
            signal_dbm,
            link_quality,
            tx_bitrate: None,
        }),
        (None, Some(details)) => Some(details),
        (None, None) => None,
    }
}

#[derive(Debug, Clone)]
pub struct NetworkContext {
    pub interface: NetworkInterface,
    pub address: IpNet,
    pub gateway: IpAddr,
    pub network: IpNet,
}

impl NetworkContext {
    /// Returns `true` if `ip` belongs to the local scanning interface.
    pub fn is_local_ipv4(&self, ip: Ipv4Addr) -> bool {
        if let IpAddr::V4(v4) = self.address.addr() {
            if v4 == ip {
                return true;
            }
        }
        self.interface.ipv4.iter().any(|net| match net.addr() {
            IpAddr::V4(v4) => v4 == ip,
            IpAddr::V6(_) => false,
        })
    }

    /// Returns `true` if `mac` matches the local scanning interface MAC (case-insensitive).
    pub fn is_local_mac(&self, mac: &str) -> bool {
        self.interface
            .mac
            .as_deref()
            .is_some_and(|local| local.eq_ignore_ascii_case(mac))
    }

    /// Returns `true` if a correlated `Device` represents the local scanning interface itself.
    pub fn is_local_device(&self, device: &Device) -> bool {
        if device.ip_addresses.iter().any(|ip| self.is_local_ipv4(*ip)) {
            return true;
        }
        if device.mac_addresses.iter().any(|m| self.is_local_mac(m)) {
            return true;
        }
        if let Some(ip_str) = device.id.strip_prefix("ip:") {
            if let Ok(ip) = ip_str.parse::<Ipv4Addr>() {
                if self.is_local_ipv4(ip) {
                    return true;
                }
            }
        }
        if let Some(mac_str) = device.id.strip_prefix("mac:") {
            if self.is_local_mac(mac_str) {
                return true;
            }
        }
        false
    }
}

pub fn get_interfaces() -> Result<Vec<NetworkInterface>, ScannerError> {
    let addrs =
        getifaddrs().map_err(|e| ScannerError::InterfaceEnumerationFailed(e.to_string()))?;

    let mut interfaces: HashMap<String, NetworkInterface> = HashMap::new();

    for ifaddr in addrs {
        let name = ifaddr.interface_name.clone();

        let entry = interfaces.entry(name.clone()).or_insert_with(|| {
            // Read from sysfs for MAC and state and index
            let index = fs::read_to_string(format!("/sys/class/net/{}/ifindex", name))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());

            let mac = fs::read_to_string(format!("/sys/class/net/{}/address", name))
                .ok()
                .map(|s| s.trim().to_uppercase());

            let state = if ifaddr.flags.contains(InterfaceFlags::IFF_UP) {
                InterfaceState::Up
            } else {
                InterfaceState::Down
            };

            NetworkInterface {
                name: name.clone(),
                index,
                mac,
                ipv4: Vec::new(),
                ipv6: Vec::new(),
                state,
            }
        });

        if let Some(address) = ifaddr.address {
            if let Some(netmask) = ifaddr.netmask {
                if let Some(sockaddr) = address.as_sockaddr_in() {
                    let ip = IpAddr::V4(sockaddr.ip());
                    if let Some(mask) = netmask.as_sockaddr_in() {
                        let prefix = u32::from(mask.ip()).leading_ones() as u8;
                        if let Ok(net) = IpNet::new(ip, prefix) {
                            entry.ipv4.push(net);
                        }
                    }
                } else if let Some(sockaddr) = address.as_sockaddr_in6() {
                    let ip = IpAddr::V6(sockaddr.ip());
                    if let Some(mask) = netmask.as_sockaddr_in6() {
                        let segments = mask.ip().segments();
                        let mut prefix = 0;
                        for &segment in &segments {
                            prefix += segment.leading_ones() as u8;
                            if segment != 0xffff {
                                break;
                            }
                        }
                        if let Ok(net) = IpNet::new(ip, prefix) {
                            entry.ipv6.push(net);
                        }
                    }
                }
            }
        }
    }

    let mut result: Vec<NetworkInterface> = interfaces.into_values().collect();
    result.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(result)
}

pub fn parse_proc_net_route_gateway(gw: &str) -> Option<Ipv4Addr> {
    if let Ok(gw_u32) = u32::from_str_radix(gw, 16) {
        // /proc/net/route values are printed in native byte order hex
        Some(Ipv4Addr::from(gw_u32.to_ne_bytes()))
    } else {
        None
    }
}

pub fn get_default_gateway() -> Result<(String, IpAddr), ScannerError> {
    let route_file = fs::read_to_string("/proc/net/route")
        .map_err(|e| ScannerError::RoutingInformationUnavailable(e.to_string()))?;

    for line in route_file.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 3 {
            let iface = parts[0];
            let dest = parts[1];
            let gw = parts[2];

            if dest == "00000000" && gw != "00000000" {
                if let Some(gw_ip) = parse_proc_net_route_gateway(gw) {
                    return Ok((iface.to_string(), IpAddr::V4(gw_ip)));
                }
            }
        }
    }

    Err(ScannerError::GatewayNotFound)
}

pub fn get_active_network_context() -> Result<NetworkContext, ScannerError> {
    let (iface_name, gateway) = get_default_gateway()?;
    let interfaces = get_interfaces()?;

    let interface = interfaces
        .into_iter()
        .find(|i| i.name == iface_name)
        .ok_or(ScannerError::NoActiveInterface)?;

    let address = if let IpAddr::V4(_gw_v4) = gateway {
        interface
            .ipv4
            .iter()
            .find(|net| net.contains(&gateway))
            .cloned()
    } else {
        interface
            .ipv6
            .iter()
            .find(|net| net.contains(&gateway))
            .cloned()
    };

    let address = address.ok_or(ScannerError::InvalidNetwork)?;
    let network = address.trunc();

    Ok(NetworkContext {
        interface,
        address,
        gateway,
        network,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn test_cidr_network_calculation() {
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42));
        let net = IpNet::new(ip, 24).unwrap();

        assert_eq!(net.network(), IpAddr::V4(Ipv4Addr::new(192, 168, 1, 0)));
        assert_eq!(net.broadcast(), IpAddr::V4(Ipv4Addr::new(192, 168, 1, 255)));
        assert_eq!(net.prefix_len(), 24);
    }

    #[test]
    fn test_ipv4_network_calculation() {
        let ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
        let net = IpNet::new(ip, 8).unwrap();

        assert_eq!(net.network(), IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)));
        assert_eq!(
            net.broadcast(),
            IpAddr::V4(Ipv4Addr::new(10, 255, 255, 255))
        );
    }

    #[test]
    fn test_interface_model_behavior() {
        let iface = NetworkInterface {
            name: "test0".to_string(),
            index: Some(1),
            mac: Some("AA:BB:CC:DD:EE:FF".to_string()),
            ipv4: vec![IpNet::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)), 24).unwrap()],
            ipv6: vec![],
            state: InterfaceState::Up,
        };

        assert_eq!(iface.name, "test0");
        assert_eq!(iface.state, InterfaceState::Up);
        assert_eq!(iface.ipv4.len(), 1);
    }

    #[test]
    fn test_interfaces_missing_addresses() {
        let iface = NetworkInterface {
            name: "test1".to_string(),
            index: Some(2),
            mac: None,
            ipv4: vec![],
            ipv6: vec![],
            state: InterfaceState::Down,
        };
        assert!(iface.ipv4.is_empty());
        assert!(iface.mac.is_none());
    }

    #[test]
    fn test_interfaces_multiple_addresses() {
        let iface = NetworkInterface {
            name: "test2".to_string(),
            index: Some(3),
            mac: None,
            ipv4: vec![
                IpNet::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)), 24).unwrap(),
                IpNet::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)), 8).unwrap(),
            ],
            ipv6: vec![],
            state: InterfaceState::Up,
        };
        assert_eq!(iface.ipv4.len(), 2);
    }

    #[test]
    fn test_error_cases() {
        let err = ScannerError::GatewayNotFound;
        assert_eq!(err.to_string(), "Gateway not found");

        let err2 = ScannerError::InterfaceEnumerationFailed("Permission denied".to_string());
        assert_eq!(
            err2.to_string(),
            "Interface enumeration failed: Permission denied"
        );
    }

    #[test]
    fn test_parse_proc_net_route_gateway() {
        // "000011AC" -> 172.17.0.0
        let gw1 = parse_proc_net_route_gateway("000011AC");
        assert_eq!(gw1, Some(Ipv4Addr::new(172, 17, 0, 0)));

        // "0A53DA0A" -> 10.218.83.10
        let gw2 = parse_proc_net_route_gateway("0A53DA0A");
        assert_eq!(gw2, Some(Ipv4Addr::new(10, 218, 83, 10)));

        // Invalid hex
        let gw3 = parse_proc_net_route_gateway("ZZZ");
        assert_eq!(gw3, None);
    }

    #[test]
    fn test_local_host_matching_preserves_remote_ip_only_devices() {
        let addr = IpNet::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 18)), 24).unwrap();
        let ctx = NetworkContext {
            interface: NetworkInterface {
                name: "wlan0".to_string(),
                index: Some(2),
                mac: Some("90:0F:0C:1C:D0:7B".to_string()),
                ipv4: vec![addr],
                ipv6: vec![],
                state: InterfaceState::Up,
            },
            address: addr,
            gateway: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            network: addr.trunc(),
        };

        assert!(ctx.is_local_ipv4(Ipv4Addr::new(10, 0, 0, 18)));
        assert!(!ctx.is_local_ipv4(Ipv4Addr::new(10, 0, 0, 42)));
        assert!(ctx.is_local_mac("90:0f:0c:1c:d0:7b"));
        assert!(!ctx.is_local_mac("aa:bb:cc:dd:ee:ff"));

        let mut local_ip_only = Device::new(
            "ip:10.0.0.18".to_string(),
            None,
            std::time::SystemTime::now(),
        );
        local_ip_only.add_ip(Ipv4Addr::new(10, 0, 0, 18));
        assert!(ctx.is_local_device(&local_ip_only));

        let mut remote_ip_only = Device::new(
            "ip:10.0.0.42".to_string(),
            None,
            std::time::SystemTime::now(),
        );
        remote_ip_only.add_ip(Ipv4Addr::new(10, 0, 0, 42));
        assert!(!ctx.is_local_device(&remote_ip_only));

        let mut remote_mac = Device::new(
            "mac:aa:bb:cc:dd:ee:ff".to_string(),
            None,
            std::time::SystemTime::now(),
        );
        remote_mac.add_ip(Ipv4Addr::new(10, 0, 0, 1));
        remote_mac.add_mac("aa:bb:cc:dd:ee:ff".to_string());
        assert!(!ctx.is_local_device(&remote_mac));
    }

    #[test]
    fn test_parse_wireless_telemetry() {
        let proc_sample = "\
Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
wlp2s0: 0000   53.  -57.  -256        0      0      0      0 189174        0
";
        assert_eq!(
            parse_proc_net_wireless(proc_sample, "wlp2s0"),
            Some((Some(53), Some(-57)))
        );
        assert_eq!(parse_proc_net_wireless(proc_sample, "eth0"), None);

        let iw_sample = "\
Connected to 06:93:f1:67:9e:a1 (on wlp2s0)
\tSSID: Office-WiFi
\tfreq: 5180.0
\tsignal: -56 dBm
\ttx bitrate: 866.7 MBit/s VHT-MCS 9 80MHz short GI VHT-NSS 2
";
        let iw = parse_iw_link(iw_sample).unwrap();
        assert_eq!(iw.ssid.as_deref(), Some("Office-WiFi"));
        assert_eq!(iw.bssid.as_deref(), Some("06:93:f1:67:9e:a1"));
        assert_eq!(iw.frequency_mhz, Some(5180));
        assert_eq!(iw.signal_dbm, Some(-56));
        assert_eq!(
            iw.tx_bitrate.as_deref(),
            Some("866.7 MBit/s VHT-MCS 9 80MHz short GI VHT-NSS 2")
        );
        assert!(parse_iw_link("Not connected.").is_none());

        let nmcli_sample = "\
 :11\\:22\\:33\\:44\\:55\\:66:OtherNet:5180 MHz:540 Mbit/s
*:06\\:93\\:F1\\:67\\:9E\\:A1:Home\\:WiFi:2412 MHz:1170 Mbit/s
";
        let nm = parse_nmcli_wifi_list(nmcli_sample).unwrap();
        assert_eq!(nm.bssid.as_deref(), Some("06:93:F1:67:9E:A1"));
        assert_eq!(nm.ssid.as_deref(), Some("Home:WiFi"));
        assert_eq!(nm.frequency_mhz, Some(2412));
        assert_eq!(nm.tx_bitrate.as_deref(), Some("1170 Mbit/s"));
    }
}
