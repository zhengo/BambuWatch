// MQTT 3.1.1 client restricted to subscription, ping and disconnect.
// There is deliberately no PUBLISH operation or command topic.
use crate::{
    status::Reading,
    store::{self, Device},
    tls,
};
use std::{
    io::{self, BufRead, Read, Write},
    net::Shutdown,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
pub type Cancel = Arc<AtomicBool>;
pub type Update = Result<Reading, String>;
fn field(v: &mut Vec<u8>, b: &[u8]) {
    v.extend((b.len() as u16).to_be_bytes());
    v.extend(b);
}
fn packet(s: &mut impl Write, kind: u8, data: &[u8]) -> io::Result<()> {
    let mut b = vec![kind];
    let mut len = data.len();
    loop {
        let n = (len % 128) as u8;
        len /= 128;
        b.push(if len > 0 { n | 128 } else { n });
        if len == 0 {
            break;
        }
    }
    b.extend(data);
    let r = s.write_all(&b).and_then(|_| s.flush());
    if kind == 16 {
        store::wipe(&mut b)
    }
    r
}
fn byte(s: &mut impl Read) -> io::Result<u8> {
    let mut b = [0u8];
    s.read_exact(&mut b)?;
    Ok(b[0])
}
fn message(s: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let k = byte(s)?;
    let mut n = 0usize;
    for i in 0..4 {
        let b = byte(s)?;
        n |= ((b & 127) as usize) << (7 * i);
        if n > 512 * 1024 {
            break;
        }
        if b < 128 {
            let mut data = vec![0u8; n];
            s.read_exact(&mut data)?;
            return Ok((k, data));
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "异常的 MQTT 数据长度",
    ))
}
fn connection(s: &mut (impl Read + Write), sn: &str, pass: &[u8]) -> io::Result<String> {
    let mut req = b"\0\x04MQTT\x04\xc2\0\x1e".to_vec();
    let client = format!(
        "bw{:x}{}",
        std::process::id(),
        sn.chars().rev().take(8).collect::<String>()
    );
    field(&mut req, client.as_bytes());
    field(&mut req, b"bblp");
    field(&mut req, pass);
    let sent = packet(s, 0x10, &req);
    store::wipe(&mut req);
    sent?;
    match message(s)? {
        (32, ack) if ack == [0, 0] => {}
        (32, ack) if matches!(ack.get(1), Some(4 | 5)) => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "请核对访问码和设备授权",
            ));
        }
        _ => return Err(io::Error::other("打印机暂时拒绝连接")),
    }
    let topic = format!("device/{sn}/report");
    let mut req = vec![0, 1];
    field(&mut req, topic.as_bytes());
    req.push(0);
    packet(s, 0x82, &req)?;
    Ok(topic)
}
fn payload<'a>(kind: u8, b: &'a [u8], topic: &str) -> Option<&'a [u8]> {
    if kind >> 4 != 3 || kind & 6 != 0 {
        return None;
    }
    let n = u16::from_be_bytes(b.get(..2)?.try_into().ok()?) as usize;
    if b.get(2..2 + n)? != topic.as_bytes() {
        return None;
    }
    b.get(2 + n..)
}
fn session(
    d: &Device,
    stop: &AtomicBool,
    reading: &mut Reading,
    send: &mut impl FnMut(Update),
) -> io::Result<()> {
    let mut s = tls::connect(d.ip, &d.sn).map_err(|e| {
        if e.kind() == io::ErrorKind::PermissionDenied {
            io::Error::other("证书验证或加密连接失败，请核对 IP 和序列号")
        } else {
            io::Error::other("无法连接，正在重试。请检查设备和局域网")
        }
    })?;
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let mut pass = store::crypt(&d.protected, false)
        .map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "请在本机重新填写访问码"))?;
    let result = connection(&mut s, &d.sn, &pass);
    store::wipe(&mut pass);
    let topic = result?;
    s.get_ref().set_read_timeout(Some(Duration::from_secs(5)))?;
    let res = listen(&mut s, &topic, stop, reading, send);
    let _ = packet(&mut s, 0xe0, &[]);
    let _ = s.get_ref().shutdown(Shutdown::Both);
    res
}
fn listen(
    mut s: impl BufRead + Write,
    topic: &str,
    stop: &AtomicBool,
    r: &mut Reading,
    send: &mut impl FnMut(Update),
) -> io::Result<()> {
    let mut last = Instant::now();
    let mut ping = Instant::now();
    let mut ack = false;
    let mut wait = false;
    while !stop.load(Ordering::Relaxed) {
        if ping.elapsed().as_secs() >= 12 {
            if wait {
                return Err(io::Error::other("设备心跳超时，正在重连"));
            }
            packet(&mut s, 0xc0, &[])?;
            ping = Instant::now();
            wait = true;
        }
        if last.elapsed().as_secs() >= 40 {
            return Err(io::Error::other("未收到打印状态，正在重新订阅"));
        }
        // Observe TLS-buffered data before waiting for more socket traffic.
        match s.fill_buf() {
            Ok([]) => break,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
            _ => {}
        }
        let (k, data) = message(&mut s)?;
        match k {
            0x90 => {
                if data != [0, 1, 0] {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "订阅被拒绝，请检查设备的局域网权限",
                    ));
                }
                ack = true;
            }
            0xd0 => wait = false,
            _ => {
                if let Some(bytes) = payload(k, &data, topic) {
                    if ack && r.update(bytes) {
                        last = Instant::now();
                        send(Ok(r.clone()));
                    }
                }
            }
        }
    }
    Err(io::Error::other("连接中断，正在重连"))
}
pub fn spawn(
    device: Device,
    mut reading: Reading,
    mut send: impl FnMut(Update) + Send + 'static,
) -> Cancel {
    let flag = Cancel::default();
    let stop = flag.clone();
    thread::spawn(move || {
        let mut pause = 2;
        while !stop.load(Ordering::Relaxed) {
            let mut got = false;
            let err = session(&device, &stop, &mut reading, &mut |v| {
                got = true;
                send(v)
            });
            if stop.load(Ordering::Relaxed) {
                break;
            }
            if got {
                reading = reading.pending_alarms();
                pause = 2
            }
            if let Err(e) = err {
                let fatal = e.kind() == io::ErrorKind::PermissionDenied;
                send(Err(if fatal || e.kind() == io::ErrorKind::Other {
                    e.to_string()
                } else {
                    "连接中断，正在重试".into()
                }));
                if fatal {
                    break;
                }
            }
            thread::sleep(Duration::from_secs(pause));
            pause = (pause * 2).min(60);
        }
    });
    flag
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    struct Mock(Cursor<Vec<u8>>, Vec<u8>);
    impl Read for Mock {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(b)
        }
    }
    impl Write for Mock {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.1.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl BufRead for Mock {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            self.0.fill_buf()
        }
        fn consume(&mut self, n: usize) {
            self.0.consume(n)
        }
    }
    #[test]
    fn resubscribe_waits_for_explicit_hms_update() {
        use crate::status::{Monitor, Notice};
        let mut m = Monitor::default();
        let mut r = Reading::default();
        assert!(r.update(br#"{"print":{"gcode_state":"RUNNING","mc_percent":40,"hms":[{"attr":117448704,"code":131109}]}}"#));
        m.ingest(r.clone(), 1);
        m.ack();
        m.disconnect("offline".into(), 2);
        let mut pending = r.pending_alarms();
        assert_eq!(pending.percent, None);
        let topic = "device/mock/report";
        let mut stream = vec![0x90, 3, 0, 1, 0];
        for json in [
            r#"{"print":{"command":"push_status","mc_percent":41}}"#,
            r#"{"print":{"command":"push_status","gcode_state":"RUNNING","print_error":0}}"#,
            r#"{"print":{"command":"push_status","hms":[{"attr":117448704,"code":131109}]}}"#,
            r#"{"print":{"command":"push_status","hms":[]}}"#,
            r#"{"print":{"command":"push_status","hms":[]}}"#,
        ] {
            let mut data = vec![];
            field(&mut data, topic.as_bytes());
            data.extend(json.as_bytes());
            packet(&mut stream, 48, &data).unwrap();
        }
        let mut stream = Mock(Cursor::new(stream), vec![]);
        let mut history = vec![];
        let _ = listen(
            &mut stream,
            topic,
            &AtomicBool::new(false),
            &mut pending,
            &mut |v| {
                let notices = m.ingest(v.unwrap(), 3);
                assert!(!notices.contains(&Notice::Problem));
                history.push((
                    m.rank(),
                    m.acknowledged(),
                    notices.contains(&Notice::Recovered),
                ));
            },
        );
        assert_eq!(
            history,
            [
                (4, true, false),
                (4, true, false),
                (4, true, false),
                (2, false, true),
                (2, false, false),
            ]
        );
        assert!(stream.1.is_empty());
    }
    #[test]
    fn three_printers() {
        thread::scope(|pool| {
            for j in 0..3 {
                pool.spawn(move||{
            use crate::status::{Monitor,Notice};
            let topic=format!("device/239ABC00000000{j}/report");
            let mut stream=vec![0x90,3,0,1,0];
            for json in [
                r#"{"print":{"command":"push_status","gcode_state":"RUNNING","mc_percent":16}}"#,
                r#"{"print":{"command":"push_status","mc_percent":25}}"#,
                r#"{"print":{"command":"push_status","gcode_state":"PAUSE","print_error":117473297}}"#,
                r#"{"print":{"command":"push_status","gcode_state":"PAUSE","print_error":117473297}}"#,
                r#"{"print":{"command":"push_status","gcode_state":"RUNNING","print_error":0}}"#,
                r#"{"print":{"command":"push_status","gcode_state":"FINISH","mc_percent":100}}"#,
            ]{
                let mut data=Vec::new();field(&mut data,topic.as_bytes());data.extend(json.as_bytes());
                packet(&mut stream,48,&data).unwrap();
            }
            let mut stream=Mock(Cursor::new(stream),vec![]);let mut m=Monitor::default();
            let mut events=vec![];let mut count=0;
            let _=listen(&mut stream,&topic,&AtomicBool::new(false),&mut Reading::default(),&mut |v|{
                count+=1;let r=v.unwrap();
                if r.state=="PAUSE"{assert_eq!(r.percent,Some(25))}
                events.extend(m.ingest(r,count).into_iter().filter(|n|!matches!(n,Notice::Log(_))));
            });
            assert_eq!(count,6);assert_eq!(events,[Notice::Problem,Notice::Recovered,Notice::Complete]);
            assert!(stream.1.is_empty());
        });
            }
        });
    }
    #[test]
    fn subscribe_only() {
        let mut m = Mock(Cursor::new(vec![32, 2, 0, 0]), vec![]);
        let topic = connection(&mut m, "239TEST12345678", b"testcode").unwrap();
        let mut r = &m.1[..];
        assert_eq!(message(&mut r).unwrap().0, 16);
        let (kind, req) = message(&mut r).unwrap();
        assert_eq!(kind, 0x82);
        assert_eq!(&req[4..req.len() - 1], topic.as_bytes());
        assert!(r.is_empty());
        assert_eq!(topic, "device/239TEST12345678/report");
        let mut v = vec![];
        field(&mut v, topic.as_bytes());
        v.extend(b"{}");
        assert_eq!(payload(0x30, &v, &topic).unwrap(), b"{}");
        assert!(payload(0x30, &v, "wrong").is_none());
    }
    #[test]
    fn no_retry_bad_code() {
        let mut m = Mock(Cursor::new(vec![32, 2, 0, 5]), vec![]);
        assert_eq!(
            connection(&mut m, "239TEST12345678", b"wrong")
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        )
    }
    #[test]
    fn limits() {
        assert!(message(&mut &[48, 255, 255, 255, 255, 0][..]).is_err());
        let mut v = vec![];
        packet(&mut v, 48, &[1; 16384]).unwrap();
        assert_eq!(message(&mut &v[..]).unwrap().1.len(), 16384);
    }
}

#[test]
#[ignore = "only with consent, reads paired printers without publishing"]
fn live_telemetry() {
    assert!(std::env::var_os("BW_LIVE").is_some());
    let cfg = store::load().unwrap();
    assert_eq!(cfg.devices.len(), 3);
    thread::scope(|scope| {
        for (i, d) in cfg.devices.into_iter().enumerate() {
            scope.spawn(move||{
            let stop=AtomicBool::new(false);
            let begin=Instant::now();
            let mut n=0;let mut times=vec![];
            let result=session(&d,&stop,&mut Reading::default(),&mut |msg|{
                let r=msg.unwrap();
                n+=1;
                let t=begin.elapsed().as_millis();
                times.push(t);
                if n==1||t>=15000{
                    println!("Printer {} t={}ms data={} {:?}% eta={:?} {} bed={:?} err={:08X} hms={:?} status={:?} reports={} values={}",i+1,t,r.state,r.percent,r.minutes,r.live.left_right(),r.bed,r.error,r.hms,r.problem(),r.live.rows().len(),r.live.other.len());
                }
                if t>=15000{stop.store(true,Ordering::Relaxed);}
            });
            assert!(stop.load(Ordering::Relaxed),"Early disconnect {result:?}");
            println!("#{} received {} reports in {:?}ms; max gap {}ms",i+1,n,begin.elapsed().as_millis(),times.windows(2).map(|w|w[1]-w[0]).max().unwrap_or_default());
            assert!(n>1);
        });
        }
    });
}
