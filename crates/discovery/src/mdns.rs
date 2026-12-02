use scanner::device::ServiceInfo;
use std::collections::{BTreeSet, HashMap};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;
use tokio::net::UdpSocket;

const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;

#[derive(Debug, Default, Clone)]
pub struct MdnsHostInfo {
    pub hostnames: BTreeSet<String>,
    pub services: BTreeSet<ServiceInfo>,
}

/// Build a standard DNS-SD PTR query packet (`_services._dns-sd._udp.local`).
pub fn build_mdns_ptr_query(service_name: &str) -> Vec<u8> {
    let mut pkt = vec![
        0x00, 0x00, // Transaction ID = 0 for mDNS
        0x00, 0x00, // Standard query flags
        0x00, 0x01, // QDCOUNT = 1
        0x00, 0x00, // ANCOUNT = 0
        0x00, 0x00, // NSCOUNT = 0
        0x00, 0x00, // ARCOUNT = 0
    ];
    for label in service_name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0x00);
    pkt.extend_from_slice(&[0x00, 0x0C]); // QTYPE = PTR (12)
    pkt.extend_from_slice(&[0x00, 0x01]); // QCLASS = IN (1)
    pkt
}

/// Decode an RFC 1035 DNS name with compression pointer loop protection.
fn read_dns_name(packet: &[u8], start: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut next_offset = None;
    let mut jumps = 0usize;

    loop {
        let len_byte = *packet.get(pos)?;
        if len_byte == 0 {
            if next_offset.is_none() {
                next_offset = Some(pos + 1);
            }
            break;
        }

        if (len_byte & 0xC0) == 0xC0 {
            let b2 = *packet.get(pos + 1)?;
            let ptr = (((len_byte & 0x3F) as usize) << 8) | (b2 as usize);
            if next_offset.is_none() {
                next_offset = Some(pos + 2);
            }
            jumps += 1;
            if jumps > 16 || ptr >= packet.len() {
                return None;
            }
            pos = ptr;
            continue;
        }

        if (len_byte & 0xC0) != 0 {
            return None;
        }

        let label_len = len_byte as usize;
        let label_start = pos + 1;
        let label_end = label_start.checked_add(label_len)?;
        let slice = packet.get(label_start..label_end)?;
        labels.push(String::from_utf8_lossy(slice).into_owned());
        pos = label_end;
    }

    Some((labels.join("."), next_offset?))
}

/// Normalize an mDNS service type name such as `_http._tcp.local` into a concise protocol/name.
fn parse_service_name_and_proto(name: &str) -> Option<(String, String)> {
    let lower = name.trim_end_matches('.').to_ascii_lowercase();
    for proto in ["tcp", "udp"] {
        let marker = format!("._{proto}.local");
        if let Some(prefix) = lower.strip_suffix(&marker) {
            let svc = prefix
                .rsplit('.')
                .next()
                .unwrap_or(prefix)
                .trim_start_matches('_')
                .to_string();
            if !svc.is_empty() {
                return Some((proto.to_string(), svc));
            }
        }
    }
    None
}

/// Parse a raw DNS/mDNS response packet for hostnames and advertised services.
pub fn parse_mdns_response(packet: &[u8]) -> MdnsHostInfo {
    let mut info = MdnsHostInfo::default();
    if packet.len() < 12 {
        return info;
    }

    let qdcount = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let ancount = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let nscount = u16::from_be_bytes([packet[8], packet[9]]) as usize;
    let arcount = u16::from_be_bytes([packet[10], packet[11]]) as usize;

    let mut offset = 12usize;
    for _ in 0..qdcount {
        let Some((_, next)) = read_dns_name(packet, offset) else {
            return info;
        };
        if next + 4 > packet.len() {
            return info;
        }
        offset = next + 4;
    }

    let total_rr = ancount
        .saturating_add(nscount)
        .saturating_add(arcount)
        .min(64);
    for _ in 0..total_rr {
        let Some((rr_name, after_name)) = read_dns_name(packet, offset) else {
            break;
        };
        if after_name + 10 > packet.len() {
            break;
        }
        let rtype = u16::from_be_bytes([packet[after_name], packet[after_name + 1]]);
        let rdlength =
            u16::from_be_bytes([packet[after_name + 8], packet[after_name + 9]]) as usize;
        let rdata_start = after_name + 10;
        let Some(rdata_end) = rdata_start.checked_add(rdlength) else {
            break;
        };
        if rdata_end > packet.len() {
            break;
        }

        match rtype {
            // A record -> `.local` host name
            1 if rdlength == 4 => {
                let clean = rr_name.trim_end_matches('.');
                if clean.ends_with(".local") && !clean.starts_with('_') {
                    info.hostnames.insert(clean.to_string());
                }
            }
            // PTR record -> service instance or service type
            12 => {
                if let Some((target, _)) = read_dns_name(packet, rdata_start) {
                    if let Some((proto, svc)) = parse_service_name_and_proto(&target) {
                        info.services.insert(ServiceInfo {
                            protocol: proto,
                            port: 5353,
                            name: Some(svc),
                        });
                    } else if let Some((proto, svc)) = parse_service_name_and_proto(&rr_name) {
                        info.services.insert(ServiceInfo {
                            protocol: proto,
                            port: 5353,
                            name: Some(svc),
                        });
                    }
                }
            }
            // SRV record -> priority(2), weight(2), port(2), target
            33 if rdlength > 6 => {
                let port = u16::from_be_bytes([packet[rdata_start + 4], packet[rdata_start + 5]]);
                if let Some((target, _)) = read_dns_name(packet, rdata_start + 6) {
                    let clean_target = target.trim_end_matches('.');
                    if clean_target.ends_with(".local") {
                        info.hostnames.insert(clean_target.to_string());
                    }
                }
                if port > 0
                    && let Some((proto, svc)) = parse_service_name_and_proto(&rr_name)
                {
                    info.services.insert(ServiceInfo {
                        protocol: proto,
                        port,
                        name: Some(svc),
                    });
                }
            }
            _ => {}
        }

        offset = rdata_end;
    }

    info
}

/// Send bounded one-shot mDNS DNS-SD queries and collect responses per IPv4 peer.
/// Gracefully returns an empty map when multicast is unavailable.
pub async fn discover_mdns_hosts(timeout: Duration) -> HashMap<Ipv4Addr, MdnsHostInfo> {
    let mut results: HashMap<Ipv4Addr, MdnsHostInfo> = HashMap::new();
    let Ok(socket) = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).await else {
        return results;
    };

    let dest = SocketAddrV4::new(MDNS_ADDR, MDNS_PORT);
    for query_name in ["_services._dns-sd._udp.local", "_workstation._tcp.local"] {
        let pkt = build_mdns_ptr_query(query_name);
        if socket.send_to(&pkt, dest).await.is_err() {
            return results;
        }
    }

    let mut buf = [0u8; 4096];
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, socket.recv_from(&mut buf)).await {
            Ok(Ok((len, src))) => {
                if let std::net::SocketAddr::V4(v4_src) = src {
                    let parsed = parse_mdns_response(&buf[..len]);
                    if !parsed.hostnames.is_empty() || !parsed.services.is_empty() {
                        let entry = results.entry(*v4_src.ip()).or_default();
                        entry.hostnames.extend(parsed.hostnames);
                        entry.services.extend(parsed.services);
                    }
                }
            }
            _ => break,
        }
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_mdns_response_packet_and_loop_guard() {
        // Minimal valid DNS response containing 1 PTR + 1 SRV + 1 A record for printer.local
        let mut pkt = vec![
            0x00, 0x00, // ID
            0x84, 0x00, // Authoritative response
            0x00, 0x00, // QDCOUNT=0
            0x00, 0x02, // ANCOUNT=2
            0x00, 0x00, // NSCOUNT=0
            0x00, 0x00, // ARCOUNT=0
        ];
        // Answer 1: _ipp._tcp.local SRV port 631 -> printer.local
        let srv_name = b"\x04_ipp\x04_tcp\x05local\x00";
        pkt.extend_from_slice(srv_name);
        pkt.extend_from_slice(&33u16.to_be_bytes()); // SRV
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        let target = b"\x07printer\x05local\x00";
        pkt.extend_from_slice(&((6 + target.len()) as u16).to_be_bytes());
        pkt.extend_from_slice(&0u16.to_be_bytes());
        pkt.extend_from_slice(&0u16.to_be_bytes());
        pkt.extend_from_slice(&631u16.to_be_bytes());
        pkt.extend_from_slice(target);

        // Answer 2: printer.local A 192.168.1.40
        pkt.extend_from_slice(target);
        pkt.extend_from_slice(&1u16.to_be_bytes()); // A
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&4u16.to_be_bytes());
        pkt.extend_from_slice(&[192, 168, 1, 40]);

        let info = parse_mdns_response(&pkt);
        assert!(info.hostnames.contains("printer.local"));
        assert!(info.services.contains(&ServiceInfo {
            protocol: "tcp".to_string(),
            port: 631,
            name: Some("ipp".to_string()),
        }));

        // Self-referential compression pointer loop must terminate safely without panicking
        let loop_pkt = vec![
            0x00, 0x00, 0x84, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x0C,
        ];
        let loop_info = parse_mdns_response(&loop_pkt);
        assert!(loop_info.hostnames.is_empty());
    }
}
