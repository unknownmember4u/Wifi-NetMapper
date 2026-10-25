use crate::error::{TopologyError, TopologyResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::time::SystemTime;

/// The role/kind of a topology node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    /// General discovered network host or device.
    Device,
    /// Default gateway device confirmed by the active network context.
    Gateway,
    /// Local network interface running the scan.
    LocalInterface,
}

/// A node in the network topology graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyNode {
    pub id: String,
    pub kind: NodeKind,
    pub ip_addresses: BTreeSet<Ipv4Addr>,
    pub mac_addresses: BTreeSet<String>,
    pub hostnames: BTreeSet<String>,
    pub vendor: Option<String>,
    pub interface: Option<String>,
}

impl TopologyNode {
    pub fn new(id: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            id: id.into(),
            kind,
            ip_addresses: BTreeSet::new(),
            mac_addresses: BTreeSet::new(),
            hostnames: BTreeSet::new(),
            vendor: None,
            interface: None,
        }
    }
}

/// Precise semantics of an edge in the topology graph.
///
/// Relationships are only created when justified by concrete, observed evidence:
/// - `DefaultGateway`: Host kernel routing table identifies target as next-hop default gateway.
/// - `L2Reachability`: Host directly observed target device on local Layer-2 broadcast domain via ARP/neighbor discovery.
///
/// Note: Switch-port links, physical cabling, wireless associations, and device-to-device links
/// are never manufactured from shared subnet membership or ARP probes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeType {
    /// Direct routing association from the scanning host/interface to the default gateway.
    DefaultGateway,
    /// Direct Layer-2 reachability on the scanning interface broadcast domain.
    L2Reachability,
}

/// Explicit distinction between directly observed relationships and inferred relationships.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationKind {
    /// Observed directly via kernel routing tables or link-layer ARP/neighbor discovery.
    Observed,
    /// Inferred logically based on network context with explicit evidence.
    Inferred,
}

/// High-level categorization of confidence level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfidenceLevel {
    /// Confirmed (1.0) - directly verified by authoritative local kernel state or link-layer discovery.
    Confirmed,
    /// Inferred (< 1.0) - deduced from secondary indicators with documented caveats.
    Inferred,
}

/// Bounded, evidence-backed confidence score in range [0.0, 1.0].
///
/// Semantics:
/// - `1.0` (Confirmed): Fully established by direct kernel state (e.g. active routing table
///   gateway entry) or direct link-layer interaction (e.g. ARP response / neighbor table).
/// - Values are not chosen arbitrarily; they reflect the strength of the underlying evidence.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Confidence {
    value: f32,
    level: ConfidenceLevel,
}

impl Confidence {
    pub fn new(value: f32) -> Result<Self, TopologyError> {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(TopologyError::InvalidConfidence(value));
        }
        let level = if (value - 1.0).abs() < 1e-6 {
            ConfidenceLevel::Confirmed
        } else {
            ConfidenceLevel::Inferred
        };
        Ok(Self { value, level })
    }

    /// Factory for fully confirmed (1.0) observed relationships.
    pub fn confirmed() -> Self {
        Self {
            value: 1.0,
            level: ConfidenceLevel::Confirmed,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn level(&self) -> ConfidenceLevel {
        self.level
    }
}

/// Explicit evidence and provenance attached to an edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeEvidence {
    /// Machine-readable evidence source (e.g. "kernel_routing_table", "l2_reachability").
    pub source: String,
    /// Human-readable explanation and context.
    pub detail: String,
    /// Optional Unix timestamp in milliseconds when evidence was collected.
    pub timestamp_ms: Option<i64>,
}

impl EdgeEvidence {
    pub fn new(source: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            detail: detail.into(),
            timestamp_ms: None,
        }
    }

    pub fn with_system_time(mut self, time: SystemTime) -> Self {
        if let Ok(d) = time.duration_since(SystemTime::UNIX_EPOCH) {
            self.timestamp_ms = Some(d.as_millis() as i64);
        }
        self
    }
}

/// Directed, typed edge representing a validated relationship between two nodes in the topology graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopologyEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub edge_type: EdgeType,
    pub relation: RelationKind,
    pub confidence: Confidence,
    pub evidence: Vec<EdgeEvidence>,
}

impl TopologyEdge {
    pub fn new(
        source: impl Into<String>,
        target: impl Into<String>,
        edge_type: EdgeType,
        relation: RelationKind,
        confidence: Confidence,
        evidence: Vec<EdgeEvidence>,
    ) -> Self {
        let src = source.into();
        let tgt = target.into();
        let id = format!("{src}->{tgt}:{:?}", edge_type).to_lowercase();
        Self {
            id,
            source: src,
            target: tgt,
            edge_type,
            relation,
            confidence,
            evidence,
        }
    }
}

/// Deterministic, validated graph of discovered network topology.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TopologyGraph {
    pub nodes: BTreeMap<String, TopologyNode>,
    pub edges: BTreeMap<String, TopologyEdge>,
}

impl TopologyGraph {
    pub fn new() -> Self {
        Self {
            nodes: BTreeMap::new(),
            edges: BTreeMap::new(),
        }
    }

    /// Add a node to the graph. Returns error if node ID is already present.
    pub fn add_node(&mut self, node: TopologyNode) -> TopologyResult<()> {
        if self.nodes.contains_key(&node.id) {
            return Err(TopologyError::DuplicateNode(node.id));
        }
        self.nodes.insert(node.id.clone(), node);
        Ok(())
    }

    /// Add an edge to the graph. Returns error if edge ID is already present.
    pub fn add_edge(&mut self, edge: TopologyEdge) -> TopologyResult<()> {
        if self.edges.contains_key(&edge.id) {
            return Err(TopologyError::DuplicateEdge(edge.id));
        }
        self.edges.insert(edge.id.clone(), edge);
        Ok(())
    }

    /// Validate the graph integrity according to topology rules:
    /// 1. No dangling edges (source and target nodes must exist in graph).
    /// 2. No invalid self-edges (source != target).
    /// 3. Valid confidence scores (finite and in [0.0, 1.0]).
    pub fn validate(&self) -> TopologyResult<()> {
        for (edge_id, edge) in &self.edges {
            if !self.nodes.contains_key(&edge.source) {
                return Err(TopologyError::DanglingEdge {
                    edge_id: edge_id.clone(),
                    node_id: edge.source.clone(),
                });
            }
            if !self.nodes.contains_key(&edge.target) {
                return Err(TopologyError::DanglingEdge {
                    edge_id: edge_id.clone(),
                    node_id: edge.target.clone(),
                });
            }
            if edge.source == edge.target {
                return Err(TopologyError::InvalidSelfEdge(
                    edge_id.clone(),
                    edge.source.clone(),
                ));
            }
            let val = edge.confidence.value();
            if !val.is_finite() || !(0.0..=1.0).contains(&val) {
                return Err(TopologyError::InvalidConfidence(val));
            }
        }
        Ok(())
    }
}
