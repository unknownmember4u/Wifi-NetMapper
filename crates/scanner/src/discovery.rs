use crate::interface::NetworkContext;
use crate::observation::Observation;
use async_trait::async_trait;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DiscoveryError {
    #[error("Discovery method failed: {0}")]
    MethodFailed(String),
    #[error("Timeout occurred")]
    Timeout,
    #[error("Permission denied (are you root?)")]
    PermissionDenied,
    #[error("Socket error: {0}")]
    SocketError(String),
    #[error("Unsupported interface")]
    UnsupportedInterface,
}

#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    pub arp_enabled: bool,
    pub icmp_enabled: bool,
    pub neighbor_enabled: bool,
    pub timeout_ms: u64,
    pub concurrency: usize,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            arp_enabled: true,
            icmp_enabled: true,
            neighbor_enabled: true,
            timeout_ms: 2000,
            concurrency: 50,
        }
    }
}

#[async_trait]
pub trait DiscoveryMethod: Send + Sync {
    async fn discover(
        &self,
        ctx: &NetworkContext,
        config: &DiscoveryConfig,
    ) -> Result<Vec<Observation>, DiscoveryError>;
}

pub struct DiscoveryOrchestrator {
    methods: Vec<Box<dyn DiscoveryMethod>>,
}

impl Default for DiscoveryOrchestrator {
    fn default() -> Self {
        Self::new()
    }
}

/// Result of a discovery pass including observations and any method failure diagnostics.
#[derive(Debug, Clone, Default)]
pub struct ScanResult {
    pub observations: Vec<Observation>,
    pub failed_methods: Vec<String>,
}

impl ScanResult {
    pub fn is_degraded(&self) -> bool {
        !self.failed_methods.is_empty()
    }
}

impl DiscoveryOrchestrator {
    pub fn new() -> Self {
        Self {
            methods: Vec::new(),
        }
    }

    pub fn add_method(&mut self, method: Box<dyn DiscoveryMethod>) {
        self.methods.push(method);
    }

    /// Run all configured discovery methods and return detailed observations and diagnostics.
    pub async fn run_with_diagnostics(
        &self,
        ctx: &NetworkContext,
        config: &DiscoveryConfig,
    ) -> ScanResult {
        let mut futures = Vec::new();

        for method in &self.methods {
            let fut = method.discover(ctx, config);
            futures.push(fut);
        }

        let results = futures::future::join_all(futures).await;
        let mut observations = Vec::new();
        let mut failed_methods = Vec::new();

        for result in results {
            match result {
                Ok(obs) => observations.extend(obs),
                Err(e) => {
                    tracing::debug!("Discovery method failed: {}", e);
                    failed_methods.push(e.to_string());
                }
            }
        }

        ScanResult {
            observations,
            failed_methods,
        }
    }

    /// Run all configured discovery methods and return all gathered observations.
    pub async fn run(&self, ctx: &NetworkContext, config: &DiscoveryConfig) -> Vec<Observation> {
        self.run_with_diagnostics(ctx, config).await.observations
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_discovery_config_defaults() {
        let config = DiscoveryConfig::default();
        assert!(config.arp_enabled);
        assert!(config.icmp_enabled);
        assert!(config.neighbor_enabled);
        assert_eq!(config.timeout_ms, 2000);
        assert_eq!(config.concurrency, 50);
    }
}
