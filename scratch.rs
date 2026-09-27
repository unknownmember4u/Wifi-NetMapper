use ipnet::IpNet;
use nix::ifaddrs::getifaddrs;
use std::net::IpAddr;

fn main() {
    let addrs = getifaddrs().unwrap();
    for ifaddr in addrs {
        println!("Interface: {}", ifaddr.interface_name);
        if let Some(address) = ifaddr.address {
            if let Some(netmask) = ifaddr.netmask {
                if let Some(sockaddr) = address.as_sockaddr_in() {
                    let ip = IpAddr::V4(sockaddr.ip());
                    if let Some(mask) = netmask.as_sockaddr_in() {
                        let prefix = u32::from(mask.ip()).leading_ones() as u8;
                        if let Ok(net) = IpNet::new(ip, prefix) {
                            println!("IPv4: {}", net);
                            println!("Network: {}", net.network());
                            println!("Broadcast: {}", net.broadcast());
                        }
                    }
                }
            }
        }
    }
}
