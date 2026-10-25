use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum TopologyError {
    #[error("Dangling edge: edge '{edge_id}' references non-existent node '{node_id}'")]
    DanglingEdge { edge_id: String, node_id: String },

    #[error("Duplicate node ID '{0}'")]
    DuplicateNode(String),

    #[error("Duplicate edge ID '{0}'")]
    DuplicateEdge(String),

    #[error("Invalid self-edge: edge '{0}' has identical source and target '{1}'")]
    InvalidSelfEdge(String, String),

    #[error("Invalid confidence value {0}: must be finite and between 0.0 and 1.0")]
    InvalidConfidence(f32),
}

pub type TopologyResult<T> = Result<T, TopologyError>;
