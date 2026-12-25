//! PD3 v1. Live and fixture initializers require distinct invitation modes.
//! Ordinary QR validation and the built-in demo never open a socket.
mod stream;
use super::*;
use rustls::{ClientConfig,ClientConnection,RootCertStore,pki_types::CertificateDer};
use std::{net::Ipv4Addr,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
use ring::digest::{digest,SHA256};
use x509_parser::prelude::{FromDer,GeneralName,X509Certificate};

fn now() -> Result<u64> { Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()) }
fn lower_hex(s:&str,n:usize)->bool {
    s.len()==n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    v:u8, mode:String, host:String, port:u16, sid:String, token:String, pin:String, issued:u64,
}
impl Drop for Ticket { fn drop(&mut self) { self.token.zeroize() } }
impl Ticket {
    fn parse(raw:&[u8],t:u64)->Result<Self>{
        Self::parse_mode(raw,t,"mock")
    }
    fn parse_mode(raw:&[u8],t:u64,mode:&str)->Result<Self>{
        ensure(raw.len()<=4096 && raw.starts_with(b"PD3:") && raw.is_ascii())?;
        let bytes=Zeroizing::new(B64.decode(&raw[4..])?);
        ensure(Zeroizing::new(B64.encode(&*bytes)).as_bytes()==&raw[4..])?;
        let q:Self=serde_json::from_slice(&bytes)?;
        let host=q.host.parse::<Ipv4Addr>()?;
        ensure(q.v==1 && q.mode==mode && host.is_private() && q.port>0 &&
            q.host==host.to_string() && lower_hex(&q.sid,32) && lower_hex(&q.token,64) &&
            lower_hex(&q.pin,64))?;
        q.fresh(t)?;
        Ok(q)
    }
    fn fresh(&self,t:u64)->Result<()> {ensure(t>=self.issued && t-self.issued<120)}
    fn subnet(&self,local:Ipv4Addr,prefix:u8)->Result<()> {
        ensure(local.is_private() && (8..=30).contains(&prefix))?;
        let ip=u32::from(self.host.parse::<Ipv4Addr>()?);
        let mask=u32::MAX << (32-prefix);
        let me=u32::from(local);
        ensure(ip!=me && (ip&mask)==(me&mask) && ip & !mask != 0 && ip & !mask != !mask)
    }
    fn sid_bytes(&self)->Result<[u8;16]> {
        let mut id=[0;16];
        for (i,v) in id.iter_mut().enumerate() { *v=u8::from_str_radix(&self.sid[i*2..i*2+2],16)?; }
        Ok(id)
    }
    fn encode(&self)->Result<Zeroizing<String>> {
        let plain=Zeroizing::new(serde_json::to_vec(self)?);
        let mut out=Zeroizing::new(String::from("PD3:"));
        B64.encode_string(&*plain,&mut out);
        Ok(out)
    }
}

#[derive(Deserialize,Serialize,Clone,PartialEq)]
#[serde(deny_unknown_fields)]
struct Device {name:String,model:String,sn:String,ip:String,code:String}
impl Device {
    fn fixture(i:u8)->Self {
        Self{name:format!("{i:02} 号机"),model:"H2D Pro".into(),sn:format!("SIMULATED{i:04}"),
             ip:format!("10.0.0.{i}"),code:"TESTONLY".into()}
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {token:String}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {count:u8}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {devices:Vec<Device>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Committed {status:String,added:usize,skipped:usize}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct End {reason:String}

fn wire(q:&Ticket,seq:u8,kind:&str,body:Value)->Result<Zeroizing<Vec<u8>>> {
    let mut b=Zeroizing::new(vec![0;4]);
    serde_json::to_writer(&mut *b,&json!({"v":1,"sid":q.sid,"seq":seq,"type":kind,"body":body}))?;
    let n=b.len()-4;
    ensure((1..=65536).contains(&n))?;
    b[..4].copy_from_slice(&(n as u32).to_be_bytes());
    Ok(b)
}
fn read_frame<T:serde::de::DeserializeOwned>(reader:&mut impl Read,q:&Ticket,seq:u8,kind:&str)->Result<T>{
    let mut header=[0;4];
    reader.read_exact(&mut header)?;
    let n=u32::from_be_bytes(header) as usize;
    ensure((1..=65536).contains(&n))?;
    let mut bytes=Zeroizing::new(vec![0;n]);
    reader.read_exact(&mut bytes)?;
    if let Ok(f)=serde_json::from_slice::<Frame<End>>(&bytes) {
        ensure(f.v==1 && f.sid==q.sid && f.seq==seq && matches!(f.kind.as_str(),"cancel"|"error") &&
            matches!(f.body.reason.as_str(),"cancelled"|"expired"|"invalid"|"conflict"))?;
        return Err("ended".into())
    }
    let f:Frame<T>=serde_json::from_slice(&bytes)?;
    ensure(f.v==1 && f.sid==q.sid && f.seq==seq && f.kind==kind)?;
    Ok(f.body)
}

// Staged copy. No commits until every record and the final deadline pass.
fn merge(saved:&[Device],count:u8,incoming:Vec<Device>)->Result<(Vec<Device>,usize)>{
    ensure((1..=16).contains(&count) && incoming.len()==usize::from(count))?;
    let mut next=saved.to_vec();
    let mut last=0;
    for item in incoming {
        let i=item.sn.strip_prefix("SIMULATED").ok_or("invalid")?.parse::<u8>()?;
        ensure(i>last && i<=16 && item==Device::fixture(i))?;
        last=i;
        if next.iter().any(|p|p.ip==item.ip && p.sn!=item.sn){return Err("conflict".into())}
        if !next.iter().any(|p|p.sn==item.sn){next.push(item)}
    }
    let added=next.len()-saved.len();
    Ok((next,added))
}

fn check_leaf(q:&Ticket,chain:&[CertificateDer<'_>])->Result<()> {
    verify_pin(&q.pin,chain)
}
fn verify_pin(pin:&str,chain:&[CertificateDer<'_>])->Result<()> {
    ensure(chain.len()==1 && hex(digest(&SHA256,&chain[0]).as_ref())==pin)?;
    let (tail,cert)=X509Certificate::from_der(&chain[0]).map_err(|_|"DER")?;
    ensure(tail.is_empty() && cert.subject()==cert.issuer() && cert.validity().is_valid())?;
    let key=cert.public_key();
    ensure(key.algorithm.algorithm.to_id_string()=="1.2.840.10045.2.1" &&
        key.algorithm.parameters.as_ref().and_then(|a|a.as_oid().ok()).is_some_and(|o|o.to_id_string()=="1.2.840.10045.3.1.7"))?;
    ensure(cert.basic_constraints()?.is_some_and(|x|!x.value.ca) &&
        cert.key_usage()?.is_some_and(|x|x.value.digital_signature() && !x.value.key_cert_sign()) &&
        cert.extended_key_usage()?.is_some_and(|x|x.value.server_auth) &&
        cert.subject_alternative_name()?.is_some_and(|x|x.value.general_names.iter().any(|n|matches!(n,GeneralName::DNSName("bwpair.local")))))?;
    cert.verify_signature(None)?;
    Ok(())
}

// The synthetic server supplies its public certificate in memory. It is not
// accepted as an anchor until the exact DER hash and leaf profile match.
fn client(q:&Ticket,cert:CertificateDer<'static>)->Result<ClientConnection>{
    check_leaf(q,std::slice::from_ref(&cert))?;
    let mut roots=RootCertStore::empty();
    roots.add(cert)?;
    let mut cfg=ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots).with_no_client_auth();
    cfg.resumption=rustls::client::Resumption::disabled();
    cfg.enable_early_data=false;
    Ok(ClientConnection::new(Arc::new(cfg),"bwpair.local".try_into()?)?)
}
fn pump(c:&mut ClientConnection,s:&mut ServerConnection)->Result<()> {
    for _ in 0..16 {
        if !c.wants_write() && !s.wants_write(){return Ok(())}
        let mut bytes=vec![];
        while c.wants_write(){ensure(c.write_tls(&mut bytes)?>0)?;}
        for mut frag in bytes.chunks(31) {
            while !frag.is_empty(){ensure(s.read_tls(&mut frag)?>0)?;s.process_new_packets()?;}
        }
        bytes.clear();
        while s.wants_write(){ensure(s.write_tls(&mut bytes)?>0)?;}
        for mut frag in bytes.chunks(29) {
            while !frag.is_empty(){ensure(c.read_tls(&mut frag)?>0)?;c.process_new_packets()?;}
        }
    }
    Err("stalled".into())
}

struct Desktop {
    ticket:Ticket, tls:ServerConnection, cert:CertificateDer<'static>,
    used:bool, start:Instant, granted:bool,
}
impl Desktop {
    fn new()->Result<Self>{
        let (tls,cert)=server()?;
        let ticket=Ticket{v:1,mode:"mock".into(),host:"192.168.17.2".into(),port:50321,
            sid:hex(&rand::random::<[u8;16]>()),token:hex(&rand::random::<[u8;32]>()),
            pin:hex(digest(&SHA256,&cert).as_ref()),issued:now()?};
        Ok(Self{ticket,tls,cert,used:false,start:Instant::now(),granted:false})
    }
    fn live(&self,q:&Ticket)->Result<()>{
        q.fresh(now()?)?;
        self.ticket.fresh(now()?)?;
        ensure(self.start.elapsed()<Duration::from_secs(120))
    }
    fn run(&mut self,q:&Ticket,saved:&mut Vec<Device>,selection:&[u8],allow:bool)->Result<String>{
        ensure(!std::mem::replace(&mut self.used,true))?;
        self.live(q)?;
        q.subnet(Ipv4Addr::new(192,168,17,3),24)?;
        let mut c=client(q,self.cert.clone())?;
        let s=&mut self.tls;
        pump(&mut c,s)?;
        ensure(!c.is_handshaking() && !s.is_handshaking() && c.protocol_version()==Some(rustls::ProtocolVersion::TLSv1_3)
            && s.server_name()==Some("bwpair.local") && c.alpn_protocol().is_none())?;
        check_leaf(q,c.peer_certificates().ok_or("no peer")?)?;
        let label=b"EXPORTER-BWPair-Display-v1";
        let display=c.export_keying_material([0;4],label,Some(&q.sid_bytes()?))?;
        ensure(display==s.export_keying_material([0;4],label,Some(&self.ticket.sid_bytes()?))?)?;
        self.live(q)?;
        let s=&mut self.tls;
        c.writer().write_all(&wire(q,1,"request",json!({"token":q.token}))?)?;
        pump(&mut c,s)?;
        let req:Request=read_frame(&mut s.reader(),&self.ticket,1,"request")?;
        ensure(req.token==self.ticket.token && (1..=16).contains(&selection.len()))?;
        s.writer().write_all(&wire(q,2,"pending",json!({"count":selection.len()}))?)?;
        pump(&mut c,s)?;
        let pending:Pending=read_frame(&mut c.reader(),q,2,"pending")?;
        ensure((1..=16).contains(&pending.count))?;
        self.live(q)?;
        let s=&mut self.tls;
        if allow {
            self.granted=true;
            let devices:Vec<_>=selection.iter().copied().map(Device::fixture).collect();
            s.writer().write_all(&wire(q,3,"grant",json!({"devices":devices}))?)?;
        } else {
            s.writer().write_all(&wire(q,3,"cancel",json!({"reason":"cancelled"}))?)?;
        }
        pump(&mut c,s)?;
        let grant:Grant=read_frame(&mut c.reader(),q,3,"grant")?;
        let (next,added)=match merge(saved,pending.count,grant.devices) {
            Ok(v)=>v,
            Err(e)=>{
                let reason=if e.to_string()=="conflict" {"conflict"} else {"invalid"};
                c.writer().write_all(&wire(q,4,"error",json!({"reason":reason}))?)?;
                pump(&mut c,s)?;
                return Err(e)
            }
        };
        self.live(q)?;
        *saved=next;
        let skipped=usize::from(pending.count)-added;
        c.writer().write_all(&wire(q,4,"result",json!({"status":"committed","added":added,"skipped":skipped}))?)?;
        pump(&mut c,&mut self.tls)?;
        let result:Committed=read_frame(&mut self.tls.reader(),q,4,"result")?;
        ensure(result.status=="committed" && result.added==added && result.skipped==skipped)?;
        Ok(hex(&display).to_uppercase())
    }
}

#[no_mangle]
pub unsafe extern "C" fn pd3_check(text:*const u8,n:usize)->i32 {
    if text.is_null() || n>4096 {return 0}
    let Ok(t)=now() else {return 0};
    Ticket::parse(std::slice::from_raw_parts(text,n),t).is_ok() as i32
}
#[no_mangle]
pub unsafe extern "C" fn pd3_demo(display:*mut u8)->i32 {
    if display.is_null(){return 0}
    let r=(||->Result<String>{
        let mut pc=Desktop::new()?;
        let qr=pc.ticket.encode()?;
        let q=Ticket::parse(qr.as_bytes(),now()?)?;
        let mut memory=vec![];
        let id=pc.run(&q,&mut memory,&[1,4,16],true)?;
        ensure(memory.len()==3)?;
        Ok(id)
    })();
    if let Ok(v)=r {std::ptr::copy_nonoverlapping(v.as_ptr(),display,8);return 1}
    0
}


#[cfg(test)]
mod tests {
    use super::*;
    fn scan(pc:&Desktop)->Result<Ticket> {Ticket::parse(pc.ticket.encode()?.as_bytes(),now()?)}
    #[test] fn round_trip_and_replay()->Result<()> {
        let mut pc=Desktop::new()?;
        let q=scan(&pc)?;
        let mut old=Device::fixture(4);old.name="Preserved".into();
        let mut saved=vec![old.clone()];
        let items:Vec<u8>=(1..=16).collect();
        let display=pc.run(&q,&mut saved,&items,true)?;
        assert!(display.len()==8 && display.bytes().all(|b|b.is_ascii_hexdigit() && !b.is_ascii_lowercase()));
        assert!(saved.len()==16 && saved[0]==old && pc.granted);
        assert!(pc.run(&q,&mut saved,&items,true).is_err());
        let mut again=Desktop::new()?;
        let ticket=scan(&again)?;
        again.run(&ticket,&mut saved,&[4],true)?;
        assert!(saved.len()==16 && saved[0]==old);
        Ok(())
    }
    #[test] fn deny_or_mismatch()->Result<()> {
        for i in 0..7 {
            let mut pc=Desktop::new()?;
            let mut q=scan(&pc)?;
            match i {
                0=>q.pin=hex(&[0;32]),
                1=>q.token=hex(&[0;32]),
                2=>q.host="192.168.18.1".into(),
                3=>q.sid=hex(&[0;16]),
                4=>q.issued-=120,
                5=>pc.start-=Duration::from_secs(120),
                _=>{}
            }
            let mut saved=vec![];
            assert!(pc.run(&q,&mut saved,&[1,4],i!=6).is_err());
            assert!(!pc.granted && saved.is_empty());
        }
        Ok(())
    }
    #[test] fn wire_limits()->Result<()>{
        let pc=Desktop::new()?;
        let q=scan(&pc)?;
        let bytes=q.encode()?;
        assert!(Ticket::parse(bytes.as_bytes(),q.issued+119).is_ok());
        assert!(Ticket::parse(bytes.as_bytes(),q.issued+120).is_err());
        assert!(Ticket::parse(bytes.as_bytes(),q.issued-1).is_err());
        for bad in [r#""v":1,"v":1"#,r#""v":1,"extra":true"#,r#""v":1.0"#] {
            let s=serde_json::to_string(&q)?.replace("\"v\":1",bad);
            assert!(Ticket::parse(format!("PD3:{}",B64.encode(s)).as_bytes(),q.issued).is_err());
        }
        let mut q=scan(&pc)?;
        for host in ["127.0.0.1","192.168.17.2:443","::1","8.8.8.8","host.local","192.168.01.1"] {
            q.host=host.into();
            assert!(scan_bad(&q));
        }
        q.host="192.168.17.2".into(); q.mode="real".into();
        assert!(scan_bad(&q));
        q.mode="mock".into();q.port=0;
        assert!(scan_bad(&q));
        let q=scan(&pc)?;
        for size in [0u32,65537,u32::MAX] {
            assert!(read_frame::<Pending>(&mut &size.to_be_bytes()[..],&q,2,"pending").is_err());
        }
        let f=wire(&q,2,"pending",json!({"count":1}))?;
        assert!(read_frame::<Pending>(&mut &f[..],&q,3,"pending").is_err());
        assert!(read_frame::<Pending>(&mut &f[..f.len()-1],&q,2,"pending").is_err());
        for reason in ["expired","invalid","conflict"] {
            let f=wire(&q,3,"error",json!({"reason":reason}))?;
            assert!(read_frame::<Grant>(&mut &f[..],&q,3,"grant").is_err());
        }
        assert!(check_leaf(&q,&[pc.cert.clone(),pc.cert.clone()]).is_err());
        Ok(())
    }
    fn scan_bad(q:&Ticket)->bool {Ticket::parse(q.encode().unwrap().as_bytes(),q.issued).is_err()}
    #[test] fn atomic_whitelist()->Result<()>{
        let mut conflict=Device::fixture(2);conflict.ip="10.0.0.4".into();
        let mut saved=vec![conflict.clone()];
        let mut pc=Desktop::new()?;
        let q=scan(&pc)?;
        assert!(pc.run(&q,&mut saved,&[1,4],true).is_err());
        assert!(saved==[conflict]);
        for ids in [vec![0],vec![17],vec![4,1],vec![2,2],vec![]] {
            assert!(merge(&[],ids.len() as u8,ids.into_iter().map(Device::fixture).collect()).is_err());
        }
        for i in 0..5 {
            let mut p=Device::fixture(1);
            let fields=[&mut p.name,&mut p.model,&mut p.sn,&mut p.ip,&mut p.code];
            fields[i].push('X');
            assert!(merge(&[],1,vec![p]).is_err());
        }
        assert!(merge(&[],2,vec![Device::fixture(1)]).is_err());
        Ok(())
    }
    #[test] fn offline_bridge(){
        let mut out=[0u8;8];
        assert_eq!(unsafe {pd3_demo(out.as_mut_ptr())},1);
        assert!(out.iter().all(u8::is_ascii_hexdigit));
    }
}
