use crate::error::TopologyResult;
use crate::graph::{
    Confidence, EdgeEvidence, EdgeType, NodeKind, RelationKind, TopologyEdge, TopologyGraph,
    TopologyNode,
};
use scanner::device::Device;
use scanner::interface::NetworkContext;
use std::net::IpAddr;

/// Engine for constructing a deterministic, validated topology graph.
pub struct TopologyEngine;

impl Default for TopologyEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TopologyEngine {
    pub fn new() -> Self {
        Self
    }

    /// Build a deterministic topology graph from optional network context and correlated devices.
    pub fn build(
        &self,
        context: Option<&NetworkContext>,
        devices: &[Device],
    ) -> TopologyResult<TopologyGraph> {
        let mut graph = TopologyGraph::new();

        // 1. Context extraction
        let gateway_ipv4 = context.and_then(|ctx| match ctx.gateway {
            IpAddr::V4(v4) => Some(v4),
            _ => None,
        });

        let local_iface_name = context.map(|ctx| ctx.interface.name.clone());
        let local_iface_mac = context.and_then(|ctx| ctx.interface.mac.clone());
        let mut local_iface_ips = std::collections::BTreeSet::new();
        if let Some(ctx) = context {
            if let IpAddr::V4(v4) = ctx.address.addr() {
                local_iface_ips.insert(v4);
            }
            for net in &ctx.interface.ipv4 {
                if let IpAddr::V4(v4) = net.addr() {
                    local_iface_ips.insert(v4);
                }
            }
        }

        // 2. Identify which device (if any) represents the gateway.
        // We reuse its authoritative Phase 3 device ID and create only one gateway node.
        let mut gateway_node_id: Option<String> = None;
        if let Some(gw_ip) = gateway_ipv4 {
            for dev in devices {
                if dev.ip_addresses.contains(&gw_ip) {
                    gateway_node_id = Some(dev.id.clone());
                    break;
                }
            }
        }

        // 3. Local interface node: kept strictly distinct from the gateway device.
        let mut local_node_id: Option<String> = None;
        if let Some(ref iface_name) = local_iface_name {
            let iface_id = format!("interface:{iface_name}");
            let mut node = TopologyNode::new(iface_id.clone(), NodeKind::LocalInterface);
            node.ip_addresses = local_iface_ips.clone();
            if let Some(ref mac) = local_iface_mac {
                node.mac_addresses.insert(mac.clone());
            }
            node.interface = Some(iface_name.clone());
            graph.add_node(node)?;
            local_node_id = Some(iface_id);
        }

        // 4. Populate discovered devices (deduplicating by device ID)
        for dev in devices {
            let is_gateway = gateway_node_id.as_deref() == Some(&dev.id);

            // Check if this device observation corresponds to the local scanning interface/host.
            // A device represents the local interface if:
            // - It matches the gateway node ID (in which case it is the gateway, not local interface),
            // - Otherwise, any of its IPs match the local interface IPv4 addresses, or its MAC
            //   matches the local interface MAC.
            let is_local = if is_gateway {
                false
            } else if let Some(ref local_id) = local_node_id {
                if dev.id == *local_id {
                    true
                } else {
                    let matches_ip = dev
                        .ip_addresses
                        .iter()
                        .any(|ip| local_iface_ips.contains(ip));
                    let matches_mac = local_iface_mac.as_ref().is_some_and(|l_mac| {
                        dev.mac_addresses
                            .iter()
                            .any(|m| m.eq_ignore_ascii_case(l_mac))
                            || dev.id.eq_ignore_ascii_case(&format!("mac:{l_mac}"))
                    });
                    matches_ip || matches_mac
                }
            } else {
                false
            };

            // If the observation represents the local scanning interface, merge its discovered
            // metadata (e.g. hostnames, additional addresses, vendor) directly into the
            // LocalInterface node instead of manufacturing a separate remote-device node.
            if is_local {
                if let Some(ref local_id) = local_node_id
                    && let Some(local_node) = graph.nodes.get_mut(local_id)
                {
                    local_node
                        .ip_addresses
                        .extend(dev.ip_addresses.iter().cloned());
                    local_node
                        .mac_addresses
                        .extend(dev.mac_addresses.iter().cloned());
                    local_node.hostnames.extend(dev.hostnames.iter().cloned());
                    if local_node.vendor.is_none() {
                        local_node.vendor = dev.vendor.clone();
                    }
                }
                continue;
            }

            // Local interface is kept distinct from gateway device.
            // If the device is the gateway, mark as NodeKind::Gateway.
            // Otherwise, it is NodeKind::Device.
            let kind = if is_gateway {
                NodeKind::Gateway
            } else {
                NodeKind::Device
            };

            let mut node = TopologyNode::new(dev.id.clone(), kind);
            node.ip_addresses = dev.ip_addresses.clone();
            node.mac_addresses = dev.mac_addresses.clone();
            node.hostnames = dev.hostnames.clone();
            node.vendor = dev.vendor.clone();
            node.interface = dev.interface.clone().or_else(|| local_iface_name.clone());

            // If node already exists (e.g. duplicate inputs with same ID), merge attributes
            if let Some(existing) = graph.nodes.get_mut(&node.id) {
                existing.ip_addresses.extend(node.ip_addresses);
                existing.mac_addresses.extend(node.mac_addresses);
                existing.hostnames.extend(node.hostnames);
                if existing.vendor.is_none() {
                    existing.vendor = node.vendor;
                }
                if existing.kind == NodeKind::Device && kind != NodeKind::Device {
                    existing.kind = kind;
                }
            } else {
                graph.add_node(node)?;
            }
        }

        // 5. Edges construction
        let mut new_edges = Vec::new();

        // A. Observed: LocalInterface -> Gateway (DefaultGateway)
        // Justified by: Active OS kernel routing table default route.
        if let (Some(local_id), Some(gw_id), Some(gw_ip), Some(iface_name)) = (
            local_node_id.as_ref(),
            gateway_node_id.as_ref(),
            gateway_ipv4,
            local_iface_name.as_ref(),
        ) && local_id != gw_id
        {
            let evidence = vec![EdgeEvidence::new(
                "kernel_routing_table",
                format!("Active IPv4 default route via {gw_ip} on dev {iface_name}"),
            )];
            let edge = TopologyEdge::new(
                local_id.clone(),
                gw_id.clone(),
                EdgeType::DefaultGateway,
                RelationKind::Observed,
                Confidence::confirmed(),
                evidence,
            );
            new_edges.push(edge);
        }

        // B. Observed: LocalInterface -> Discovered Device (L2Reachability)
        // Justified by: Direct link-layer ARP/neighbor reply received on this interface.
        // Caveat: Represents observed IP/MAC reachability on the local L2 broadcast domain,
        // NOT physical cabling, switch-port wiring, or direct device-to-device links.
        if let (Some(local_id), Some(iface_name)) =
            (local_node_id.as_ref(), local_iface_name.as_ref())
        {
            for (node_id, node) in &graph.nodes {
                if node_id == local_id {
                    continue;
                }
                let on_interface = node
                    .interface
                    .as_deref()
                    .map(|i| i == iface_name)
                    .unwrap_or(true);

                if on_interface {
                    let evidence = vec![EdgeEvidence::new(
                        "l2_reachability",
                        format!(
                            "Device observed reachable on interface {iface_name} via link-layer probe (ARP/neighbor resolution)"
                        ),
                    )];
                    let edge = TopologyEdge::new(
                        local_id.clone(),
                        node_id.clone(),
                        EdgeType::L2Reachability,
                        RelationKind::Observed,
                        Confidence::confirmed(),
                        evidence,
                    );
                    new_edges.push(edge);
                }
            }
        }

        // Note: No device-to-gateway links are inferred from subnet membership.
        // Shared subnet membership does not establish forwarding topology or direct links.

        for edge in new_edges {
            if !graph.edges.contains_key(&edge.id) {
                graph.add_edge(edge)?;
            }
        }

        // 6. Final graph validation
        graph.validate()?;

        Ok(graph)
    }
}
