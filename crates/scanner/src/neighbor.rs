use async_trait::async_trait;
use futures::stream::StreamExt;
use netlink_packet_route::neighbour::NeighbourAttribute;
use rtnetlink::new_connection;
use std::net::IpAddr;

use crate::discovery::{DiscoveryConfig, DiscoveryError, DiscoveryMethod};
use crate::interface::NetworkContext;
use crate::observation::{DiscoverySource, Observation};

pub struct NeighborDiscovery;

fn nud_state_to_string(state: u16) -> String {
    let mut states = Vec::new();
    if state & 0x01 != 0 {
        states.push("INCOMPLETE");
    }
    if state & 0x02 != 0 {
        states.push("REACHABLE");
    }
    if state & 0x04 != 0 {
        states.push("STALE");
    }
    if state & 0x08 != 0 {
        states.push("DELAY");
    }
    if state & 0x10 != 0 {
        states.push("PROBE");
    }
    if state & 0x20 != 0 {
        states.push("FAILED");
    }
    if state & 0x40 != 0 {
        states.push("NOARP");
    }
    if state & 0x80 != 0 {
        states.push("PERMANENT");
    }

    if states.is_empty() {
        "NONE".to_string()
    } else {
        states.join("|")
    }
}

#[async_trait]
impl DiscoveryMethod for NeighborDiscovery {
    async fn discover(
        &self,
        ctx: &NetworkContext,
        config: &DiscoveryConfig,
    ) -> Result<Vec<Observation>, DiscoveryError> {
        if !config.neighbor_enabled {
            return Ok(vec![]);
        }

        let (connection, handle, _) = new_connection().map_err(|e| {
            DiscoveryError::SocketError(format!("Failed to connect to netlink: {}", e))
        })?;

        tokio::spawn(connection);

        let mut observations = Vec::new();

        let mut neighbors = handle.neighbours().get().execute();

        while let Some(msg) = neighbors.next().await {
            if let Ok(neigh) = msg {
                if neigh.header.ifindex == ctx.interface.index.unwrap_or(0) {
                    let mut ip = None;
                    let mut mac = None;

                    for nla in neigh.attributes {
                        match nla {
                            NeighbourAttribute::Destination(
                                netlink_packet_route::neighbour::NeighbourAddress::Inet(ipv4),
                            ) => {
                                ip = Some(ipv4);
                            }
                            NeighbourAttribute::Destination(_) => {}
                            NeighbourAttribute::LinkLayerAddress(mac_bytes)
                                if mac_bytes.len() == 6 =>
                            {
                                mac = Some(format!(
                                    "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                                    mac_bytes[0],
                                    mac_bytes[1],
                                    mac_bytes[2],
                                    mac_bytes[3],
                                    mac_bytes[4],
                                    mac_bytes[5]
                                ));
                            }
                            NeighbourAttribute::LinkLayerAddress(_) => {}
                            _ => {}
                        }
                    }

                    if let Some(ip) = ip {
                        if ctx.network.contains(&IpAddr::V4(ip)) {
                            let state_u16 = u16::from(neigh.header.state);
                            // Do not report FAILED, INCOMPLETE, NOARP, or NONE as online observations
                            if state_u16 & 0x20 != 0
                                || state_u16 & 0x01 != 0
                                || state_u16 & 0x40 != 0
                                || state_u16 == 0
                            {
                                continue;
                            }

                            let state = nud_state_to_string(state_u16);
                            observations.push(Observation::new(
                                DiscoverySource::NeighborTable,
                                ip,
                                mac,
                                Some(state),
                            ));
                        }
                    }
                }
            }
        }

        Ok(observations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nud_state_to_string() {
        assert_eq!(nud_state_to_string(0x02), "REACHABLE");
        assert_eq!(nud_state_to_string(0x04), "STALE");
        assert_eq!(nud_state_to_string(0x02 | 0x08), "REACHABLE|DELAY");
        assert_eq!(nud_state_to_string(0), "NONE");
    }
}
