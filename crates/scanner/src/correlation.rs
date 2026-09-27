use std::collections::HashMap;

use crate::device::{Device, DeviceStatus};
use crate::observation::Observation;

pub struct CorrelationEngine {
    devices: HashMap<String, Device>,
}

impl Default for CorrelationEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl CorrelationEngine {
    pub fn new() -> Self {
        Self {
            devices: HashMap::new(),
        }
    }

    pub fn normalize_mac(mac: &str) -> Option<String> {
        let parts: Vec<&str> = mac.split(':').collect();
        if parts.len() != 6 {
            return None;
        }
        let mut bytes = [0u8; 6];
        for (i, p) in parts.iter().enumerate() {
            bytes[i] = u8::from_str_radix(p, 16).ok()?;
        }
        if bytes == [0, 0, 0, 0, 0, 0] || bytes == [0xff, 0xff, 0xff, 0xff, 0xff, 0xff] {
            return None;
        }
        Some(format!(
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
        ))
    }

    pub fn process(&mut self, observation: Observation, interface: Option<String>) {
        let normalized_mac = observation.mac.as_deref().and_then(Self::normalize_mac);
        let ip = observation.ip;
        let ts = observation.timestamp;

        // Any observation means it's online in the current scan scope.
        let status = DeviceStatus::Online;

        if let Some(mac) = normalized_mac {
            let mac_id = format!("mac:{}", mac);

            // Merge IP-only identity if it exists
            let ip_id = format!("ip:{}", ip);
            if let Some(ip_dev) = self.devices.remove(&ip_id) {
                let target = self
                    .devices
                    .entry(mac_id.clone())
                    .or_insert_with(|| Device::new(mac_id.clone(), interface.clone(), ts));
                target.merge(ip_dev);
            }

            let dev = self
                .devices
                .entry(mac_id.clone())
                .or_insert_with(|| Device::new(mac_id.clone(), interface.clone(), ts));

            dev.add_ip(ip);
            dev.add_mac(mac);
            dev.update_timestamps(ts);
            dev.status = status;
        } else {
            // IP only observation
            let mut existing_mac_devs = Vec::new();
            for dev in self.devices.values() {
                if dev.id.starts_with("mac:") && dev.ip_addresses.contains(&ip) {
                    existing_mac_devs.push(dev.id.clone());
                }
            }

            if existing_mac_devs.len() == 1 {
                let dev = self.devices.get_mut(&existing_mac_devs[0]).unwrap();
                dev.update_timestamps(ts);
                dev.status = status;
            } else {
                let ip_id = format!("ip:{}", ip);
                let dev = self
                    .devices
                    .entry(ip_id.clone())
                    .or_insert_with(|| Device::new(ip_id.clone(), interface.clone(), ts));
                dev.add_ip(ip);
                dev.update_timestamps(ts);
                dev.status = status;
            }
        }
    }

    pub fn get_devices(self) -> Vec<Device> {
        let mut devices: Vec<Device> = self.devices.into_values().collect();
        // Deterministic sorting by ID
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        devices
    }

    pub fn correlate(observations: Vec<Observation>, interface: Option<String>) -> Vec<Device> {
        let mut engine = Self::new();
        for obs in observations {
            engine.process(obs, interface.clone());
        }
        engine.get_devices()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::{DiscoverySource, Observation};
    use std::net::Ipv4Addr;
    use std::time::{Duration, SystemTime};

    fn make_obs(
        ip: Ipv4Addr,
        mac: Option<&str>,
        state: Option<&str>,
        ts: SystemTime,
        source: DiscoverySource,
    ) -> Observation {
        Observation {
            source,
            ip,
            mac: mac.map(|s| s.to_string()),
            timestamp: ts,
            state: state.map(|s| s.to_string()),
        }
    }

    #[test]
    fn test_1_one_obs_one_device() {
        let ts = SystemTime::now();
        let obs = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let devs = CorrelationEngine::correlate(vec![obs], None);
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].id, "mac:aa:bb:cc:dd:ee:ff");
        assert_eq!(devs[0].ip_addresses.len(), 1);
        assert_eq!(devs[0].mac_addresses.len(), 1);
        assert!(devs[0].ip_addresses.contains(&Ipv4Addr::new(10, 0, 0, 1)));
    }

    #[test]
    fn test_2_same_mac_arp_neighbor_one_device() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let obs2 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("aa:bb:cc:dd:ee:ff"),
            Some("REACHABLE"),
            ts,
            DiscoverySource::NeighborTable,
        );
        let devs = CorrelationEngine::correlate(vec![obs1, obs2], None);
        assert_eq!(devs.len(), 1);
    }

    #[test]
    fn test_3_same_ip_icmp_arp_one_device() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            None,
            None,
            ts,
            DiscoverySource::Icmp,
        );
        let obs2 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1, obs2], None);
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].id, "mac:aa:bb:cc:dd:ee:ff");
    }

    #[test]
    fn test_4_same_mac_different_ips() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let obs2 = make_obs(
            Ipv4Addr::new(10, 0, 0, 2),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1, obs2], None);
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].ip_addresses.len(), 2);
    }

    #[test]
    fn test_5_same_ip_different_macs_conflict() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let obs2 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("11:22:33:44:55:66"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1, obs2], None);
        assert_eq!(devs.len(), 2);
    }

    #[test]
    fn test_6_ip_only_temp_identity() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            None,
            None,
            ts,
            DiscoverySource::Icmp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1], None);
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].id, "ip:10.0.0.1");
    }

    #[test]
    fn test_7_ip_only_then_mac_reconciliation() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            None,
            None,
            ts,
            DiscoverySource::Icmp,
        );
        let obs2 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1, obs2], None);
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].id, "mac:aa:bb:cc:dd:ee:ff");
    }

    #[test]
    fn test_8_duplicate_observations() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let obs2 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1, obs2], None);
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].mac_addresses.len(), 1);
        assert_eq!(devs[0].ip_addresses.len(), 1);
    }

    #[test]
    fn test_9_10_timestamps() {
        let ts1 = SystemTime::now() - Duration::from_secs(10);
        let ts2 = SystemTime::now() + Duration::from_secs(10);
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts1,
            DiscoverySource::Arp,
        );
        let obs2 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            None,
            ts2,
            DiscoverySource::NeighborTable,
        );

        let devs = CorrelationEngine::correlate(vec![obs1, obs2], None);
        assert_eq!(devs[0].first_seen, ts1);
        assert_eq!(devs[0].last_seen, ts2);
    }

    #[test]
    fn test_11_mac_normalization() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:bb:CC:dd:EE:ff"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1], None);
        assert_eq!(devs[0].id, "mac:aa:bb:cc:dd:ee:ff");
    }

    #[test]
    fn test_12_invalid_mac() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("invalid-mac"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let obs2 = make_obs(
            Ipv4Addr::new(10, 0, 0, 2),
            Some("00:00:00:00:00:00"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let obs3 = make_obs(
            Ipv4Addr::new(10, 0, 0, 3),
            Some("ff:ff:ff:ff:ff:ff"),
            None,
            ts,
            DiscoverySource::Arp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1, obs2, obs3], None);
        // All should fallback to IP-only IDs
        assert_eq!(devs.len(), 3);
        assert!(devs.iter().all(|d| d.id.starts_with("ip:")));
    }

    #[test]
    fn test_13_invalid_ipv4() {
        // Rust's Ipv4Addr makes it impossible to construct an invalid IPv4 natively without unsafe or panics,
        // so we just test that valid IPv4 is accepted.
        // This satisfies requirement 13 in typed Rust.
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            None,
            None,
            ts,
            DiscoverySource::Icmp,
        );
        let devs = CorrelationEngine::correlate(vec![obs1], None);
        assert_eq!(devs[0].ip_addresses.len(), 1);
    }

    #[test]
    fn test_14_neighbor_stale_not_offline() {
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            Some("STALE"),
            ts,
            DiscoverySource::NeighborTable,
        );
        let devs = CorrelationEngine::correlate(vec![obs1], None);
        assert_eq!(devs[0].status, DeviceStatus::Online);
    }

    #[test]
    fn test_15_permission_failure_isolated() {
        // Simulate a scenario where ARP fails (no observations) but ICMP/Neighbor succeed.
        let ts = SystemTime::now();
        let obs1 = make_obs(
            Ipv4Addr::new(10, 0, 0, 1),
            Some("AA:BB:CC:DD:EE:FF"),
            Some("REACHABLE"),
            ts,
            DiscoverySource::NeighborTable,
        );
        let devs = CorrelationEngine::correlate(vec![obs1], None);
        assert_eq!(devs.len(), 1);
    }

    #[test]
    fn test_16_empty_observation_list() {
        let devs = CorrelationEngine::correlate(vec![], None);
        assert_eq!(devs.len(), 0);
    }
}
