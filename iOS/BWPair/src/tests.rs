use super::*;
use rustls::{ClientConfig,ClientConnection,RootCertStore};
use spake2plus::{Prover,ShareV,ConfirmV};

fn drive(s:&mut Session,c:&mut ClientConnection)->Result<()>{
    for _ in 0..20 {
        let mut wire=vec![];
        while c.wants_write(){c.write_tls(&mut wire)?;}
        for chunk in wire.chunks(37) { s.input(chunk)?; }
        let back=s.output()?;
        if back.is_empty() && wire.is_empty() {return Ok(())}
        let mut bytes=&back[..];
        while !bytes.is_empty(){ensure(c.read_tls(&mut bytes)?>0)?;c.process_new_packets()?;}
    }
    Err("stalled".into())
}
fn read(c:&mut ClientConnection)->Result<Value>{
    let mut n=[0;4];c.reader().read_exact(&mut n)?;
    let mut buf=vec![0;u32::from_be_bytes(n) as usize];c.reader().read_exact(&mut buf)?;
    Ok(serde_json::from_slice(&buf)?)
}
fn send(s:&mut Session,c:&mut ClientConnection,kind:&str,body:Value)->Result<()>{
    let data=serde_json::to_vec(&json!({"v":1,"sid":hex(&s.sid),"seq":s.seq,"type":kind,"body":body}))?;
    c.writer().write_all(&(data.len() as u32).to_be_bytes())?;
    c.writer().write_all(&data)?;
    drive(s,c)
}
fn pair(pin:&[u8],bad_binding:bool,bad_proof:bool)->Result<(Session,ClientConnection)>{
    let sid=std::array::from_fn(|i|i as u8);
    let mut s=Session::new(sid,*b"001200345678")?;
    let (tls,cert)=server()?;s.tls=tls;
    let mut roots=RootCertStore::empty();roots.add(cert)?;
    let cfg=ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])?.with_root_certificates(roots).with_no_client_auth();
    let mut c=ClientConnection::new(Arc::new(cfg),"bwpair.local".try_into()?)?;
    drive(&mut s,&mut c)?;
    assert!(!c.is_handshaking());
    let mut b=c.export_keying_material([0u8;32],b"EXPORTER-Channel-Binding",Some(&[]))?;
    if bad_binding { b[0]^=1; }
    let data=context(&sid,b"0012",&b);
    let ctx=Context{context:&data,prover_id:P,verifier_id:V};
    let secret=ProverSecret::<Suite>::from_pbkdf_output(&kdf(pin,&sid)[..]).unwrap();
    let (prover,x)=Prover::start(&secret,&ctx,&mut rand::rng());
    send(&mut s,&mut c,"shareP",json!({"X":B64.encode(x.as_bytes())}))?;
    let f=read(&mut c)?;
    assert_eq!(f["type"],"shareV");
    let y=ShareV::from_bytes(&B64.decode(f["body"]["Y"].as_str().unwrap())?).unwrap();
    let tag=ConfirmV::from_bytes(&B64.decode(f["body"]["confirmV"].as_str().unwrap())?).unwrap();
    let (proof,_)=prover.receive(&y).unwrap().finish(&tag).map_err(|_|"reject")?;
    let mut p=proof.as_bytes().to_vec();
    if bad_proof {p[1]^=1;}
    send(&mut s,&mut c,"confirmP",json!({"confirmP":B64.encode(p)}))?;
    assert_eq!(s.display,hex(&c.export_keying_material([0;4],b"EXPORTER-BWPair-Display-v1",Some(&sid))?).to_uppercase());
    let offer=read(&mut c)?;
    assert_eq!(offer["type"],"offer");
    assert!(!offer.to_string().contains("accessCode"));
    Ok((s,c))
}
#[test] fn handshake_and_approval()->Result<()> {
    let (mut s,mut c)=pair(b"00345678",false,false)?;
    assert!(s.confirm().is_err());
    let items=json!([{"id":s.ids[0],"action":"add"},{"id":s.ids[1],"action":"update"}]);
    send(&mut s,&mut c,"accept",json!({"selection":items}))?;
    assert!(s.output()?.is_empty());
    s.confirm()?;drive(&mut s,&mut c)?;
    let grant=read(&mut c)?;
    assert_eq!(grant["body"]["entries"][0]["accessCode"],"TESTONLY");
    assert!(grant["body"]["entries"][1].get("accessCode").is_none());
    send(&mut s,&mut c,"result",json!({"added":1,"updated":1,"skipped":0,"status":"committed"}))?;
    assert_eq!(s.seq,8);
    Ok(())
}
#[test] fn fail_closed() {
    assert!(pair(b"00345679",false,false).is_err());
    assert!(pair(b"00345678",true,false).is_err());
    assert!(pair(b"00345678",false,true).is_err());
    let (mut s,mut c)=pair(b"00345678",false,false).unwrap();
    let items=json!([{"id":s.ids[1],"action":"add"},{"id":s.ids[0],"action":"update"}]);
    assert!(send(&mut s,&mut c,"accept",json!({"selection":items})).is_err());
}
#[test] fn windows_fixture(){
    let sid=std::array::from_fn::<_,16,_>(|i|i as u8);
    assert_eq!(hex(ring::digest::digest(&ring::digest::SHA256,&kdf(b"00345678",&sid)[..]).as_ref()),
        "1497e2aeef35a9c01fac188cc07c172ce732d12a4b5b992bc80c30485a53fb56");
}
