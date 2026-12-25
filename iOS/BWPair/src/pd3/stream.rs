//! Socket-free PD3 client. Swift supplies only bytes from a single Wi-Fi TCP connection.
use super::*;
use rustls::{
    client::{danger::{HandshakeSignatureValid,ServerCertVerified,ServerCertVerifier},WebPkiServerVerifier},
    pki_types::{ServerName,UnixTime},DigitallySignedStruct,Error as TlsError,SignatureScheme,
};
use std::collections::HashMap;
use std::sync::{Mutex,OnceLock};
type TlsResult<T> = std::result::Result<T,TlsError>;

struct Pinned(String);
impl std::fmt::Debug for Pinned {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.write_str("PD3") }
}
fn reject()->TlsError { TlsError::General("PD3 peer rejected".into()) }
impl ServerCertVerifier for Pinned {
    fn verify_server_cert(&self,leaf:&CertificateDer<'_>,chain:&[CertificateDer<'_>],
                          name:&ServerName<'_>,ocsp:&[u8],time:UnixTime)->TlsResult<ServerCertVerified>{
        if !chain.is_empty() || name.to_str()!="bwpair.local" {return Err(reject())}
        verify_pin(&self.0,std::slice::from_ref(leaf)).map_err(|_|reject())?;
        let mut roots=RootCertStore::empty();
        roots.add(leaf.clone().into_owned())?;
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots),Arc::new(rustls::crypto::ring::default_provider()))
            .build().map_err(|_|reject())?.verify_server_cert(leaf,chain,name,ocsp,time)
    }
    fn verify_tls12_signature(&self,_:&[u8],_:&CertificateDer<'_>,_:&DigitallySignedStruct)->TlsResult<HandshakeSignatureValid>{
        Err(reject())
    }
    fn verify_tls13_signature(&self,msg:&[u8],cert:&CertificateDer<'_>,sig:&DigitallySignedStruct)->TlsResult<HandshakeSignatureValid>{
        rustls::crypto::verify_tls13_signature(msg,cert,sig,&rustls::crypto::ring::default_provider().signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self)->Vec<SignatureScheme>{vec![SignatureScheme::ECDSA_NISTP256_SHA256]}
}

static CONSUMED:OnceLock<Mutex<HashMap<String,u64>>>=OnceLock::new();
fn consume(q:&Ticket)->Result<()> {
    let t=now()?;
    q.fresh(t)?;
    let mut map=CONSUMED.get_or_init(Default::default).lock().map_err(|_|"lock")?;
    map.retain(|_,deadline|*deadline>t);
    ensure(!map.contains_key(&q.sid))?;
    map.insert(q.sid.clone(),q.issued+120);
    Ok(())
}

struct Receiver {
    q:Ticket, tls:ClientConnection, until:Instant,
    buf:Zeroizing<Vec<u8>>, display:String, count:u8,
    granted:Option<Grant>, saved:Vec<Device>, added:usize, stage:&'static str,
}
impl Receiver {
    fn new(q:Ticket,saved:u16)->Result<Self>{
        let t=now()?;
        q.fresh(t)?;
        let until=Instant::now()+Duration::from_secs(q.issued+120-t);
        let mut cfg=ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])?.dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned(q.pin.clone()))).with_no_client_auth();
        cfg.resumption=rustls::client::Resumption::disabled();
        cfg.enable_early_data=false;
        let tls=ClientConnection::new(Arc::new(cfg),"bwpair.local".try_into()?)?;
        let count=if q.mode=="receive" {
            ensure((1..=16).contains(&saved))?;
            saved as u8
        } else {0};
        let saved=if q.mode=="receive" {0} else {saved};
        let saved=(1..=16).filter(|i| saved & (1u16<<(i-1)) != 0).map(Device::fixture).collect();
        Ok(Self{q,tls,until,granted:None,buf:Zeroizing::new(Vec::new()),display:String::new(),count,
                saved,added:0,stage:"tls"})
    }
    fn live(&self)->Result<()> {ensure(Instant::now()<self.until)?;self.q.fresh(now()?)}
    fn request(&mut self)->Result<()>{
        ensure(self.stage=="tls" && !self.tls.is_handshaking() &&
            self.tls.protocol_version()==Some(rustls::ProtocolVersion::TLSv1_3) &&
            self.tls.alpn_protocol().is_none())?;
        check_leaf(&self.q,self.tls.peer_certificates().ok_or("peer")?)?;
        let id=self.tls.export_keying_material([0;4],b"EXPORTER-BWPair-Display-v1",Some(&self.q.sid_bytes()?))?;
        self.live()?;
        let b=if self.q.mode=="receive" {
            wire(&self.q,1,"request",json!({"token":self.q.token,"count":self.count}))?
        } else {wire(&self.q,1,"request",json!({"token":self.q.token}))?};
        self.tls.writer().write_all(&b)?;
        self.q.token.zeroize();
        self.display=hex(&id).to_uppercase();
        self.stage="request";
        Ok(())
    }
    fn message(&mut self,raw:&[u8])->Result<()>{
        self.live()?;
        let seq=match self.stage {"request"=>2,"pending"|"accepted"=>3,"posted"=>4,_=>return Err("order".into())};
        if let Ok(f)=serde_json::from_slice::<Frame<End>>(&raw[4..]) {
            ensure(f.v==1 && f.sid==self.q.sid && f.seq==seq && matches!(f.kind.as_str(),"cancel"|"error"))?;
            self.stage=match f.body.reason.as_str(){
                "saveFailed" if self.q.mode=="receive"=>"saveFailed",
                "expired"=>"expired","cancelled"=>"cancelled","invalid"=>"invalid","conflict"=>"conflict",
                _=>return Err("reason".into())
            };
            return Ok(())
        }
        if self.q.mode=="receive" {
            ensure(self.buf.is_empty())?;
            match seq {
                2=>{
                    let a:Pending=read_frame(&mut &raw[..],&self.q,2,"accept")?;
                    ensure(a.count==self.count)?;
                    self.stage="accepted";
                }
                4=>{
                    let r:Committed=read_frame(&mut &raw[..],&self.q,4,"result")?;
                    ensure(r.status=="committed" &&
                        r.added.checked_add(r.skipped)==Some(usize::from(self.count)))?;
                    self.added=r.added;
                    self.stage="received";
                }
                _=>return Err("order".into())
            }
            return Ok(())
        }
        if seq==2 {
            let p:Pending=read_frame(&mut &raw[..],&self.q,2,"pending")?;
            ensure((1..=16).contains(&p.count))?;
            self.count=p.count;
            self.stage="pending";
            return Ok(())
        }
        let g:Grant=read_frame(&mut &raw[..],&self.q,3,"grant")?;
        if self.q.mode=="live" {
            if valid_live(&g.devices,self.count) {
                self.granted=Some(g);
                self.stage="approved";
            } else {
                self.stage="invalid";
                self.tls.writer().write_all(&wire(&self.q,4,"error",json!({"reason":"invalid"}))?)?;
            }
            return Ok(())
        }
        let (saved,added)=match merge(&self.saved,self.count,g.devices) {
            Ok(pair)=>pair,
            Err(err)=>{
                self.stage=if err.to_string()=="conflict" {"conflict"} else {"invalid"};
                self.tls.writer().write_all(&wire(&self.q,4,"error",json!({"reason":self.stage}))?)?;
                return Ok(())
            }
        };
        self.live()?;
        self.saved=saved; self.added=added;
        self.tls.writer().write_all(&wire(&self.q,4,"result",json!({"status":"committed",
            "added":added,"skipped":usize::from(self.count)-added}))?)?;
        self.stage="committed";
        Ok(())
    }
    fn step(&mut self,mut input:&[u8])->Result<Vec<u8>>{
        self.live()?;
        ensure(matches!(self.stage,"tls"|"request"|"pending"|"accepted"|"posted"))?;
        while !input.is_empty(){
            ensure(self.tls.read_tls(&mut input)?>0)?;
            let state=self.tls.process_new_packets()?;
            let n=state.plaintext_bytes_to_read();
            if self.stage=="tls" && !self.tls.is_handshaking() {
                ensure(n==0)?;
                self.request()?;
            }
            if n>0 {
                let offset=self.buf.len();
                ensure(offset+n<=65540+16384)?;
                self.buf.resize(offset+n,0);
                self.tls.reader().read_exact(&mut self.buf[offset..])?;
                while self.buf.len()>=4 {
                    let length=u32::from_be_bytes(self.buf[..4].try_into()?) as usize;
                    ensure((1..=65536).contains(&length))?;
                    if self.buf.len()<length+4 {break}
                    let frame=Zeroizing::new(self.buf.drain(..length+4).collect::<Vec<_>>());
                    if self.stage=="pending" {ensure(self.buf.is_empty())?;}
                    self.message(&frame)?;
                }
            }
            ensure(!state.peer_has_closed() || matches!(self.stage,"cancelled"|"expired"|"invalid"|"conflict"|"received"|"saveFailed"))?;
        }
        self.drain()
    }
    // User confirmation is the sole path to this transition. Borrow the
    // original canonical Swift JSON. Do not copy codes into an owned Value.
    fn send_selected(&mut self, data:&[u8])->Result<Vec<u8>> {
        self.live()?;
        ensure(self.q.mode=="receive" && self.stage=="accepted" && self.buf.is_empty())?;
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Row<'a> {
            name:std::borrow::Cow<'a,str>,model:std::borrow::Cow<'a,str>,
            sn:&'a str,ip:&'a str,code:&'a str,
        }
        let rows:Vec<Row<'_>>=serde_json::from_slice(data)?;
        ensure(rows.len()==usize::from(self.count))?;
        for (i,d) in rows.iter().enumerate() {
            ensure(!d.name.trim().is_empty() && d.name.chars().count()<=32 && !d.name.chars().any(char::is_control)
                && !d.model.trim().is_empty() && d.model.chars().count()<=64 && !d.model.chars().any(char::is_control)
                && (10..=24).contains(&d.sn.len()) && d.sn.bytes().all(|x|x.is_ascii_uppercase() || x.is_ascii_digit())
                && !d.sn.starts_with("SIMULATED") && d.code.len()==8 && d.code.bytes().all(|x|x.is_ascii_alphanumeric())
                && d.ip.parse::<Ipv4Addr>().is_ok_and(|ip|ip.is_private() && ip.to_string()==d.ip)
                && !rows[..i].iter().any(|p|p.ip==d.ip || p.sn==d.sn))?;
        }
        let mut frame=Zeroizing::new(Vec::with_capacity(data.len()+160));
        frame.extend([0u8;4]);
        write!(&mut *frame,r#"{{"v":1,"sid":"{}","seq":3,"type":"grant","body":{{"devices":"#,self.q.sid)?;
        frame.extend_from_slice(data);
        frame.extend_from_slice(b"}}");
        let n=frame.len()-4;
        ensure(n<=65536)?;
        frame[..4].copy_from_slice(&(n as u32).to_be_bytes());
        self.live()?;
        self.stage="posted";
        self.tls.writer().write_all(&frame)?;
        self.drain()
    }
    fn finish_live(&mut self,added:i32)->Result<Vec<u8>> {
        ensure(self.q.mode=="live" && self.stage=="approved" && self.granted.is_none())?;
        self.live()?;
        if added<0 {
            let reason=if added == -2 {"conflict"} else {"invalid"};
            self.tls.writer().write_all(&wire(&self.q,4,"error",json!({"reason":reason}))?)?;
            self.stage=reason;
        } else {
            ensure(added<=i32::from(self.count))?;
            self.tls.writer().write_all(&wire(&self.q,4,"result",json!({"status":"committed",
                "added":added,"skipped":i32::from(self.count)-added}))?)?;
            self.stage="committed";
        }
        self.drain()
    }
    fn drain(&mut self)->Result<Vec<u8>>{
        let mut out=vec![];
        while self.tls.wants_write(){ensure(self.tls.write_tls(&mut out)?>0)?;}
        Ok(out)
    }
}

fn valid_live(devices:&[Device],count:u8)->bool {
    if devices.len()!=count as usize || !(1..=16).contains(&count) { return false }
    let mut previous=0u64;
    for d in devices {
        let Some(n)=d.name.strip_suffix(" 号机").and_then(|v|v.parse::<u64>().ok()) else {return false};
        if n<=previous || d.name!=format!("{n:02} 号机") || d.model.trim().is_empty() ||
           d.model.chars().count()>64 || d.model.chars().any(char::is_control) ||
           !(10..=24).contains(&d.sn.len()) || !d.sn.bytes().all(|b|b.is_ascii_uppercase() || b.is_ascii_digit()) ||
           d.sn.starts_with("SIMULATED") || d.code.len()!=8 || !d.code.bytes().all(|b|b.is_ascii_alphanumeric()) ||
           !d.ip.parse::<Ipv4Addr>().is_ok_and(|ip|ip.is_private() && ip.to_string()==d.ip) {return false}
        previous=n;
    }
    true
}

// No access to this initializer from paste or legacy pairing flows.
#[no_mangle]
pub unsafe extern "C" fn pd3_new(text:*const u8,n:usize,saved:u16,endpoint:*mut u8)->*mut std::ffi::c_void {
    open_ticket(text,n,saved,endpoint,"mock")
}
#[no_mangle]
pub unsafe extern "C" fn pd3_live_new(text:*const u8,n:usize,endpoint:*mut u8)->*mut std::ffi::c_void {
    open_ticket(text,n,0,endpoint,"live")
}
#[no_mangle]
pub unsafe extern "C" fn pd3_send_new(text:*const u8,n:usize,count:u16,endpoint:*mut u8)->*mut std::ffi::c_void {
    if !(1..=16).contains(&count) {return std::ptr::null_mut()}
    open_ticket(text,n,count,endpoint,"receive")
}
#[no_mangle]
pub unsafe extern "C" fn pd3_send_selected(p:*mut std::ffi::c_void,data:*const u8,n:usize,out:*mut u8,cap:usize)->usize {
    if p.is_null() || data.is_null() || out.is_null() || !(1..=32768).contains(&n) {return 0}
    let s=&mut *(p as *mut Receiver);
    if let Ok(b)=s.send_selected(std::slice::from_raw_parts(data,n)) {
        if b.len()<=cap { std::ptr::copy_nonoverlapping(b.as_ptr(),out,b.len());return b.len() }
    }
    s.stage="invalid";
    0
}
unsafe fn open_ticket(text:*const u8,n:usize,saved:u16,endpoint:*mut u8,mode:&str)->*mut std::ffi::c_void {
    let result=(||->Result<Receiver>{
        ensure(!text.is_null() && n<=4096 && !endpoint.is_null())?;
        let q=Ticket::parse_mode(std::slice::from_raw_parts(text,n),now()?,mode)?;
        consume(&q)?;
        let host=q.host.parse::<Ipv4Addr>()?.octets();
        std::ptr::copy_nonoverlapping(host.as_ptr(),endpoint,4);
        std::ptr::copy_nonoverlapping(q.port.to_be_bytes().as_ptr(),endpoint.add(4),2);
        let receiver=Receiver::new(q,saved)?;
        *endpoint.add(6)=(receiver.q.issued+120).saturating_sub(now()?).min(120) as u8;
        Ok(receiver)
    })();
    result.map(|s|Box::into_raw(Box::new(s)).cast()).unwrap_or(std::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn pd3_drop(p:*mut std::ffi::c_void) {
    if !p.is_null(){drop(Box::from_raw(p as *mut Receiver));}
}
#[no_mangle]
pub unsafe extern "C" fn pd3_step(p:*mut std::ffi::c_void,input:*const u8,n:usize,out:*mut u8,cap:usize)->usize{
    if p.is_null() || out.is_null() || n>16384 || (n>0 && input.is_null()) {return 0}
    let s=&mut *(p as *mut Receiver);
    let result=(||->Result<Vec<u8>>{
        let bytes=if n==0 {&[]} else {std::slice::from_raw_parts(input,n)};
        let data=s.step(bytes)?;
        Ok(serde_json::to_vec(&json!({"stage":s.stage,"display":s.display,"count":s.count,"added":s.added,
            "ids":s.saved.iter().map(|d|d.sn[9..].parse::<u8>().unwrap_or(0)).collect::<Vec<_>>(),
            "wire":B64.encode(data)}))?)
    })();
    if let Ok(b)=result {if b.len()<=cap {std::ptr::copy_nonoverlapping(b.as_ptr(),out,b.len());return b.len()}}
    s.stage="invalid";
    0
}

// Pull exactly once, only from a live authenticated grant. A separate call
// constructs the encrypted result only after the app's atomic Keychain write.
#[no_mangle]
pub unsafe extern "C" fn pd3_live_take(p:*mut std::ffi::c_void,out:*mut u8,cap:usize)->usize {
    if p.is_null() || out.is_null(){return 0}
    let s=&mut *(p as *mut Receiver);
    if s.stage!="approved" || s.q.mode!="live" || s.live().is_err(){return 0}
    let Some(mut g)=s.granted.take() else {return 0};
    let bytes=serde_json::to_vec(&g.devices);
    for d in &mut g.devices {d.sn.zeroize();d.code.zeroize();}
    let Ok(bytes)=bytes else {return 0};
    let b=Zeroizing::new(bytes);
    if b.len()>cap{return 0}
    std::ptr::copy_nonoverlapping(b.as_ptr(),out,b.len());b.len()
}
#[no_mangle]
pub unsafe extern "C" fn pd3_live_finish(p:*mut std::ffi::c_void,added:i32,out:*mut u8,cap:usize)->usize {
    if p.is_null() || out.is_null(){return 0}
    let s=&mut *(p as *mut Receiver);
    if let Ok(b)=s.finish_live(added) {
        if b.len()<=cap {std::ptr::copy_nonoverlapping(b.as_ptr(),out,b.len());return b.len()}
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pump_client(rx:&mut Receiver,s:&mut ServerConnection)->Result<()>{
        let mut to_server=rx.step(&[])?;
        for _ in 0..16 {
            let mut bytes=&to_server[..];
            while !bytes.is_empty(){ensure(s.read_tls(&mut bytes)?>0)?;s.process_new_packets()?;}
            let mut out=vec![];
            while s.wants_write(){ensure(s.write_tls(&mut out)?>0)?;}
            if out.is_empty(){return Ok(())}
            to_server.clear();
            for chunk in out.chunks(13){to_server.extend(rx.step(chunk)?);}
        }
        Err("stalled".into())
    }
    fn ready()->Result<(Desktop,Receiver)>{
        let mut pc=Desktop::new()?;
        let q=Ticket::parse(pc.ticket.encode()?.as_bytes(),now()?)?;
        let mut rx=Receiver::new(q,1<<3)?;
        pump_client(&mut rx,&mut pc.tls)?;
        let request:Request=read_frame(&mut pc.tls.reader(),&pc.ticket,1,"request")?;
        assert!(request.token==pc.ticket.token && rx.q.token.is_empty());
        let id=pc.tls.export_keying_material([0;4],b"EXPORTER-BWPair-Display-v1",Some(&pc.ticket.sid_bytes()?))?;
        assert!(rx.display==hex(&id).to_uppercase());
        Ok((pc,rx))
    }
    #[test] fn live_gate_and_atomic_receipt()->Result<()> {
        for outcome in [1,0,-1,-2] {
            let mut pc=Desktop::new()?;
            assert!(Ticket::parse_mode(pc.ticket.encode()?.as_bytes(),now()?,"live").is_err());
            pc.ticket.mode="live".into();
            let ticket=pc.ticket.encode()?;
            assert!(Ticket::parse(ticket.as_bytes(),now()?).is_err());
            let q=Ticket::parse_mode(ticket.as_bytes(),now()?,"live")?;
            let mut rx=Receiver::new(q,0)?;
            pump_client(&mut rx,&mut pc.tls)?;
            let req:Request=read_frame(&mut pc.tls.reader(),&pc.ticket,1,"request")?;
            assert!(req.token==pc.ticket.token);
            let mut app_bytes=[0u8;2048];
            let ptr=std::ptr::from_mut(&mut rx).cast();
            assert_eq!(unsafe{pd3_live_take(ptr,app_bytes.as_mut_ptr(),2048)},0);
            pc.tls.writer().write_all(&wire(&pc.ticket,2,"pending",json!({"count":1}))?)?;
            pump_client(&mut rx,&mut pc.tls)?;
            assert!(rx.finish_live(1).is_err() && rx.granted.is_none());
            let mut device=Device::fixture(28);
            device.sn="SYNTHETIC0028".into();
            device.ip="192.168.17.28".into();
            pc.tls.writer().write_all(&wire(&pc.ticket,3,"grant",json!({"devices":[device]}))?)?;
            pump_client(&mut rx,&mut pc.tls)?;
            assert!(!rx.tls.wants_write() && rx.stage=="approved");
            assert!(rx.finish_live(1).is_err());
            let n=unsafe{pd3_live_take(ptr,app_bytes.as_mut_ptr(),2048)};
            let entries:Vec<Device>=serde_json::from_slice(&app_bytes[..n])?;
            assert!(entries==[device]);
            assert_eq!(unsafe{pd3_live_take(ptr,app_bytes.as_mut_ptr(),2048)},0);
            let data=rx.finish_live(outcome)?;
            let mut raw=&data[..];
            while !raw.is_empty(){ensure(pc.tls.read_tls(&mut raw)?>0)?;pc.tls.process_new_packets()?;}
            if outcome>=0 {
                let result:Committed=read_frame(&mut pc.tls.reader(),&pc.ticket,4,"result")?;
                assert!(result.added==outcome as usize && result.added+result.skipped==1);
            } else {
                let e=read_frame_error(&mut pc.tls.reader())?;
                assert!(e.reason==if outcome == -2 {"conflict"} else {"invalid"});
            }
            assert!(rx.finish_live(outcome).is_err());
        }
        Ok(())
    }
    #[test] fn live_validation() {
        let mut d=Device::fixture(1);
        assert!(!valid_live(&[d.clone()],1));
        d.sn="SYNTHETIC0123".into();
        assert!(valid_live(&[d.clone()],1));
        assert!(!valid_live(&[d.clone(),d.clone()],2));
        d.code="tooShort!".into();
        assert!(!valid_live(&[d],1));
    }
    #[test] fn stream_split_and_coalesced()->Result<()>{
        for separate in [true,false] {
            let (mut pc,mut rx)=ready()?;
            pc.tls.writer().write_all(&wire(&pc.ticket,2,"pending",json!({"count":3}))?)?;
            if separate {
                pump_client(&mut rx,&mut pc.tls)?;
                assert!(rx.stage=="pending" && rx.saved.len()==1);
            }
            let items=[1,4,16].map(Device::fixture);
            let g=wire(&pc.ticket,3,"grant",json!({"devices":items}))?;
            pc.tls.writer().write_all(&g[..2])?;
            if separate {pump_client(&mut rx,&mut pc.tls)?;}
            pc.tls.writer().write_all(&g[2..])?;
            pump_client(&mut rx,&mut pc.tls)?;
            let r:Committed=read_frame(&mut pc.tls.reader(),&pc.ticket,4,"result")?;
            assert!(r.status=="committed" && r.added==2 && r.skipped==1 && rx.saved.len()==3);
            assert!(rx.step(&[]).is_err());
        }
        Ok(())
    }
    #[test] fn pin_and_expiry()->Result<()>{
        let mut pc=Desktop::new()?;
        let mut q=Ticket::parse(pc.ticket.encode()?.as_bytes(),now()?)?;
        consume(&q)?;
        assert!(consume(&q).is_err());
        q.pin=hex(&[0;32]);
        let mut rx=Receiver::new(q,0)?;
        assert!(pump_client(&mut rx,&mut pc.tls).is_err());
        assert!(rx.stage=="tls" && !rx.q.token.is_empty());
        let (mut pc,mut rx)=ready()?;
        rx.until=Instant::now();
        assert!(pump_client(&mut rx,&mut pc.tls).is_err());
        Ok(())
    }
    #[test] fn cancel_wrong_order_and_bad_grant()->Result<()>{
        for case in 0..3 {
            let (mut pc,mut rx)=ready()?;
            if case!=1 {pc.tls.writer().write_all(&wire(&pc.ticket,2,"pending",json!({"count":1}))?)?;}
            if case==0 {
                pc.tls.writer().write_all(&wire(&pc.ticket,3,"cancel",json!({"reason":"cancelled"}))?)?;
                pump_client(&mut rx,&mut pc.tls)?;
                assert!(rx.stage=="cancelled");
            } else {
                let mut item=Device::fixture(1);
                item.code="BADTEST1".into();
                pc.tls.writer().write_all(&wire(&pc.ticket,3,"grant",json!({"devices":[item]}))?)?;
                if case==1 {assert!(pump_client(&mut rx,&mut pc.tls).is_err());}
                else {
                    pump_client(&mut rx,&mut pc.tls)?;
                    let e:End=read_frame_error(&mut pc.tls.reader())?;
                    assert!(rx.stage=="invalid" && e.reason=="invalid");
                }
            }
            assert!(rx.saved==[Device::fixture(4)]);
        }
        Ok(())
    }
    fn read_frame_error(reader:&mut impl Read)->Result<End>{
        let mut len=[0;4];reader.read_exact(&mut len)?;
        let mut buf=vec![0;u32::from_be_bytes(len) as usize];reader.read_exact(&mut buf)?;
        let f:Frame<End>=serde_json::from_slice(&buf)?;
        ensure(f.seq==4 && f.kind=="error")?;Ok(f.body)
    }
}

#[cfg(test)]
#[test]
fn public_vectors()->Result<()> {
    let q=Ticket{v:1,mode:"mock".into(),host:"192.168.17.2".into(),port:50321,
        sid:hex(&(0u8..16).collect::<Vec<_>>()),token:hex(&(16u8..48).collect::<Vec<_>>()),
        pin:hex(&(48u8..80).collect::<Vec<_>>()),issued:1800000000};
    let invitation=q.encode()?;
    Ticket::parse(invitation.as_bytes(),1800000010)?;
    let frames=[
        Zeroizing::new(invitation.as_bytes().to_vec()),
        wire(&q,1,"request",json!({"token":q.token}))?,
        wire(&q,2,"pending",json!({"count":3}))?,
        wire(&q,3,"grant",json!({"devices":([1,4,16].map(Device::fixture))}))?,
        wire(&q,4,"result",json!({"status":"committed","added":2,"skipped":1}))?,
    ];
    let expected=[
        (360,"74978e8830f384da3472d003b9c895b9786d7e01730c7920e43c345f6f2fd18c"),
        (161,"a1e3fea4bbac645b471d5843b9ea34368920376329b1cb1d27d0ba140c4d75bd"),
        (96,"225dd8b6388d23a4013e874126ece1cf2f07757876badbf14205da6a4194caff"),
        (379,"dac94c0204cc050b35b746c7c1fed565476e943a8e8b98c06e63565724fe3685"),
        (128,"96efe99e702dee0a68ee58d9b7fd2257fbf619aeda162b72ec5611f185dabe52"),
    ];
    for (frame,(length,hash)) in frames.iter().zip(expected) {
        assert_eq!(frame.len(),length);
        assert_eq!(hex(digest(&SHA256,frame).as_ref()),hash);
    }
    Ok(())
}
