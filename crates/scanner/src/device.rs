use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceStatus {
    Online,
    Offline,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServiceInfo {
    pub protocol: String,
    pub port: u16,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub ip_addresses: BTreeSet<Ipv4Addr>,
    pub mac_addresses: BTreeSet<String>,
    pub interface: Option<String>,
    pub vendor: Option<String>,
    pub hostnames: BTreeSet<String>,
    pub services: BTreeSet<ServiceInfo>,
    pub status: DeviceStatus,
    pub first_seen: SystemTime,
    pub last_seen: SystemTime,
}

impl Device {
    pub fn new(id: String, interface: Option<String>, timestamp: SystemTime) -> Self {
        Self {
            id,
            ip_addresses: BTreeSet::new(),
            mac_addresses: BTreeSet::new(),
            interface,
            vendor: None,
            hostnames: BTreeSet::new(),
            services: BTreeSet::new(),
            status: DeviceStatus::Unknown,
            first_seen: timestamp,
            last_seen: timestamp,
        }
    }

    pub fn add_ip(&mut self, ip: Ipv4Addr) {
        self.ip_addresses.insert(ip);
    }

    pub fn add_mac(&mut self, mac: String) {
        self.mac_addresses.insert(mac);
    }

    pub fn add_service(&mut self, protocol: impl Into<String>, port: u16, name: Option<String>) {
        self.services.insert(ServiceInfo {
            protocol: protocol.into().to_ascii_lowercase(),
            port,
            name,
        });
    }

    pub fn update_timestamps(&mut self, timestamp: SystemTime) {
        if timestamp < self.first_seen {
            self.first_seen = timestamp;
        }
        if timestamp > self.last_seen {
            self.last_seen = timestamp;
        }
    }

    pub fn merge(&mut self, other: Device) {
        for ip in other.ip_addresses {
            self.add_ip(ip);
        }
        for mac in other.mac_addresses {
            self.add_mac(mac);
        }
        for hostname in other.hostnames {
            self.hostnames.insert(hostname);
        }
        for service in other.services {
            self.services.insert(service);
        }
        if self.vendor.is_none() {
            self.vendor = other.vendor;
        }
        self.update_timestamps(other.first_seen);
        self.update_timestamps(other.last_seen);

        if other.status == DeviceStatus::Online {
            self.status = DeviceStatus::Online;
        }
    }
}
