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
        let local_iface_ip = context.and_then(|ctx| match ctx.address.addr() {
            IpAddr::V4(v4) => Some(v4),
            _ => None,
        });
        let subnet = context.map(|ctx| ctx.network);

        // 2. Identify which device (if any) represents the local interface or gateway
        let mut local_node_id: Option<String> = None;
        let mut gateway_node_id: Option<String> = None;

        // Check if any discovered device matches the gateway IP
        if let Some(gw_ip) = gateway_ipv4 {
            for dev in devices {
                if dev.ip_addresses.contains(&gw_ip) {
                    gateway_node_id = Some(dev.id.clone());
                    break;
                }
            }
        }

        // Check if any discovered device matches the local host interface MAC or IP
        if let Some(ref mac) = local_iface_mac {
            let normalized_mac = mac.to_uppercase();
            for dev in devices {
                if dev.mac_addresses.contains(&normalized_mac)
                    || dev.mac_addresses.contains(mac)
                    || dev
                        .id
                        .eq_ignore_ascii_case(&format!("mac:{normalized_mac}"))
                {
                    local_node_id = Some(dev.id.clone());
                    break;
                }
            }
        }
        if local_node_id.is_none()
            && let Some(ip) = local_iface_ip
        {
            for dev in devices {
                if dev.ip_addresses.contains(&ip) {
                    local_node_id = Some(dev.id.clone());
                    break;
                }
            }
        }

        // If local interface wasn't in devices list, create a dedicated node if context exists
        if local_node_id.is_none()
            && let Some(ref iface_name) = local_iface_name
        {
            let iface_id = format!("interface:{iface_name}");
            let mut node = TopologyNode::new(iface_id.clone(), NodeKind::LocalInterface);
            if let Some(ip) = local_iface_ip {
                node.ip_addresses.insert(ip);
            }
            if let Some(ref mac) = local_iface_mac {
                node.mac_addresses.insert(mac.clone());
            }
            node.interface = Some(iface_name.clone());
            graph.add_node(node)?;
            local_node_id = Some(iface_id);
        }

        // 3. Populate device nodes (deduplicating by device ID)
        for dev in devices {
            let is_gateway = gateway_node_id.as_deref() == Some(&dev.id);
            let is_local = local_node_id.as_deref() == Some(&dev.id);

            let kind = if is_gateway {
                NodeKind::Gateway
            } else if is_local {
                NodeKind::LocalInterface
            } else {
                NodeKind::Device
            };

            let mut node = TopologyNode::new(dev.id.clone(), kind);
            node.ip_addresses = dev.ip_addresses.clone();
            node.mac_addresses = dev.mac_addresses.clone();
            node.hostnames = dev.hostnames.clone();
            node.vendor = dev.vendor.clone();
            node.interface = dev.interface.clone().or_else(|| local_iface_name.clone());

            // If node already exists (e.g. duplicate inputs), merge attributes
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

        // 4. Edges construction
        let mut new_edges = Vec::new();

        // A. Observed: LocalInterface -> Gateway (DefaultGateway)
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

        // B. Observed: LocalInterface -> Discovered Device (BroadcastDomain)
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
                        "l2_broadcast_domain",
                        format!("Device observed reachable on interface {iface_name}"),
                    )];
                    let edge = TopologyEdge::new(
                        local_id.clone(),
                        node_id.clone(),
                        EdgeType::BroadcastDomain,
                        RelationKind::Observed,
                        Confidence::confirmed(),
                        evidence,
                    );
                    new_edges.push(edge);
                }
            }
        }

        // C. Inferred: Device -> Gateway (RoutesViaGateway)
        // Subnet devices route outbound traffic through the default gateway
        if let (Some(gw_id), Some(gw_ip), Some(subnet_net)) =
            (gateway_node_id.as_ref(), gateway_ipv4, subnet)
        {
            for (node_id, node) in &graph.nodes {
                if node_id == gw_id || local_node_id.as_deref() == Some(node_id) {
                    continue;
                }

                let matching_ips: Vec<String> = node
                    .ip_addresses
                    .iter()
                    .filter(|ip| match subnet_net {
                        ipnet::IpNet::V4(v4_net) => v4_net.contains(*ip),
                        _ => false,
                    })
                    .map(|ip| ip.to_string())
                    .collect();

                if !matching_ips.is_empty() {
                    let evidence = vec![EdgeEvidence::new(
                        "subnet_gateway_inference",
                        format!(
                            "Device IP(s) [{}] reside in subnet {} where default gateway is {}",
                            matching_ips.join(", "),
                            subnet_net,
                            gw_ip
                        ),
                    )];

                    let edge = TopologyEdge::new(
                        node_id.clone(),
                        gw_id.clone(),
                        EdgeType::RoutesViaGateway,
                        RelationKind::Inferred,
                        Confidence::new(0.80)?,
                        evidence,
                    );
                    new_edges.push(edge);
                }
            }
        }

        for edge in new_edges {
            if !graph.edges.contains_key(&edge.id) {
                graph.add_edge(edge)?;
            }
        }

        // 5. Final graph validation
        graph.validate()?;

        Ok(graph)
    }
}
