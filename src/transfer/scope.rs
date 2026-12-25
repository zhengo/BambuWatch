use std::net::Ipv4Addr;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    pub ip: Ipv4Addr,
    pub mask: u32,
    pub index: u32,
}
impl Scope {
    pub fn permits(&self, ip: Ipv4Addr) -> bool {
        let n = u32::from(ip);
        let mask = self.mask;
        let host = n & !mask;
        self.ip.is_private()
            && ip.is_private()
            && ip != self.ip
            && mask.leading_ones() == mask.count_ones()
            && (8..=30).contains(&mask.count_ones())
            && n & mask == u32::from(self.ip) & mask
            && host != 0
            && host != !mask
    }
}

#[cfg(any(
    all(feature = "lab", not(test)),
    all(feature = "scan-lan", not(test)),
    all(not(feature = "scan"), not(test), not(feature = "simulation")),
    all(test, any(feature = "lab", feature = "simulation"))
))]
mod local {
    use super::*;
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    pub fn list() -> Vec<Scope> {
        let mut out = vec![];
        unsafe {
            let mut size = 0;
            GetIpAddrTable(std::ptr::null_mut(), &mut size, 0);
            let mut buf = vec![0u32; size as usize / 4 + 2];
            let table = buf.as_mut_ptr() as *mut MIB_IPADDRTABLE;
            if GetIpAddrTable(table, &mut size, 0) != 0 {
                return out;
            }
            for a in
                std::slice::from_raw_parts((*table).table.as_ptr(), (*table).dwNumEntries as usize)
            {
                let ip = Ipv4Addr::from(a.dwAddr.to_ne_bytes());
                let mask = u32::from_be(a.dwMask);
                let mut row = MIB_IF_ROW2 {
                    InterfaceIndex: a.dwIndex,
                    ..Default::default()
                };
                // Only operational hardware Ethernet/Wi-Fi. Explicit choice required in UI.
                if !ip.is_private()
                    || GetIfEntry2(&mut row) != 0
                    || row.OperStatus != 1
                    || !matches!(row.Type, 6 | 71)
                    || row.TunnelType != 0
                    || row.InterfaceAndOperStatusFlags._bitfield & 1 == 0
                    || !(8..=30).contains(&mask.count_ones())
                    || mask.leading_ones() != mask.count_ones()
                {
                    continue;
                }
                out.push(Scope {
                    ip,
                    mask,
                    index: a.dwIndex,
                })
            }
        }
        out
    }
    pub fn routed(s: Scope, peer: Ipv4Addr) -> bool {
        let mut index = 0;
        s.permits(peer)
            && unsafe { GetBestInterface(u32::from_ne_bytes(peer.octets()), &mut index) == 0 }
            && index == s.index
    }
}
#[cfg(any(
    feature = "lab",
    all(feature = "scan-lan", not(test)),
    all(not(feature = "scan"), not(test), not(feature = "simulation")),
    all(feature = "simulation", test)
))]
pub use local::{list, routed};
