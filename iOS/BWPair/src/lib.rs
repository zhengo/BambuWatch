//! BWPair/1 fixture sender. The only FFI inputs are a session id, a code,
//! encrypted TLS records and an explicit confirmation. No printer store.
use std::{io::{Read, Write},num::NonZeroU32,sync::Arc};
use base64::{Engine,engine::general_purpose::STANDARD as B64};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use spake2plus::{Context,P256Sha256 as Suite,ProverSecret,Verifier,VerifierConfirming,ShareP,ConfirmP};
use rustls::{ServerConfig,ServerConnection,pki_types::PrivatePkcs8KeyDer};
use rcgen::{CertificateParams,KeyPair,ExtendedKeyUsagePurpose,KeyUsagePurpose,IsCa};
use ring::pbkdf2;
use zeroize::{Zeroize,Zeroizing};
type Result<T> = std::result::Result<T,Box<dyn std::error::Error>>;
const P:&[u8]=b"BWPair/1/windows";
const V:&[u8]=b"BWPair/1/ios";
fn ensure(ok:bool)->Result<()> {if ok {Ok(())} else {Err("invalid".into())}}
fn hex(bytes:&[u8])->String {bytes.iter().map(|b|format!("{b:02x}")).collect()}
fn kdf(pin:&[u8],sid:&[u8])->Zeroizing<[u8;80]> {
    let mut data=Zeroizing::new(Vec::with_capacity(96));
    for v in [pin,P,V] { data.extend_from_slice(&(v.len() as u64).to_le_bytes());data.extend_from_slice(v); }
    let mut out=Zeroizing::new([0;80]);
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256,NonZeroU32::new(100000).unwrap(),sid,&data,&mut out[..]);
    out
}
fn context(sid:&[u8],hint:&[u8],binding:&[u8])->Vec<u8> {
    [b"BWPair/1/ios-to-windows".as_slice(),sid,hint,binding].concat()
}
fn server()->Result<(ServerConnection,rustls::pki_types::CertificateDer<'static>)>{
    let key=KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?;
    let mut params=CertificateParams::new(vec!["bwpair.local".into()])?;
    let now=time::OffsetDateTime::now_utc();
    params.not_before=now-time::Duration::seconds(60);
    params.not_after=now+time::Duration::seconds(180);
    params.is_ca=IsCa::ExplicitNoCa;
    params.key_usages=vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages=vec![ExtendedKeyUsagePurpose::ServerAuth];
    let cert=params.self_signed(&key)?;
    let mut cfg=ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth().with_single_cert(vec![cert.der().clone()],PrivatePkcs8KeyDer::from(key.serialize_der()).into())?;
    cfg.session_storage=Arc::new(rustls::server::NoServerSessionStorage{});
    cfg.send_tls13_tickets=0;
    cfg.max_early_data_size=0;
    Ok((ServerConnection::new(Arc::new(cfg))?,cert.der().clone()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame<T>{v:u8,sid:String,seq:u8,#[serde(rename="type")]kind:String,body:T}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Share {#[serde(rename="X")]x:String}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {#[serde(rename="confirmP")]proof:String}
#[derive(Deserialize,Serialize,Clone)]
#[serde(deny_unknown_fields)]
struct Choice {id:String,action:String}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Accept {selection:Vec<Choice>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {status:String,added:usize,updated:usize,skipped:usize}
struct Session {
    tls:ServerConnection,sid:[u8;16],code:Zeroizing<[u8;12]>,buf:Vec<u8>,
    auth:Option<VerifierConfirming<Suite>>,seq:u8,ids:[String;2],chosen:Vec<Choice>,display:String,
}
impl Session {
    fn new(sid:[u8;16],code:[u8;12])->Result<Self>{
        ensure(code.iter().all(u8::is_ascii_digit))?;
        Ok(Self{tls:server()?.0,sid,code:Zeroizing::new(code),buf:vec![],auth:None,seq:1,
            ids:std::array::from_fn(|_|hex(&rand::random::<[u8;16]>())),chosen:vec![],display:String::new()})
    }
    fn parse<T:serde::de::DeserializeOwned>(&self,raw:&[u8],kind:&str)->Result<T>{
        let f:Frame<T>=serde_json::from_slice(raw)?;
        ensure(f.v==1 && f.sid==hex(&self.sid) && f.seq==self.seq && f.kind==kind)?;
        Ok(f.body)
    }
    fn send(&mut self,kind:&str,body:Value)->Result<()>{
        let b=serde_json::to_vec(&json!({"v":1,"sid":hex(&self.sid),"seq":self.seq,"type":kind,"body":body}))?;
        self.tls.writer().write_all(&(b.len() as u32).to_be_bytes())?;
        self.tls.writer().write_all(&b)?;
        self.seq+=1;
        Ok(())
    }
    fn message(&mut self,raw:&[u8])->Result<()> {
        match self.seq {
            1=>{
                ensure(self.tls.server_name()==Some("bwpair.local") && self.tls.alpn_protocol().is_none())?;
                let input:Share=self.parse(raw,"shareP")?;
                let share=ShareP::<Suite>::from_bytes(&B64.decode(input.x)?).map_err(|_|"invalid")?;
                let binding=self.tls.export_keying_material([0u8;32],b"EXPORTER-Channel-Binding",Some(&[]))?;
                let data=context(&self.sid,&self.code[..4],&binding);
                let secret=ProverSecret::<Suite>::from_pbkdf_output(&kdf(&self.code[4..],&self.sid)[..]).map_err(|_|"invalid")?;
                self.code.zeroize();
                let ctx=Context{context:&data,prover_id:P,verifier_id:V};
                let (verifier,y)=Verifier::start(&secret.verifier_record(),&ctx,&mut rand::rng());
                let (session,tag)=verifier.receive(&share).map_err(|_|"invalid")?;
                self.auth=Some(session);
                self.seq=2;
                self.send("shareV",json!({"Y":B64.encode(y.as_bytes()),"confirmV":B64.encode(tag.as_bytes())}))?;
            }
            3=>{
                let proof:Proof=self.parse(raw,"confirmP")?;
                let tag=ConfirmP::from_bytes(&B64.decode(proof.proof)?).map_err(|_|"invalid")?;
                self.auth.take().ok_or("invalid")?.finish(&tag).map_err(|_|"invalid")?;
                self.display=hex(&self.tls.export_keying_material([0u8;4],b"EXPORTER-BWPair-Display-v1",Some(&self.sid))?).to_uppercase();
                self.seq=4;
                let items:Vec<_>=self.ids.iter().enumerate().map(|(i,id)|json!({
                    "id":id,"name":format!("模拟设备 {}",i+1),"model":"H2D Pro",
                    "sn":format!("SIMULATED000{}",i+1),"ip":format!("10.0.0.{}",i+1)
                })).collect();
                self.send("offer",json!({"items":items}))?;
            }
            5=>{
                let a:Accept=self.parse(raw,"accept")?;
                ensure((1..=2).contains(&a.selection.len()))?;
                let mut next=0;
                for c in &a.selection {
                    let pos=self.ids.iter().position(|id|*id==c.id).ok_or("unknown")?;
                    ensure(pos>=next && matches!(c.action.as_str(),"add"|"update"|"replaceAccess"))?;
                    next=pos+1;
                }
                self.chosen=a.selection;
                self.seq=6;
            }
            7=>{
                let r:Receipt=self.parse(raw,"result")?;
                let n=self.chosen.iter().filter(|c|c.action=="add").count();
                ensure(r.status=="committed" && r.added==n && r.updated==self.chosen.len()-n && r.skipped==2-self.chosen.len())?;
                self.seq=8;
            }
            _=>return Err("unexpected".into())
        }
        Ok(())
    }
    fn confirm(&mut self)->Result<()>{
        ensure(self.seq==6 && self.buf.is_empty())?;
        let entries:Vec<_>=self.chosen.iter().map(|c|{
            let mut e=json!({"id":c.id,"action":c.action});
            if c.action!="update" { e["accessCode"]=json!("TESTONLY"); }
            e
        }).collect();
        self.send("grant",json!({"entries":entries}))
    }
    fn input(&mut self,mut bytes:&[u8])->Result<()> {
        while !bytes.is_empty() {
            ensure(self.tls.read_tls(&mut bytes)?>0)?;
            let state=self.tls.process_new_packets()?;
            if state.plaintext_bytes_to_read()>0 {
                let n=state.plaintext_bytes_to_read();
                let offset=self.buf.len();
                ensure(offset+n<=65540)?;
                self.buf.resize(offset+n,0);
                self.tls.reader().read_exact(&mut self.buf[offset..])?;
                if self.buf.len()>=4 {
                    let len=u32::from_be_bytes(self.buf[..4].try_into()?) as usize;
                    ensure((1..=65536).contains(&len) && self.buf.len()<=len+4)?;
                    if self.buf.len()==len+4 {
                        let data=std::mem::take(&mut self.buf);
                        self.message(&data[4..])?;
                    }
                }
            }
            ensure(!state.peer_has_closed() || self.seq==8)?;
        }
        Ok(())
    }
    fn output(&mut self)->Result<Vec<u8>> {
        let mut bytes=vec![];
        while self.tls.wants_write(){ensure(self.tls.write_tls(&mut bytes)?>0)?;}
        Ok(bytes)
    }
}

// C ABI: Swift serializes these calls and exclusively owns the opaque pointer.
#[no_mangle]
pub unsafe extern "C" fn bw_new(sid:*const u8,code:*const u8)->*mut std::ffi::c_void {
    let r=Session::new(*(sid as *const [u8;16]),*(code as *const [u8;12]));
    r.map(|s|Box::into_raw(Box::new(s)).cast()).unwrap_or(std::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn bw_drop(p:*mut std::ffi::c_void) { drop(Box::from_raw(p as *mut Session)); }
#[no_mangle]
pub unsafe extern "C" fn bw_step(p:*mut std::ffi::c_void,input:*const u8,n:usize,out:*mut u8,cap:usize)->usize {
    let s=&mut *(p as *mut Session);
    let result=(|| ->Result<Vec<u8>>{
        if n==0 {s.confirm()?} else {s.input(std::slice::from_raw_parts(input,n))?}
        let data=s.output()?;
        let choices:Vec<_>=s.chosen.iter().map(|c| json!({"number":if c.id==s.ids[0]{1}else{2},"action":c.action})).collect();
        Ok(serde_json::to_vec(&json!({"seq":s.seq,"wire":B64.encode(data),"display":s.display,"choices":choices}))?)
    })();
    if let Ok(b)=result {if b.len()<=cap {std::ptr::copy_nonoverlapping(b.as_ptr(),out,b.len());return b.len()}}
    0
}

#[cfg(test)] mod tests;

mod pd3;
