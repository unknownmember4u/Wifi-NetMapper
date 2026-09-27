use std::net::Ipv4Addr;

fn main() {
    let gw = "000011AC";
    let val = u32::from_str_radix(gw, 16).unwrap();
    let bytes = val.to_ne_bytes();
    let ip = Ipv4Addr::from(bytes);
    println!("000011AC -> {}", ip);
    
    let gw2 = "0A53DA0A";
    let val2 = u32::from_str_radix(gw2, 16).unwrap();
    let bytes2 = val2.to_ne_bytes();
    let ip2 = Ipv4Addr::from(bytes2);
    println!("0A53DA0A -> {}", ip2);
}
