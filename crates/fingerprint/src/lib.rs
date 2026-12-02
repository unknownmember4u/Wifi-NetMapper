use scanner::device::Device;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::task;

const EMBEDDED_OUI_JSON: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/oui.json"));

fn parse_oui_json(raw: &str) -> HashMap<String, String> {
    let mut oui_db = HashMap::new();
    if let Ok(json) = serde_json::from_str::<Value>(raw)
        && let Some(obj) = json.as_object()
    {
        for (k, v) in obj {
            if let Some(vendor) = v.as_str() {
                let prefix = k.to_lowercase().replace('-', ":");
                if prefix.len() >= 8 {
                    oui_db.insert(prefix[0..8].to_string(), vendor.to_string());
                }
            }
        }
    }
    oui_db
}

fn default_oui_db() -> Arc<HashMap<String, String>> {
    static EMBEDDED_OUI: OnceLock<Arc<HashMap<String, String>>> = OnceLock::new();
    if let Ok(path) = std::env::var("WIFI_NETMAPPER_OUI_PATH")
        && let Ok(data) = fs::read_to_string(path)
    {
        let custom = parse_oui_json(&data);
        if !custom.is_empty() {
            return Arc::new(custom);
        }
    }
    Arc::clone(EMBEDDED_OUI.get_or_init(|| Arc::new(parse_oui_json(EMBEDDED_OUI_JSON))))
}

pub struct FingerprintEngine {
    oui_db: Arc<HashMap<String, String>>,
    dns_resolver: Arc<dyn Fn(IpAddr) -> Option<String> + Send + Sync>,
    dns_semaphore: Arc<tokio::sync::Semaphore>,
}

impl Default for FingerprintEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl FingerprintEngine {
    pub fn new() -> Self {
        let resolver = Arc::new(|ip| dns_lookup::lookup_addr(&ip).ok());
        Self {
            oui_db: default_oui_db(),
            dns_resolver: resolver,
            dns_semaphore: Arc::new(tokio::sync::Semaphore::new(10)), // Bounded concurrency limit
        }
    }

    pub fn with_resolver(
        mut self,
        resolver: impl Fn(IpAddr) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.dns_resolver = Arc::new(resolver);
        self
    }

    pub fn with_oui_db(mut self, db: HashMap<String, String>) -> Self {
        self.oui_db = Arc::new(db);
        self
    }

    pub fn lookup_vendor(&self, mac: &str) -> Option<String> {
        let parts: Vec<&str> = mac.split(':').collect();
        if parts.len() != 6 {
            return None;
        }

        let mut all_bytes = [0u8; 6];
        for i in 0..6 {
            all_bytes[i] = u8::from_str_radix(parts[i], 16).ok()?;
        }
        if all_bytes == [0, 0, 0, 0, 0, 0] || all_bytes == [0xff, 0xff, 0xff, 0xff, 0xff, 0xff] {
            return None;
        }

        let prefix = format!(
            "{:02x}:{:02x}:{:02x}",
            all_bytes[0], all_bytes[1], all_bytes[2]
        );
        self.oui_db.get(&prefix).cloned()
    }

    pub async fn fingerprint(&self, mut device: Device) -> Device {
        if device.vendor.is_none() {
            for mac in &device.mac_addresses {
                if let Some(vendor) = self.lookup_vendor(mac) {
                    device.vendor = Some(vendor);
                    break;
                }
            }
        }

        let mut join_handles = Vec::new();
        for ip in &device.ip_addresses {
            let ip_addr = IpAddr::V4(*ip);
            let resolver = Arc::clone(&self.dns_resolver);
            let semaphore = Arc::clone(&self.dns_semaphore);

            let handle = tokio::spawn(async move {
                // Apply the timeout to both the queue wait and the resolution
                tokio::time::timeout(Duration::from_millis(500), async move {
                    // Acquire permit INSIDE the async task so the `for` loop does not block
                    let permit = semaphore.acquire_owned().await.unwrap();

                    let blocking_task = task::spawn_blocking(move || {
                        // Move permit into the blocking closure!
                        // It will ONLY be dropped when this closure actually returns.
                        // This prevents timed-out threads from falsely opening up concurrency slots.
                        let _permit = permit;
                        resolver(ip_addr)
                    });

                    blocking_task.await
                })
                .await
            });
            join_handles.push(handle);
        }

        for handle in join_handles {
            if let Ok(Ok(Ok(Some(hostname)))) = handle.await {
                device.hostnames.insert(hostname);
            }
        }

        device
    }

    pub async fn fingerprint_devices(&self, devices: Vec<Device>) -> Vec<Device> {
        let mut enriched = Vec::new();
        for device in devices {
            enriched.push(self.fingerprint(device).await);
        }
        enriched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scanner::device::Device;
    use std::net::Ipv4Addr;
    use std::time::SystemTime;

    fn test_device(mac: Option<&str>, ip: Option<Ipv4Addr>) -> Device {
        let mut d = Device::new("test".to_string(), None, SystemTime::now());
        if let Some(m) = mac {
            d.add_mac(m.to_string());
        }
        if let Some(i) = ip {
            d.add_ip(i);
        }
        d
    }

    fn mock_engine() -> FingerprintEngine {
        let mut db = HashMap::new();
        db.insert("00:1a:11".to_string(), "Google, Inc.".to_string());
        db.insert("aa:bb:cc".to_string(), "Test Vendor".to_string());
        FingerprintEngine::new()
            .with_oui_db(db)
            .with_resolver(|ip| {
                if ip == IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)) {
                    Some("dns.google".to_string())
                } else if ip == IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)) {
                    Some("router.local".to_string())
                } else if ip == IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)) {
                    Some("switch.local".to_string())
                } else if ip == IpAddr::V4(Ipv4Addr::new(10, 0, 0, 255)) {
                    // simulate timeout
                    std::thread::sleep(Duration::from_millis(600));
                    Some("timeout.local".to_string())
                } else {
                    None
                }
            })
    }

    #[tokio::test]
    async fn test_1_known_oui() {
        let e = mock_engine();
        let d = test_device(Some("00:1A:11:22:33:44"), None);
        let res = e.fingerprint(d).await;
        assert_eq!(res.vendor.unwrap(), "Google, Inc.");
    }

    #[tokio::test]
    async fn test_2_lowercase_mac() {
        let e = mock_engine();
        let d = test_device(Some("00:1a:11:22:33:44"), None);
        let res = e.fingerprint(d).await;
        assert_eq!(res.vendor.unwrap(), "Google, Inc.");
    }

    #[tokio::test]
    async fn test_3_uppercase_mac() {
        let e = mock_engine();
        let d = test_device(Some("AA:BB:CC:DD:EE:FF"), None);
        let res = e.fingerprint(d).await;
        assert_eq!(res.vendor.unwrap(), "Test Vendor");
    }

    #[tokio::test]
    async fn test_4_malformed_mac() {
        let e = mock_engine();
        let d = test_device(Some("invalid"), None);
        let res = e.fingerprint(d).await;
        assert!(res.vendor.is_none());
    }

    #[tokio::test]
    async fn test_5_unknown_oui() {
        let e = mock_engine();
        let d = test_device(Some("99:99:99:99:99:99"), None);
        let res = e.fingerprint(d).await;
        assert!(res.vendor.is_none());
    }

    #[tokio::test]
    async fn test_6_broadcast_mac() {
        let e = mock_engine();
        let d = test_device(Some("FF:FF:FF:FF:FF:FF"), None);
        let res = e.fingerprint(d).await;
        assert!(res.vendor.is_none());
    }

    #[tokio::test]
    async fn test_7_zero_mac() {
        let e = mock_engine();
        let d = test_device(Some("00:00:00:00:00:00"), None);
        let res = e.fingerprint(d).await;
        assert!(res.vendor.is_none());
    }

    #[tokio::test]
    async fn test_8_device_no_mac() {
        let e = mock_engine();
        let d = test_device(None, None);
        let res = e.fingerprint(d).await;
        assert!(res.vendor.is_none());
    }

    #[tokio::test]
    async fn test_9_device_with_vendor_preserved() {
        let e = mock_engine();
        let mut d = test_device(Some("00:1a:11:22:33:44"), None);
        d.vendor = Some("Pre-existing Vendor".to_string());
        let res = e.fingerprint(d).await;
        assert_eq!(res.vendor.unwrap(), "Pre-existing Vendor");
    }

    #[tokio::test]
    async fn test_10_hostname_success() {
        let e = mock_engine();
        let d = test_device(None, Some(Ipv4Addr::new(8, 8, 8, 8)));
        let res = e.fingerprint(d).await;
        assert!(res.hostnames.contains("dns.google"));
    }

    #[tokio::test]
    async fn test_11_hostname_timeout() {
        let e = mock_engine();
        let d = test_device(None, Some(Ipv4Addr::new(10, 0, 0, 255)));
        let res = e.fingerprint(d).await;
        assert!(res.hostnames.is_empty());
    }

    #[tokio::test]
    async fn test_12_hostname_failure() {
        let e = mock_engine();
        let d = test_device(None, Some(Ipv4Addr::new(192, 168, 1, 1)));
        let res = e.fingerprint(d).await;
        assert!(res.hostnames.is_empty());
    }

    #[tokio::test]
    async fn test_13_multiple_ip_addresses() {
        let e = mock_engine();
        let mut d = test_device(None, Some(Ipv4Addr::new(8, 8, 8, 8)));
        d.add_ip(Ipv4Addr::new(10, 0, 0, 1));
        let res = e.fingerprint(d).await;
        assert_eq!(res.hostnames.len(), 2);
        assert!(res.hostnames.contains("dns.google"));
        assert!(res.hostnames.contains("router.local"));
    }

    #[tokio::test]
    async fn test_14_conflicting_hostnames() {
        let e = mock_engine();
        let mut d = test_device(None, Some(Ipv4Addr::new(10, 0, 0, 1)));
        d.add_ip(Ipv4Addr::new(10, 0, 0, 2));
        let res = e.fingerprint(d).await;
        // Two IPs resolve to different hostnames on the same device.
        // It correctly retains both conservatively.
        assert_eq!(res.hostnames.len(), 2);
        assert!(res.hostnames.contains("router.local"));
        assert!(res.hostnames.contains("switch.local"));
    }

    #[tokio::test]
    async fn test_15_fingerprinting_does_not_change_device_id() {
        let e = mock_engine();
        let d = test_device(Some("00:1a:11:22:33:44"), Some(Ipv4Addr::new(8, 8, 8, 8)));
        let original_id = d.id.clone();
        let res = e.fingerprint(d).await;
        assert_eq!(res.id, original_id);
    }

    #[tokio::test]
    async fn test_16_empty_device_list() {
        let e = mock_engine();
        let res = e.fingerprint_devices(vec![]).await;
        assert!(res.is_empty());
    }

    #[tokio::test]
    async fn test_17_concurrency_limit_with_timeout() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active_threads = Arc::new(AtomicUsize::new(0));
        let max_threads_observed = Arc::new(AtomicUsize::new(0));

        let active_clone = active_threads.clone();
        let max_clone = max_threads_observed.clone();

        let engine = FingerprintEngine::new().with_resolver(move |_| {
            let current = active_clone.fetch_add(1, Ordering::SeqCst) + 1;
            let mut max = max_clone.load(Ordering::SeqCst);
            while current > max {
                let _ =
                    max_clone.compare_exchange(max, current, Ordering::SeqCst, Ordering::SeqCst);
                max = max_clone.load(Ordering::SeqCst);
            }

            // Sleep for 1 second, intentionally exceeding the 500ms timeout
            std::thread::sleep(Duration::from_millis(1000));

            active_clone.fetch_sub(1, Ordering::SeqCst);
            None
        });

        // Create a device with 15 IPs
        let mut d = test_device(None, None);
        for i in 1..=15 {
            d.add_ip(Ipv4Addr::new(10, 0, 0, i));
        }

        let start = tokio::time::Instant::now();
        let _ = engine.fingerprint(d).await;
        let elapsed = start.elapsed();

        // The fingerprint call should return after roughly 500ms due to timeout,
        // even though the threads sleep for 1000ms.
        assert!(elapsed.as_millis() >= 500);
        // We'll allow up to 800ms for tokio overhead and test execution fuzziness,
        // but it strictly shouldn't block for 15 * 1000ms or even 2000ms.
        assert!(elapsed.as_millis() < 800);

        // Max threads observed should NEVER exceed 10 because the concurrency permit
        // is held inside the blocking closure.
        assert_eq!(max_threads_observed.load(Ordering::SeqCst), 10);
    }

    #[test]
    fn test_18_embedded_oui_dataset_resolves_vendors() {
        let engine = FingerprintEngine::new();
        assert!(engine.lookup_vendor("00:50:56:11:22:33").is_some());
        assert!(engine.lookup_vendor("90:0f:0c:1c:d0:7b").is_some());
    }
}
