use socket2::{Domain, Socket, Type};
use std::{
    collections::HashSet,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetIpAddrTable, MIB_IPADDRTABLE};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub sn: String,
    pub name: String,
    pub ip: Ipv4Addr,
    pub model: String,
}
pub fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}
pub fn serial(sn: &str) -> bool {
    (10..=24).contains(&sn.len()) && sn.bytes().all(|c| c.is_ascii_alphanumeric())
}
pub fn model(code: &str, sn: &str) -> String {
    if sn.starts_with("239")
        || code.eq_ignore_ascii_case("O1E")
        || code.to_uppercase().contains("H2D PRO")
    {
        "H2D Pro".into()
    } else if code.is_empty() {
        "Bambu Lab".into()
    } else {
        code.chars().take(18).collect()
    }
}
fn parse(bytes: &[u8], ip: Ipv4Addr) -> Option<Found> {
    let s = String::from_utf8_lossy(bytes);
    let get = |key: &str| {
        s.lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            .map(|(_, v)| v.trim())
            .unwrap_or("")
    };
    if !local(ip)
        || !(s.starts_with("NOTIFY ") || s.starts_with("HTTP/1."))
        || get("nts").contains("byebye")
    {
        return None;
    }
    if !["nt", "st"].iter().any(|k| {
        get(k)
            .to_ascii_lowercase()
            .starts_with("urn:bambulab-com:device:")
    }) {
        return None;
    }
    let sn = get("usn")
        .trim_start_matches("uuid:")
        .split("::")
        .next()?
        .to_ascii_uppercase();
    if !serial(&sn) {
        return None;
    }
    let model = model(get("DevModel.bambu.com"), &sn);
    let mut name: String = get("DevName.bambu.com")
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect();
    if name.is_empty() {
        name = format!("{} · {}", model, &sn[sn.len() - 4..])
    }
    // SSDP is only a hint. Never follow URLs supplied in a datagram.
    Some(Found {
        sn,
        name,
        ip,
        model,
    })
}
fn interfaces() -> Vec<Ipv4Addr> {
    unsafe {
        let mut size = 0;
        GetIpAddrTable(std::ptr::null_mut(), &mut size, 0);
        let mut buf = vec![0u32; (size as usize / 4) + 2];
        let t = buf.as_mut_ptr() as *mut MIB_IPADDRTABLE;
        if GetIpAddrTable(t, &mut size, 0) != 0 {
            return vec![];
        }
        std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize)
            .iter()
            .map(|r| Ipv4Addr::from(r.dwAddr.to_ne_bytes()))
            .filter(|ip| local(*ip))
            .collect()
    }
}
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
fn socket(port: u16, ips: &[Ipv4Addr]) -> io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, None)?;
    sock.set_reuse_address(true)?;
    sock.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())?;
    if port != 0 {
        for ip in ips {
            let _ = sock.join_multicast_v4(&GROUP, ip);
        }
    } else {
        sock.set_multicast_ttl_v4(1)?;
        for ip in ips {
            if sock.set_multicast_if_v4(ip).is_err() {
                continue;
            }
            for p in [1990, 2021] {
                let query = format!(
                    "M-SEARCH * HTTP/1.1\r\nHOST: {GROUP}:{p}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: urn:bambulab-com:device:3dprinter:1\r\n\r\n"
                );
                let _ = sock.send_to(query.as_bytes(), &SocketAddrV4::new(GROUP, p).into());
            }
        }
    }
    Ok(sock.into())
}
pub fn scan(secs: u64, found: impl Fn(Found) + Sync) -> usize {
    let mut ips = interfaces();
    if ips.is_empty() {
        ips.push(Ipv4Addr::UNSPECIFIED)
    }
    let sockets: Vec<_> = [1990, 2021, 0]
        .into_iter()
        .filter_map(|p| socket(p, &ips).ok())
        .collect();
    let count = sockets.len();
    let deadline = Instant::now() + Duration::from_secs(secs);
    thread::scope(|scope| {
        for sock in sockets {
            let cb = &found;
            scope.spawn(move || {
                let mut buf = [0; 4096];
                let mut seen = HashSet::new();
                while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                    if sock.set_read_timeout(Some(left)).is_err() {
                        break;
                    }
                    match sock.recv_from(&mut buf) {
                        Ok((len, SocketAddr::V4(peer))) => {
                            if let Some(d) = parse(&buf[..len], *peer.ip()) {
                                if seen.insert(d.sn.clone()) {
                                    cb(d)
                                }
                                if seen.len() >= 32 {
                                    break;
                                }
                            }
                        }
                        _ => break,
                    }
                }
            });
        }
    });
    count
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_h2d_pro() {
        let src = "192.168.0.9".parse().unwrap();
        let packet = "NOTIFY * HTTP/1.1\r\nLocation: 10.0.0.5\r\nNT: urn:bambulab-com:device:3dprinter:1\r\nUSN: 239ABC123456789\r\nDevModel.bambu.com: O1E\r\nDevName.bambu.com: 设备甲\r\n";
        let d = parse(packet.as_bytes(), src).unwrap();
        assert_eq!(
            (d.ip, d.name.as_str(), d.model.as_str()),
            (src, "设备甲", "H2D Pro")
        );
        assert!(parse(packet.replace("bambulab", "other").as_bytes(), src).is_none());
        assert!(parse(packet.as_bytes(), Ipv4Addr::LOCALHOST).is_none());
    }
}
