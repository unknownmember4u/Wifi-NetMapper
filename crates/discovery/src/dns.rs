use scanner::device::ServiceInfo;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::Semaphore;

pub const COMMON_SERVICE_PORTS: &[(u16, &str)] = &[
    (22, "ssh"),
    (53, "dns"),
    (80, "http"),
    (443, "https"),
    (445, "smb"),
    (548, "afp"),
    (631, "ipp"),
    (3389, "rdp"),
    (5000, "upnp"),
    (8080, "http-alt"),
    (8443, "https-alt"),
    (9100, "jetdirect"),
];

const MAX_HOSTS_TO_PROBE: usize = 64;
const PROBE_CONCURRENCY: usize = 32;
const PORT_CONNECT_TIMEOUT: Duration = Duration::from_millis(120);

/// Probe a bounded set of well-known TCP service ports for discovered host IPs.
pub async fn probe_common_services(ips: &[Ipv4Addr]) -> HashMap<Ipv4Addr, Vec<ServiceInfo>> {
    probe_ports_with_timeout(ips, COMMON_SERVICE_PORTS, PORT_CONNECT_TIMEOUT).await
}

/// Probe a caller-specified `(port, name)` list for each IP with bounded concurrency and timeout.
pub async fn probe_ports_with_timeout(
    ips: &[Ipv4Addr],
    ports: &[(u16, &str)],
    timeout: Duration,
) -> HashMap<Ipv4Addr, Vec<ServiceInfo>> {
    let mut discovered: HashMap<Ipv4Addr, Vec<ServiceInfo>> = HashMap::new();
    let sem = Arc::new(Semaphore::new(PROBE_CONCURRENCY));
    let mut handles = Vec::new();

    for &ip in ips.iter().take(MAX_HOSTS_TO_PROBE) {
        for &(port, svc_name) in ports {
            let permit_sem = Arc::clone(&sem);
            let name = svc_name.to_string();
            handles.push(tokio::spawn(async move {
                let Ok(_permit) = permit_sem.acquire_owned().await else {
                    return None;
                };
                let addr = SocketAddrV4::new(ip, port);
                match tokio::time::timeout(timeout, TcpStream::connect(addr)).await {
                    Ok(Ok(stream)) => {
                        drop(stream);
                        Some((
                            ip,
                            ServiceInfo {
                                protocol: "tcp".to_string(),
                                port,
                                name: Some(name),
                            },
                        ))
                    }
                    _ => None,
                }
            }));
        }
    }

    for handle in handles {
        if let Ok(Some((ip, svc))) = handle.await {
            discovered.entry(ip).or_default().push(svc);
        }
    }

    discovered
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn test_probe_ports_detects_listening_tcp_service() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open_port = listener.local_addr().unwrap().port();

        let probe_ports = [
            (open_port, "test-http"),
            (open_port.saturating_add(1), "closed"),
        ];
        let found = probe_ports_with_timeout(
            &[Ipv4Addr::LOCALHOST],
            &probe_ports,
            Duration::from_millis(200),
        )
        .await;

        let svcs = found.get(&Ipv4Addr::LOCALHOST).unwrap();
        assert!(
            svcs.iter()
                .any(|s| s.port == open_port && s.name.as_deref() == Some("test-http"))
        );
    }
}
