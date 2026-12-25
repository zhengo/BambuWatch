use super::Scope;
#[cfg(any(not(feature = "simulation"), test))]
use super::{Fault, Result};
#[cfg(any(feature = "simulation", test))]
pub fn sample() -> Scope {
    Scope {
        ip: [10, 77, 0, 2].into(),
        mask: 0xffffff00,
        index: 0,
    }
}
#[cfg(test)]
pub fn test_lab_scope() -> Scope {
    Scope {
        index: 7,
        ..sample()
    }
}
#[cfg(any(feature = "simulation", test))]
pub fn list() -> Vec<Scope> {
    #[cfg(all(feature = "lab", test))]
    return vec![test_lab_scope()];
    #[cfg(not(all(feature = "lab", test)))]
    vec![sample()]
}
pub fn available(s: Scope) -> bool {
    #[cfg(test)]
    if s == sample() || s == test_lab_scope() {
        return true;
    }
    list().contains(&s)
}
#[cfg(not(any(feature = "simulation", test)))]
pub use lan::{connect, list};
#[cfg(any(not(feature = "simulation"), test))]
#[cfg_attr(test, allow(dead_code))]
mod lan {
    use super::*;
    #[cfg(not(test))]
    pub use crate::transfer::scope::list;
    use crate::transfer::scope::routed;
    use crate::transfer::{Gate, wire::valid_id};
    use simple_dns::{
        CLASS, Name, Packet, PacketFlag, QCLASS, QTYPE, Question, TYPE, rdata::RData,
    };
    use socket2::{Domain, Socket, Type};
    use std::{
        io::{self, Read, Write},
        net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket},
        sync::Arc,
        time::{Duration, Instant},
    };
    const SERVICE: &str = "_bwpair._tcp.local";
    type Peer = (SocketAddrV4, [u8; 16]);
    // Bonjour can split PTR, SRV, TXT and A across datagrams. Associate
    // records only within this query, from the same responding IPv4 address.
    #[derive(Default)]
    struct Browse {
        by_host: std::collections::HashMap<Ipv4Addr, Vec<simple_dns::ResourceRecord<'static>>>,
    }
    impl Browse {
        fn ingest(
            &mut self,
            data: &[u8],
            id: u16,
            src: Ipv4Addr,
            hint: [u8; 4],
        ) -> Result<Vec<Peer>> {
            let Ok(packet) = Packet::parse(data) else {
                return Ok(vec![]);
            };
            if packet.id() != id || !packet.has_flags(PacketFlag::RESPONSE) {
                return Ok(vec![]);
            }
            if self.by_host.len() >= 32 && !self.by_host.contains_key(&src) {
                return Err(Fault::Ambiguous);
            }
            let rows = self.by_host.entry(src).or_default();
            for rr in packet.answers.into_iter().chain(packet.additional_records) {
                if rr.class != CLASS::IN
                    || rr.ttl == 0
                    || !matches!(
                        &rr.rdata,
                        RData::PTR(_) | RData::TXT(_) | RData::SRV(_) | RData::A(_)
                    )
                {
                    continue;
                }
                let rr = rr.into_owned();
                if rows.contains(&rr) {
                    continue;
                }
                if rows.len() >= 64 {
                    return Err(Fault::Ambiguous);
                }
                rows.push(rr);
            }
            Ok(resolve(rows, src, hint))
        }
    }
    fn resolve(
        records: &[simple_dns::ResourceRecord<'static>],
        src: Ipv4Addr,
        hint: [u8; 4],
    ) -> Vec<Peer> {
        let mut peers = vec![];
        for ptr in records {
            let RData::PTR(instance) = &ptr.rdata else {
                continue;
            };
            if !ptr.name.to_string().eq_ignore_ascii_case(SERVICE) {
                continue;
            }
            let name = instance.to_string().to_ascii_lowercase();
            if !name.ends_with("._bwpair._tcp.local") {
                continue;
            }
            let mut ports = vec![];
            let mut tokens = vec![];
            for rr in records {
                if !rr.name.to_string().eq_ignore_ascii_case(&name) {
                    continue;
                }
                match &rr.rdata {
                    RData::SRV(srv)
                        if srv.port >= 1024
                            && srv
                                .target
                                .to_string()
                                .to_ascii_lowercase()
                                .ends_with(".local") =>
                    {
                        if records.iter().any(|a| {
                            a.name==srv.target && matches!(&a.rdata,RData::A(ip) if Ipv4Addr::from(ip.address)==src)
                        }){
                            ports.push(srv.port)
                        }
                    }
                    RData::TXT(txt) => {
                        if txt.iter_raw().count() != 3 {
                            continue;
                        }
                        let attr = txt.attributes();
                        let get = |key: &str| attr.get(key).and_then(|s| s.as_deref());
                        if get("v") != Some("1")
                            || get("hint").map(str::as_bytes) != Some(&hint[..])
                        {
                            continue;
                        }
                        if let Some(s) = get("sid").filter(|s| valid_id(s)) {
                            let mut sid = [0; 16];
                            for (i, b) in sid.iter_mut().enumerate() {
                                *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()
                            }
                            tokens.push(sid)
                        }
                    }
                    _ => {}
                }
            }
            for token in tokens {
                for port in &ports {
                    peers.push((SocketAddrV4::new(src, *port), token))
                }
            }
        }
        peers
    }
    #[test]
    fn synthetic_bonjour_response() {
        use simple_dns::{
            ResourceRecord,
            rdata::{A, PTR, SRV, TXT},
        };
        let service = Name::new(SERVICE).unwrap();
        let instance = Name::new("a._bwpair._tcp.local").unwrap();
        let host = Name::new("host.local").unwrap();
        let address = Ipv4Addr::new(10, 77, 0, 4);
        let mut packet = Packet::new_reply(42);
        let record = |n, v| ResourceRecord::new(n, CLASS::IN, 10, v);
        packet
            .answers
            .push(record(service, RData::PTR(PTR(instance.clone()))));
        let txt = TXT::new()
            .with_string("v=1")
            .unwrap()
            .with_string("hint=0012")
            .unwrap()
            .with_string("sid=000102030405060708090a0b0c0d0e0f")
            .unwrap();
        packet
            .additional_records
            .push(record(instance.clone(), RData::TXT(txt)));
        packet.additional_records.push(record(
            instance,
            RData::SRV(SRV {
                priority: 0,
                weight: 0,
                port: 50123,
                target: host.clone(),
            }),
        ));
        packet
            .additional_records
            .push(record(host, RData::A(A::from(address))));
        let bytes = packet.build_bytes_vec_compressed().unwrap();
        let answers =
            |bytes: &[u8], id, addr, hint| Browse::default().ingest(bytes, id, addr, hint).unwrap();
        assert_eq!(answers(&bytes, 42, address, *b"0012").len(), 1);
        assert!(answers(&bytes, 42, address, *b"8888").is_empty());
        assert!(answers(&bytes, 42, Ipv4Addr::new(10, 77, 0, 7), *b"0012").is_empty());
        assert!(answers(&bytes, 43, address, *b"0012").is_empty());
        let mut part = Packet::new_reply(42);
        part.answers = std::mem::take(&mut packet.additional_records);
        let first = packet.build_bytes_vec().unwrap();
        let rest = part.build_bytes_vec().unwrap();
        let mut browse = Browse::default();
        assert!(
            browse
                .ingest(&first, 42, address, *b"0012")
                .unwrap()
                .is_empty()
        );
        assert!(
            browse
                .ingest(&rest, 42, Ipv4Addr::new(10, 77, 0, 7), *b"0012")
                .unwrap()
                .is_empty()
        );
        assert!(
            browse
                .ingest(&rest, 41, address, *b"0012")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            browse.ingest(&rest, 42, address, *b"0012").unwrap().len(),
            1
        );
        assert_eq!(
            browse.ingest(&bytes, 42, address, *b"0012").unwrap().len(),
            1
        );
    }
    fn consider(found: &mut Option<Peer>, candidate: Peer) -> Result<()> {
        if found.is_some_and(|r| r != candidate) {
            return Err(Fault::Ambiguous);
        }
        *found = Some(candidate);
        Ok(())
    }
    #[test]
    fn ambiguous_hint_never_selects_a_peer() {
        let peer = (
            SocketAddrV4::new(Ipv4Addr::new(10, 77, 0, 7), 50201),
            [1; 16],
        );
        let mut result = None;
        consider(&mut result, peer).unwrap();
        consider(&mut result, peer).unwrap();
        assert_eq!(
            consider(&mut result, (peer.0, [2; 16])),
            Err(Fault::Ambiguous)
        );
        assert_eq!(
            consider(
                &mut result,
                (
                    SocketAddrV4::new(Ipv4Addr::new(10, 77, 0, 8), 50201),
                    peer.1
                )
            ),
            Err(Fault::Ambiguous)
        );
    }
    fn find(g: &Gate, hint: [u8; 4]) -> Result<Peer> {
        g.current()?;
        let chosen = g.scope;
        // RFC 6762 legacy unicast query. Bind the selected source only, never UDP 5353.
        let sock = Socket::new(Domain::IPV4, Type::DGRAM, None)?;
        sock.bind(&SocketAddrV4::new(chosen.ip, 0).into())?;
        sock.set_multicast_if_v4(&chosen.ip)?;
        sock.set_multicast_ttl_v4(255)?;
        let sock: UdpSocket = sock.into();
        sock.set_read_timeout(Some(Duration::from_millis(100)))?;
        let id = rand::random::<u16>().max(1);
        let mut query = Packet::new_query(id);
        query.questions.push(Question::new(
            Name::new(SERVICE).map_err(|_| Fault::Invalid)?,
            QTYPE::TYPE(TYPE::PTR),
            QCLASS::CLASS(CLASS::IN),
            false,
        ));
        let query = query.build_bytes_vec().map_err(|_| Fault::Invalid)?;
        let mut result = None;
        let mut browse = Browse::default();
        let mut bytes = [0; 9000];
        for _ in 0..2 {
            g.current()?;
            sock.send_to(
                &query,
                SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353),
            )?;
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(1100) {
                g.check()?;
                match sock.recv_from(&mut bytes) {
                    Ok((n, std::net::SocketAddr::V4(from)))
                        if from.port() == 5353 && chosen.permits(*from.ip()) =>
                    {
                        for peer in browse.ingest(&bytes[..n], id, *from.ip(), hint)? {
                            consider(&mut result, peer)?
                        }
                    }
                    Err(e)
                        if !matches!(
                            e.kind(),
                            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                        ) =>
                    {
                        return Err(Fault::Network);
                    }
                    _ => {}
                }
            }
        }
        result.ok_or(Fault::NoPeer)
    }
    pub struct Channel {
        sock: TcpStream,
        g: Arc<Gate>,
        peer: Ipv4Addr,
        last: Instant,
    }
    impl Channel {
        fn guard(&mut self) -> io::Result<()> {
            self.g
                .check()
                .map_err(|_| io::ErrorKind::ConnectionAborted)?;
            if self.last.elapsed() >= Duration::from_millis(400) {
                if !available(self.g.scope) || !routed(self.g.scope, self.peer) {
                    self.g
                        .closed
                        .store(true, std::sync::atomic::Ordering::Release);
                    return Err(io::ErrorKind::ConnectionAborted.into());
                }
                self.last = Instant::now();
            }
            Ok(())
        }
    }
    impl Read for Channel {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            loop {
                self.guard()?;
                match self.sock.read(buf) {
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                        ) =>
                    {
                        continue;
                    }
                    other => return other,
                }
            }
        }
    }
    impl Write for Channel {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.guard()?;
            self.sock.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.sock.flush()
        }
    }
    pub fn connect(g: Arc<Gate>, hint: [u8; 4]) -> Result<(Channel, [u8; 16])> {
        let (addr, sid) = find(&g, hint)?;
        g.current()?;
        if !routed(g.scope, *addr.ip()) {
            return Err(Fault::Network);
        }
        let sock = Socket::new(Domain::IPV4, Type::STREAM, None)?;
        sock.bind(&SocketAddrV4::new(g.scope.ip, 0).into())?;
        sock.connect_timeout(&addr.into(), Duration::from_secs(3))?;
        let sock: TcpStream = sock.into();
        sock.set_read_timeout(Some(Duration::from_millis(150)))?;
        sock.set_write_timeout(Some(Duration::from_secs(2)))?;
        Ok((
            Channel {
                sock,
                g,
                peer: *addr.ip(),
                last: Instant::now(),
            },
            sid,
        ))
    }
}
