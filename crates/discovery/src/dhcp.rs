use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::net::Ipv4Addr;

const LEASE_FILES: &[&str] = &["/var/lib/misc/dnsmasq.leases", "/tmp/dhcp.leases"];

/// Parse standard dnsmasq lease lines (`<expiry> <mac> <ip> <hostname> <client_id>`).
pub fn parse_dnsmasq_leases(content: &str) -> HashMap<Ipv4Addr, BTreeSet<String>> {
    let mut map: HashMap<Ipv4Addr, BTreeSet<String>> = HashMap::new();
    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4
            && let Ok(ip) = parts[2].parse::<Ipv4Addr>()
        {
            let host = parts[3].trim();
            if !host.is_empty() && host != "*" {
                map.entry(ip).or_default().insert(host.to_string());
            }
        }
    }
    map
}

/// Best-effort read of local DHCP lease files if present and readable.
pub fn read_local_dhcp_hostnames() -> HashMap<Ipv4Addr, BTreeSet<String>> {
    let mut combined: HashMap<Ipv4Addr, BTreeSet<String>> = HashMap::new();
    for path in LEASE_FILES {
        if let Ok(content) = fs::read_to_string(path) {
            for (ip, hosts) in parse_dnsmasq_leases(&content) {
                combined.entry(ip).or_default().extend(hosts);
            }
        }
    }
    combined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_dnsmasq_leases() {
        let sample = "\
1700000100 00:11:22:33:44:55 192.168.1.25 office-nas 01:00:11:22:33:44:55
1700000200 aa:bb:cc:dd:ee:ff 192.168.1.26 * *
";
        let parsed = parse_dnsmasq_leases(sample);
        assert!(
            parsed
                .get(&Ipv4Addr::new(192, 168, 1, 25))
                .is_some_and(|set| set.contains("office-nas"))
        );
        assert!(!parsed.contains_key(&Ipv4Addr::new(192, 168, 1, 26)));
    }
}
