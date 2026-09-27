use std::net::Ipv4Addr;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverySource {
    Arp,
    Icmp,
    NeighborTable,
}

#[derive(Debug, Clone)]
pub struct Observation {
    pub source: DiscoverySource,
    pub ip: Ipv4Addr,
    pub mac: Option<String>,
    pub timestamp: SystemTime,
    pub state: Option<String>,
}

impl Observation {
    pub fn new(
        source: DiscoverySource,
        ip: Ipv4Addr,
        mac: Option<String>,
        state: Option<String>,
    ) -> Self {
        Self {
            source,
            ip,
            mac,
            timestamp: SystemTime::now(),
            state,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_observation_creation() {
        let ip = Ipv4Addr::new(192, 168, 1, 10);
        let obs = Observation::new(
            DiscoverySource::Arp,
            ip,
            Some("AA:BB:CC:DD:EE:FF".to_string()),
            Some("REACHABLE".to_string()),
        );
        assert_eq!(obs.source, DiscoverySource::Arp);
        assert_eq!(obs.ip, ip);
        assert_eq!(obs.mac, Some("AA:BB:CC:DD:EE:FF".to_string()));
        assert_eq!(obs.state, Some("REACHABLE".to_string()));
    }

    #[test]
    fn test_discovery_source_equality() {
        assert_eq!(DiscoverySource::Arp, DiscoverySource::Arp);
        assert_ne!(DiscoverySource::Arp, DiscoverySource::Icmp);
    }
}
