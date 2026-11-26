use async_trait::async_trait;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use crate::discovery::{DiscoveryConfig, DiscoveryError, DiscoveryMethod};
use crate::interface::NetworkContext;
use crate::observation::{DiscoverySource, Observation};

/// ICMP Discovery Implementation
///
/// This implementation sends standard ICMP Echo Requests (Type 8) to the network.
///
/// Specifications:
/// - **Socket Type**: Attempts to create a DGRAM socket with `IPPROTO_ICMP`. If that fails (e.g.
///   due to missing `ping_group_range` configuration), it falls back to a RAW socket with `IPPROTO_ICMP`.
/// - **Privileges**: A RAW socket requires `CAP_NET_RAW` or root privileges on Linux. A DGRAM socket
///   can work without root if the system is configured to allow it.
/// - **Packet Format**: The payload constructed is a raw ICMP header (8 bytes):
///   - Type: 8 (Echo Request)
///   - Code: 0
///   - Checksum: Computed over the ICMP header using standard ones' complement sum.
///   - Identifier & Sequence: Arbitrary values (0x1234, 0x0001).
/// - **Validation**: Receives responses and validates that the source IP is within the `NetworkContext` CIDR subnet.
/// - **Timeouts**: Uses a non-blocking recv_from loop with a bounded timeout (`timeout_ms`).
pub struct IcmpDiscovery;

fn create_icmp_socket() -> std::io::Result<Socket> {
    match Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4)) {
        Ok(s) => Ok(s),
        Err(_) => Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4)),
    }
}

fn compute_checksum(buffer: &[u8]) -> u16 {
    let mut sum = 0u32;
    for chunk in buffer.chunks(2) {
        let word = if chunk.len() == 2 {
            ((chunk[0] as u16) << 8) | (chunk[1] as u16)
        } else {
            (chunk[0] as u16) << 8
        };
        sum = sum.wrapping_add(word as u32);
    }
    while (sum >> 16) > 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

#[async_trait]
impl DiscoveryMethod for IcmpDiscovery {
    async fn discover(
        &self,
        ctx: &NetworkContext,
        config: &DiscoveryConfig,
    ) -> Result<Vec<Observation>, DiscoveryError> {
        if !config.icmp_enabled {
            return Ok(vec![]);
        }

        let socket = create_icmp_socket().map_err(|_| DiscoveryError::PermissionDenied)?;

        socket
            .set_nonblocking(true)
            .map_err(|e| DiscoveryError::SocketError(e.to_string()))?;

        // Build ICMP packet
        let mut packet = [0u8; 8];
        packet[0] = 8; // Echo Request
        packet[1] = 0; // Code
        packet[4] = 0x12; // ID
        packet[5] = 0x34; // ID
        packet[6] = 0x00; // Seq
        packet[7] = 0x01; // Seq

        let checksum = compute_checksum(&packet);
        packet[2] = (checksum >> 8) as u8;
        packet[3] = (checksum & 0xFF) as u8;

        // Send to all remote hosts on the subnet (skip local interface IPv4 addresses)
        for ip in ctx.network.hosts() {
            if let IpAddr::V4(ipv4) = ip {
                if ctx.is_local_ipv4(ipv4) {
                    continue;
                }
                let addr = SocketAddr::new(IpAddr::V4(ipv4), 0);
                let _ = socket.send_to(&packet, &addr.into());
            }
        }

        let mut observations = Vec::new();
        let mut seen = HashSet::new();
        let start = Instant::now();
        let mut buf = [core::mem::MaybeUninit::uninit(); 1024];

        while start.elapsed() < Duration::from_millis(config.timeout_ms) {
            match socket.recv_from(&mut buf) {
                Ok((_size, addr)) => {
                    if let Some(socket_addr) = addr.as_socket() {
                        if let IpAddr::V4(ip) = socket_addr.ip() {
                            if ctx.network.contains(&IpAddr::V4(ip))
                                && !ctx.is_local_ipv4(ip)
                                && !seen.contains(&ip)
                            {
                                seen.insert(ip);
                                observations.push(Observation::new(
                                    DiscoverySource::Icmp,
                                    ip,
                                    None,
                                    Some("REACHABLE".to_string()),
                                ));
                            }
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(_) => break,
            }
        }

        Ok(observations)
    }
}
