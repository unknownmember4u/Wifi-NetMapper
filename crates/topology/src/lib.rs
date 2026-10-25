mod error;
mod graph;
mod inference;

pub use error::{TopologyError, TopologyResult};
pub use graph::{
    Confidence, ConfidenceLevel, EdgeEvidence, EdgeType, NodeKind, RelationKind, TopologyEdge,
    TopologyGraph, TopologyNode,
};
pub use inference::TopologyEngine;

#[cfg(test)]
mod tests {
    use super::*;
    use ipnet::IpNet;
    use scanner::device::Device;
    use scanner::interface::{InterfaceState, NetworkContext, NetworkInterface};
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::SystemTime;

    fn mock_context(
        iface_name: &str,
        iface_mac: &str,
        iface_ip: Ipv4Addr,
        gateway_ip: Ipv4Addr,
        prefix_len: u8,
    ) -> NetworkContext {
        let net = IpNet::new(IpAddr::V4(iface_ip), prefix_len).unwrap();
        let subnet = IpNet::new(net.network(), prefix_len).unwrap();

        NetworkContext {
            interface: NetworkInterface {
                name: iface_name.to_string(),
                index: Some(2),
                mac: Some(iface_mac.to_string()),
                ipv4: vec![net],
                ipv6: Vec::new(),
                state: InterfaceState::Up,
            },
            address: net,
            gateway: IpAddr::V4(gateway_ip),
            network: subnet,
        }
    }

    fn make_test_device(id: &str, ip: Option<Ipv4Addr>, mac: Option<&str>) -> Device {
        let mut dev = Device::new(id.to_string(), None, SystemTime::now());
        if let Some(i) = ip {
            dev.add_ip(i);
        }
        if let Some(m) = mac {
            dev.add_mac(m.to_string());
        }
        dev
    }

    // 1. Empty graph
    #[test]
    fn test_01_empty_graph() {
        let engine = TopologyEngine::new();
        let graph = engine.build(None, &[]).unwrap();
        assert!(graph.nodes.is_empty());
        assert!(graph.edges.is_empty());
        assert!(graph.validate().is_ok());
    }

    // 2. Context only, no discovered devices
    #[test]
    fn test_02_context_only_no_devices() {
        let ctx = mock_context(
            "wlan0",
            "90:0F:0C:1C:D0:7B",
            Ipv4Addr::new(10, 0, 0, 10),
            Ipv4Addr::new(10, 0, 0, 1),
            24,
        );
        let engine = TopologyEngine::new();
        let graph = engine.build(Some(&ctx), &[]).unwrap();

        // Local interface node created
        assert_eq!(graph.nodes.len(), 1);
        let iface_node = graph.nodes.get("interface:wlan0").unwrap();
        assert_eq!(iface_node.kind, NodeKind::LocalInterface);
        assert!(
            iface_node
                .ip_addresses
                .contains(&Ipv4Addr::new(10, 0, 0, 10))
        );
        assert!(iface_node.mac_addresses.contains("90:0F:0C:1C:D0:7B"));

        // No gateway node manufactured because gateway was not discovered in devices
        assert_eq!(graph.edges.len(), 0);
        assert!(graph.validate().is_ok());
    }

    // 3. Single device without context
    #[test]
    fn test_03_single_device_without_context() {
        let dev = make_test_device(
            "mac:00:11:22:33:44:55",
            Some(Ipv4Addr::new(192, 168, 1, 50)),
            Some("00:11:22:33:44:55"),
        );
        let engine = TopologyEngine::new();
        let graph = engine.build(None, &[dev]).unwrap();

        assert_eq!(graph.nodes.len(), 1);
        let node = graph.nodes.get("mac:00:11:22:33:44:55").unwrap();
        assert_eq!(node.kind, NodeKind::Device);
        assert_eq!(graph.edges.len(), 0);
        assert!(graph.validate().is_ok());
    }

    // 4. Gateway relationship confirmed by routing context
    #[test]
    fn test_04_gateway_relationship_confirmed() {
        let ctx = mock_context(
            "wlan0",
            "AA:BB:CC:11:22:33",
            Ipv4Addr::new(10, 0, 0, 50),
            Ipv4Addr::new(10, 0, 0, 1),
            24,
        );
        let gw_dev = make_test_device(
            "mac:00:11:22:AA:BB:CC",
            Some(Ipv4Addr::new(10, 0, 0, 1)),
            Some("00:11:22:AA:BB:CC"),
        );

        let engine = TopologyEngine::new();
        let graph = engine.build(Some(&ctx), &[gw_dev]).unwrap();

        // Should have 2 nodes: local interface and gateway
        assert_eq!(graph.nodes.len(), 2);
        let gw_node = graph.nodes.get("mac:00:11:22:AA:BB:CC").unwrap();
        assert_eq!(gw_node.kind, NodeKind::Gateway);

        // Edges:
        // 1. Observed DefaultGateway edge from interface:wlan0 to gateway
        // 2. Observed L2Reachability edge from interface:wlan0 to gateway
        let default_gw_edge = graph
            .edges
            .get("interface:wlan0->mac:00:11:22:aa:bb:cc:defaultgateway")
            .unwrap();
        assert_eq!(default_gw_edge.edge_type, EdgeType::DefaultGateway);
        assert_eq!(default_gw_edge.relation, RelationKind::Observed);
        assert_eq!(
            default_gw_edge.confidence.level(),
            ConfidenceLevel::Confirmed
        );
        assert_eq!(default_gw_edge.confidence.value(), 1.0);
        assert_eq!(default_gw_edge.evidence[0].source, "kernel_routing_table");

        let l2_edge = graph
            .edges
            .get("interface:wlan0->mac:00:11:22:aa:bb:cc:l2reachability")
            .unwrap();
        assert_eq!(l2_edge.edge_type, EdgeType::L2Reachability);
        assert_eq!(l2_edge.relation, RelationKind::Observed);
        assert_eq!(l2_edge.confidence.value(), 1.0);
        assert_eq!(l2_edge.evidence[0].source, "l2_reachability");

        assert!(graph.validate().is_ok());
    }

    // 5. Shared subnet membership does NOT create device-to-gateway links
    #[test]
    fn test_05_shared_subnet_does_not_create_gateway_edge() {
        let ctx = mock_context(
            "wlan0",
            "AA:BB:CC:11:22:33",
            Ipv4Addr::new(10, 0, 0, 50),
            Ipv4Addr::new(10, 0, 0, 1),
            24,
        );
        let gw_dev = make_test_device(
            "mac:00:11:22:00:00:01",
            Some(Ipv4Addr::new(10, 0, 0, 1)),
            Some("00:11:22:00:00:01"),
        );
        let client_dev = make_test_device(
            "mac:00:11:22:00:00:99",
            Some(Ipv4Addr::new(10, 0, 0, 99)),
            Some("00:11:22:00:00:99"),
        );

        let engine = TopologyEngine::new();
        let graph = engine.build(Some(&ctx), &[gw_dev, client_dev]).unwrap();

        assert_eq!(graph.nodes.len(), 3);
        let client_node = graph.nodes.get("mac:00:11:22:00:00:99").unwrap();
        assert_eq!(client_node.kind, NodeKind::Device);

        // Crucial test requirement: No device-to-gateway edge inferred from subnet sharing!
        for (edge_id, edge) in &graph.edges {
            assert!(
                !(edge.source == "mac:00:11:22:00:00:99" && edge.target == "mac:00:11:22:00:00:01"),
                "Device in same subnet must not receive an edge to gateway: found {edge_id}"
            );
        }

        // Client only has L2Reachability from local interface
        let client_edge = graph
            .edges
            .get("interface:wlan0->mac:00:11:22:00:00:99:l2reachability")
            .unwrap();
        assert_eq!(client_edge.edge_type, EdgeType::L2Reachability);
        assert_eq!(client_edge.relation, RelationKind::Observed);
        assert_eq!(client_edge.confidence.value(), 1.0);
        assert_eq!(client_edge.evidence[0].source, "l2_reachability");

        assert!(graph.validate().is_ok());
    }

    // 6. Insufficient evidence: device outside subnet or no IP preserves uncertainty
    #[test]
    fn test_06_insufficient_evidence_preserves_uncertainty() {
        let ctx = mock_context(
            "wlan0",
            "AA:BB:CC:11:22:33",
            Ipv4Addr::new(10, 0, 0, 50),
            Ipv4Addr::new(10, 0, 0, 1),
            24,
        );
        let gw_dev = make_test_device(
            "mac:00:11:22:00:00:01",
            Some(Ipv4Addr::new(10, 0, 0, 1)),
            Some("00:11:22:00:00:01"),
        );
        let foreign_dev = make_test_device(
            "mac:00:11:22:00:00:EE",
            Some(Ipv4Addr::new(192, 168, 99, 10)),
            Some("00:11:22:00:00:EE"),
        );
        let no_ip_dev = make_test_device("mac:00:11:22:00:00:FF", None, Some("00:11:22:00:00:FF"));

        let engine = TopologyEngine::new();
        let graph = engine
            .build(Some(&ctx), &[gw_dev, foreign_dev, no_ip_dev])
            .unwrap();

        // No manufactured device-to-gateway edges exist
        for (edge_id, edge) in &graph.edges {
            assert!(
                edge.target != "mac:00:11:22:00:00:01" || edge.source == "interface:wlan0",
                "Only local interface can have DefaultGateway to gateway, found {edge_id}"
            );
        }

        assert!(graph.validate().is_ok());
    }

    // 7. Duplicate observations & deduplication
    #[test]
    fn test_07_duplicate_observations_deduplicated() {
        let ctx = mock_context(
            "wlan0",
            "AA:BB:CC:11:22:33",
            Ipv4Addr::new(10, 0, 0, 50),
            Ipv4Addr::new(10, 0, 0, 1),
            24,
        );
        let mut d1 = make_test_device(
            "mac:00:11:22:33:44:01",
            Some(Ipv4Addr::new(10, 0, 0, 100)),
            Some("00:11:22:33:44:01"),
        );
        d1.hostnames.insert("host-a.local".to_string());

        let mut d2 = make_test_device(
            "mac:00:11:22:33:44:01",
            Some(Ipv4Addr::new(10, 0, 0, 101)),
            Some("00:11:22:33:44:01"),
        );
        d2.hostnames.insert("host-b.local".to_string());

        let engine = TopologyEngine::new();
        // Pass the same device ID twice with complementary data
        let graph = engine.build(Some(&ctx), &[d1, d2]).unwrap();

        // Only 1 node for mac:00:11:22:33:44:01 (+ 1 local interface node)
        assert_eq!(graph.nodes.len(), 2);
        let node = graph.nodes.get("mac:00:11:22:33:44:01").unwrap();
        assert_eq!(node.ip_addresses.len(), 2);
        assert_eq!(node.hostnames.len(), 2);
        assert!(graph.validate().is_ok());
    }

    // 8. Deterministic output regardless of input permutation
    #[test]
    fn test_08_deterministic_output() {
        let ctx = mock_context(
            "eth0",
            "11:22:33:44:55:66",
            Ipv4Addr::new(192, 168, 1, 2),
            Ipv4Addr::new(192, 168, 1, 1),
            24,
        );
        let dev1 = make_test_device("mac:01", Some(Ipv4Addr::new(192, 168, 1, 1)), Some("01"));
        let dev2 = make_test_device("mac:02", Some(Ipv4Addr::new(192, 168, 1, 20)), Some("02"));
        let dev3 = make_test_device("mac:03", Some(Ipv4Addr::new(192, 168, 1, 30)), Some("03"));

        let engine = TopologyEngine::new();

        let graph_order_a = engine
            .build(Some(&ctx), &[dev1.clone(), dev2.clone(), dev3.clone()])
            .unwrap();
        let graph_order_b = engine.build(Some(&ctx), &[dev3, dev1, dev2]).unwrap();

        let json_a = serde_json::to_string(&graph_order_a).unwrap();
        let json_b = serde_json::to_string(&graph_order_b).unwrap();
        assert_eq!(json_a, json_b, "Graph serialization must be deterministic");
    }

    // 9. Validation detects dangling edges
    #[test]
    fn test_09_validation_dangling_edge() {
        let mut graph = TopologyGraph::new();
        graph
            .add_node(TopologyNode::new("node:1", NodeKind::Device))
            .unwrap();

        // Add edge pointing to non-existent node:2
        let edge = TopologyEdge::new(
            "node:1",
            "node:2",
            EdgeType::L2Reachability,
            RelationKind::Observed,
            Confidence::confirmed(),
            vec![],
        );
        graph.add_edge(edge).unwrap();

        let err = graph.validate();
        assert_eq!(
            err,
            Err(TopologyError::DanglingEdge {
                edge_id: "node:1->node:2:l2reachability".to_string(),
                node_id: "node:2".to_string(),
            })
        );
    }

    // 10. Validation detects duplicate IDs
    #[test]
    fn test_10_validation_duplicate_ids() {
        let mut graph = TopologyGraph::new();
        graph
            .add_node(TopologyNode::new("node:1", NodeKind::Device))
            .unwrap();
        let dup = graph.add_node(TopologyNode::new("node:1", NodeKind::Device));
        assert_eq!(dup, Err(TopologyError::DuplicateNode("node:1".to_string())));
    }

    // 11. Validation detects invalid self-edge
    #[test]
    fn test_11_validation_invalid_self_edge() {
        let mut graph = TopologyGraph::new();
        graph
            .add_node(TopologyNode::new("node:1", NodeKind::Device))
            .unwrap();

        let edge = TopologyEdge::new(
            "node:1",
            "node:1",
            EdgeType::L2Reachability,
            RelationKind::Observed,
            Confidence::confirmed(),
            vec![],
        );
        graph.add_edge(edge).unwrap();

        assert_eq!(
            graph.validate(),
            Err(TopologyError::InvalidSelfEdge(
                "node:1->node:1:l2reachability".to_string(),
                "node:1".to_string(),
            ))
        );
    }

    // 12. Validation detects invalid confidence values
    #[test]
    fn test_12_validation_invalid_confidence() {
        assert_eq!(
            Confidence::new(-0.1),
            Err(TopologyError::InvalidConfidence(-0.1))
        );
        assert_eq!(
            Confidence::new(1.1),
            Err(TopologyError::InvalidConfidence(1.1))
        );
        assert!(matches!(
            Confidence::new(f32::NAN),
            Err(TopologyError::InvalidConfidence(v)) if v.is_nan()
        ));
    }

    // 13. Local interface is kept distinct from gateway device; authoritative Phase 3 device ID is reused
    #[test]
    fn test_13_local_interface_distinct_from_gateway() {
        let ctx = mock_context(
            "wlan0",
            "90:0F:0C:1C:D0:7B",
            Ipv4Addr::new(10, 144, 218, 18),
            Ipv4Addr::new(10, 144, 218, 1),
            24,
        );
        let gw_dev = make_test_device(
            "mac:00:11:22:aa:bb:cc",
            Some(Ipv4Addr::new(10, 144, 218, 1)),
            Some("00:11:22:aa:bb:cc"),
        );

        let engine = TopologyEngine::new();
        let graph = engine.build(Some(&ctx), &[gw_dev]).unwrap();

        // Local interface and gateway device must remain distinct nodes
        assert_eq!(graph.nodes.len(), 2);

        let local_node = graph.nodes.get("interface:wlan0").unwrap();
        assert_eq!(local_node.kind, NodeKind::LocalInterface);
        assert_eq!(local_node.id, "interface:wlan0");

        let gw_node = graph.nodes.get("mac:00:11:22:aa:bb:cc").unwrap();
        assert_eq!(gw_node.kind, NodeKind::Gateway);
        assert_eq!(gw_node.id, "mac:00:11:22:aa:bb:cc");

        // Exactly one gateway node exists
        let gateway_nodes: Vec<_> = graph
            .nodes
            .values()
            .filter(|n| n.kind == NodeKind::Gateway)
            .collect();
        assert_eq!(gateway_nodes.len(), 1);

        assert!(graph.validate().is_ok());
    }
}
