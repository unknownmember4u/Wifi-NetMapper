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

#[derive(Debug, Clone)]
pub struct NetworkContext {
    pub interface: NetworkInterface,
    pub address: IpNet,
    pub gateway: IpAddr,
    pub network: IpNet,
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
}
