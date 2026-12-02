pub mod dhcp;
pub mod dns;
pub mod mdns;

use scanner::device::{Device, DeviceStatus};
use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::time::Duration;

const DEFAULT_MDNS_TIMEOUT: Duration = Duration::from_millis(250);

/// Run passive mDNS/DNS-SD discovery, optional local DHCP lease lookup, and bounded TCP
/// service port checks across online discovered devices, merging discovered hostnames and
/// services without altering Phase 3 device IDs.
pub async fn enrich_devices_with_discovery(mut devices: Vec<Device>) -> Vec<Device> {
    if devices.is_empty() {
        return devices;
    }

    let online_ips: Vec<Ipv4Addr> = devices
        .iter()
        .filter(|d| d.status == DeviceStatus::Online || !d.ip_addresses.is_empty())
        .flat_map(|d| d.ip_addresses.iter().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let (mdns_map, tcp_services, lease_map) = tokio::join!(
        mdns::discover_mdns_hosts(DEFAULT_MDNS_TIMEOUT),
        dns::probe_common_services(&online_ips),
        tokio::task::spawn_blocking(dhcp::read_local_dhcp_hostnames),
    );
    let lease_hosts = lease_map.unwrap_or_default();

    for dev in &mut devices {
        for ip in &dev.ip_addresses {
            if let Some(mdns_info) = mdns_map.get(ip) {
                for host in &mdns_info.hostnames {
                    dev.hostnames.insert(host.clone());
                }
                for svc in &mdns_info.services {
                    dev.services.insert(svc.clone());
                }
            }
            if let Some(svcs) = tcp_services.get(ip) {
                for svc in svcs {
                    dev.services.insert(svc.clone());
                }
            }
            if let Some(hosts) = lease_hosts.get(ip) {
                for host in hosts {
                    dev.hostnames.insert(host.clone());
                }
            }
        }
    }

    devices
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[tokio::test]
    async fn test_enrich_devices_empty_is_noop() {
        let out = enrich_devices_with_discovery(Vec::new()).await;
        assert!(out.is_empty());
    }

    #[tokio::test]
    async fn test_enrich_devices_preserves_device_identity() {
        let mut dev = Device::new(
            "mac:00:11:22:33:44:55".to_string(),
            Some("wlan0".to_string()),
            SystemTime::now(),
        );
        dev.add_ip(Ipv4Addr::new(127, 0, 0, 1));
        dev.status = DeviceStatus::Online;
        let out = enrich_devices_with_discovery(vec![dev]).await;
        assert_eq!(out[0].id, "mac:00:11:22:33:44:55");
    }
}
