use async_trait::async_trait;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use crate::discovery::{DiscoveryConfig, DiscoveryError, DiscoveryMethod};
use crate::interface::NetworkContext;
use crate::observation::{DiscoverySource, Observation};

/// ARP Discovery Implementation
///
/// This implementation sends standard ARP requests to the network.
///
/// Specifications:
/// - **Socket Type**: Creates a raw `AF_PACKET` socket with `SOCK_RAW`.
/// - **Privileges**: A raw packet socket requires `CAP_NET_RAW` or root privileges on Linux.
///   If privileges are missing, the method gracefully returns `DiscoveryError::PermissionDenied`.
/// - **Packet Format**: Constructs a standard 42-byte Ethernet + ARP packet:
///   - Destination MAC: Broadcast (`ff:ff:ff:ff:ff:ff`)
///   - Source MAC: Extracted from the `NetworkContext` interface.
///   - Target IP: Iterates over the `NetworkContext` IPv4 host subnet.
/// - **Validation**: Receives responses on the non-blocking socket, verifies the Ethernet type (0x0806),
///   ARP opcode (2 = Reply), and validates that the sender's IP is within the `NetworkContext` CIDR subnet.
/// - **Timeouts**: Uses a non-blocking recvfrom loop with a bounded timeout (`timeout_ms`).
pub struct ArpDiscovery;

struct RawSocket {
    fd: i32,
}

impl Drop for RawSocket {
    fn drop(&mut self) {
        if self.fd >= 0 {
            unsafe { libc::close(self.fd) };
        }
    }
}

fn build_arp_request(src_mac: &[u8; 6], src_ip: Ipv4Addr, target_ip: Ipv4Addr) -> [u8; 42] {
    let mut packet = [0u8; 42];

    // Ethernet Header
    packet[0..6].copy_from_slice(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
    packet[6..12].copy_from_slice(src_mac);
    packet[12..14].copy_from_slice(&[0x08, 0x06]);

    // ARP Packet
    packet[14..16].copy_from_slice(&[0x00, 0x01]);
    packet[16..18].copy_from_slice(&[0x08, 0x00]);
    packet[18] = 6;
    packet[19] = 4;
    packet[20..22].copy_from_slice(&[0x00, 0x01]);
    packet[22..28].copy_from_slice(src_mac);
    packet[28..32].copy_from_slice(&src_ip.octets());
    packet[32..38].copy_from_slice(&[0x00; 6]);
    packet[38..42].copy_from_slice(&target_ip.octets());

    packet
}

fn parse_mac(mac_str: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = mac_str.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut mac = [0u8; 6];
    for (i, p) in parts.iter().enumerate() {
        mac[i] = u8::from_str_radix(p, 16).ok()?;
    }
    Some(mac)
}

#[async_trait]
impl DiscoveryMethod for ArpDiscovery {
    async fn discover(
        &self,
        ctx: &NetworkContext,
        config: &DiscoveryConfig,
    ) -> Result<Vec<Observation>, DiscoveryError> {
        if !config.arp_enabled {
            return Ok(vec![]);
        }

        let src_mac_str = ctx.interface.mac.as_ref().ok_or_else(|| {
            DiscoveryError::MethodFailed("Interface has no MAC address".to_string())
        })?;
        let src_mac = parse_mac(src_mac_str).ok_or_else(|| {
            DiscoveryError::MethodFailed("Invalid MAC format on interface".to_string())
        })?;

        let src_ip = match ctx.address.addr() {
            IpAddr::V4(v4) => v4,
            IpAddr::V6(_) => return Err(DiscoveryError::UnsupportedInterface),
        };

        let fd = unsafe {
            libc::socket(
                libc::AF_PACKET,
                libc::SOCK_RAW,
                (libc::ETH_P_ARP as u16).to_be() as i32,
            )
        };
        if fd < 0 {
            return Err(DiscoveryError::PermissionDenied);
        }

        let sock = RawSocket { fd };

        let flags = unsafe { libc::fcntl(sock.fd, libc::F_GETFL) };
        unsafe { libc::fcntl(sock.fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };

        let mut addr: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
        addr.sll_family = libc::AF_PACKET as u16;
        addr.sll_protocol = (libc::ETH_P_ARP as u16).to_be();
        addr.sll_ifindex = ctx.interface.index.unwrap_or(0) as i32;

        if unsafe {
            libc::bind(
                sock.fd,
                &addr as *const _ as *const _,
                std::mem::size_of::<libc::sockaddr_ll>() as u32,
            )
        } < 0
        {
            return Err(DiscoveryError::SocketError(
                "Failed to bind AF_PACKET socket".to_string(),
            ));
        }

        // Send to all hosts
        for ip in ctx.network.hosts() {
            if let IpAddr::V4(ipv4) = ip {
                let packet = build_arp_request(&src_mac, src_ip, ipv4);
                unsafe {
                    libc::sendto(
                        sock.fd,
                        packet.as_ptr() as *const _,
                        packet.len(),
                        0,
                        &addr as *const _ as *const _,
                        std::mem::size_of::<libc::sockaddr_ll>() as u32,
                    );
                }
            }
        }

        let mut observations = Vec::new();
        let mut seen = HashSet::new();
        let start = Instant::now();
        let mut buf = [0u8; 1024];

        while start.elapsed() < Duration::from_millis(config.timeout_ms) {
            let mut src_addr: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
            let mut src_addr_len = std::mem::size_of::<libc::sockaddr_ll>() as u32;

            let res = unsafe {
                libc::recvfrom(
                    sock.fd,
                    buf.as_mut_ptr() as *mut _,
                    buf.len(),
                    0,
                    &mut src_addr as *mut _ as *mut _,
                    &mut src_addr_len,
                )
            };

            if res >= 42 {
                let ethertype = (buf[12] as u16) << 8 | buf[13] as u16;
                if ethertype == 0x0806 {
                    let opcode = (buf[20] as u16) << 8 | buf[21] as u16;
                    if opcode == 2 {
                        let sender_mac = &buf[22..28];
                        let sender_ip = Ipv4Addr::new(buf[28], buf[29], buf[30], buf[31]);

                        if ctx.network.contains(&IpAddr::V4(sender_ip))
                            && !seen.contains(&sender_ip)
                        {
                            seen.insert(sender_ip);
                            let mac_str = format!(
                                "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                                sender_mac[0],
                                sender_mac[1],
                                sender_mac[2],
                                sender_mac[3],
                                sender_mac[4],
                                sender_mac[5]
                            );

                            observations.push(Observation::new(
                                DiscoverySource::Arp,
                                sender_ip,
                                Some(mac_str),
                                Some("REACHABLE".to_string()),
                            ));
                        }
                    }
                }
            } else if res < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                } else {
                    break;
                }
            }
        }

        Ok(observations)
    }
}
