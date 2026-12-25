use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[test]
fn no_printer_in_invitation_and_qr_rotation() {
    let a = Session::new(DEMO, 51001).unwrap();
    let b = Session::new(DEMO, 51002).unwrap();
    let text = a.offer.encode().unwrap();
    let q = demo::parse(&text).unwrap();
    assert!(q.sid != b.offer.sid && q.token != b.offer.token && q.pin != b.offer.pin);
    assert!(!b.offer.accepts(&q.token));
    assert!(q.pin == hex(&Sha256::digest(a.der.as_ref())));
    let payload = serde_json::to_string(&q).unwrap();
    assert!(
        !["TESTONLY", "SIMULATED", "H2D", "10.0.0.", "code", "devices"]
            .iter()
            .any(|s| payload.contains(s))
    );
    assert!(
        qrcodegen::QrCode::encode_binary(text.as_bytes(), qrcodegen::QrCodeEcc::Medium).is_ok()
    );
    assert!(demo::parse(&text.replace("PD3:", "PD2:")).is_err());
    for n in 0..9 {
        let mut bad = demo::parse(&text).unwrap();
        match n {
            0 => bad.port = 0,
            1 => bad.issued = 0,
            2 => bad.issued = now() + 600,
            3 => bad.token.clear(),
            4 => bad.host = [8, 8, 8, 8].into(),
            5 => bad.host = [10, 77, 1, 1].into(),
            6 => bad.mode = "live".into(),
            7 => bad.pin.push('A'),
            _ => bad.sid = "X".repeat(32),
        }
        assert!(demo::parse(&bad.encode().unwrap()).is_err())
    }
}
#[test]
fn mobile_in_memory_is_atomic_preserves_existing_and_validates_whitelist() {
    let mut current = BTreeMap::from([("SIMULATED0001".into(), [10, 0, 0, 1].into())]);
    let mut grant = Grant {
        devices: (1..=4).map(fixture).collect(),
    };
    let initial = current.clone();
    grant.devices[3].code = "DIFFERENT".into();
    assert!(demo::import(&grant, 4, &mut current).is_err());
    assert!(current == initial);
    grant.devices[3] = fixture(4);
    grant.devices.swap(0, 1);
    assert!(demo::import(&grant, 4, &mut current).is_err());
    assert!(current == initial);
    grant.devices.swap(0, 1);
    current.insert("Other".into(), [10, 0, 0, 4].into());
    assert!(matches!(
        demo::import(&grant, 4, &mut current),
        Err(Error::Conflict)
    ));
    assert_eq!(current.len(), 2);
    current.remove("Other");
    let r = demo::import(&grant, 4, &mut current).unwrap();
    assert_eq!((r.added, r.skipped, current.len()), (3, 1, 4));
    let r = demo::import(&grant, 4, &mut current).unwrap();
    assert_eq!((r.added, r.skipped, current.len()), (0, 4, 4));
}
#[test]
fn in_memory_tls_both_displays_one_approval_no_mobile_input() {
    for picks in [vec![4], vec![1, 2, 3, 4], (1..=16).collect()] {
        let g = Arc::new(Gate::new(DEMO));
        let (a, b) = demo::pipe(g.clone());
        let s = Session::new(DEMO, 50123).unwrap();
        let qr = s.offer.encode().unwrap();
        let cert = s.der.clone();
        let phone = thread::spawn(move || demo::phone(b, &qr, cert, Default::default()));
        let (tx, rx) = mpsc::channel();
        let (cmd, controls) = mpsc::channel();
        let worker = g.clone();
        let count = picks.len();
        let server = thread::spawn(move || serve(a, s, &picks, &worker, &tx, &controls, || Ok(())));
        let Update::Pending(display) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!()
        };
        assert!(!g.transferred.load(Ordering::Acquire));
        assert!(!phone.is_finished());
        cmd.send(Input::Allow).unwrap();
        let desktop = server.join().unwrap().unwrap();
        let (receipt, mobile) = phone.join().unwrap().unwrap();
        assert!(receipt == desktop && display == mobile && display.len() == 8);
        assert_eq!((receipt.added, receipt.skipped), (count, 0));
        assert!(g.transferred.load(Ordering::Acquire));
        assert!(cmd.send(Input::Allow).is_err())
    }
}
#[test]
fn no_grant_for_wrong_pin_token_replay_or_sid() {
    for scenario in 0..4 {
        let g = Arc::new(Gate::new(DEMO));
        let (a, b) = demo::pipe(g.clone());
        let s = Session::new(DEMO, 50123).unwrap();
        let mut qr = demo::parse(&s.offer.encode().unwrap()).unwrap();
        match scenario {
            0 => qr.pin = "0".repeat(64),
            1 => qr.token = "0".repeat(64),
            2 => qr.sid = "0".repeat(32),
            _ => qr = Session::new(DEMO, 50123).unwrap().offer,
        }
        let cert = s.der.clone();
        let phone =
            thread::spawn(move || demo::phone(b, &qr.encode().unwrap(), cert, Default::default()));
        let (tx, rx) = mpsc::channel();
        let (_cmd, controls) = mpsc::channel();
        assert!(serve(a, s, &[4], &g, &tx, &controls, || Ok(())).is_err());
        assert!(phone.join().unwrap().is_err());
        assert!(rx.try_recv().is_err() && !g.transferred.load(Ordering::Acquire));
    }
}
#[test]
fn reject_expire_close_before_approval() {
    for case in 0..3 {
        let j = Job::start(DEMO, vec![2, 4]).unwrap();
        let g = j.gate.clone();
        j.commands.send(Input::Scan).unwrap();
        assert!(matches!(
            j.updates.recv_timeout(Duration::from_secs(5)),
            Ok(Update::Pending(_))
        ));
        match case {
            0 => j.commands.send(Input::Reject).unwrap(),
            1 => g.closed.store(true, Ordering::Release),
            _ => {
                drop(j);
                assert!(g.check().is_err());
                continue;
            }
        }
        assert!(matches!(
            j.updates.recv_timeout(Duration::from_secs(5)),
            Ok(Update::Finished(Err(_)))
        ));
        assert!(!g.transferred.load(Ordering::Acquire));
    }
    let mut g = Gate::new(DEMO);
    g.end = Instant::now();
    assert_eq!(g.check(), Err(Error::Expired));
}
#[test]
fn phone_leaves_while_approval_is_pending() {
    let gate = Gate::new(DEMO);
    let (_keep_open, rx) = mpsc::channel();
    assert!(matches!(
        gate.wait(&rx, || Err(Error::Disconnected)),
        Err(Error::Disconnected)
    ));
    assert!(!gate.transferred.load(Ordering::Acquire));
}
#[test]
fn missing_receipt_does_not_claim_success() {
    let gate = Gate::new(DEMO);
    gate.transferred.store(true, Ordering::Release);
    let (tx, rx) = mpsc::channel();
    finish(Err(Error::Disconnected), &gate, &tx);
    assert!(matches!(
        rx.recv(),
        Ok(Update::Finished(Err(Error::Unknown)))
    ));
}
#[test]
fn frames_reject_replay_wrong_direction_duplicates_and_invalid_counts() {
    let mut buf = vec![];
    send(&mut buf, "abc", 2, "pending", &Pending { count: 3 }).unwrap();
    assert!(read::<Pending>(&mut &buf[..], "abc", 3, "pending").is_err());
    assert!(read::<Pending>(&mut &buf[..], "abc", 2, "grant").is_err());
    let msg = br#"{"v":1,"sid":"abc","type":"pending","seq":2,"body":{"count":1,"count":2}}"#;
    let bad = [&(msg.len() as u32).to_be_bytes()[..], &msg[..]].concat();
    assert!(read::<Pending>(&mut &bad[..], "abc", 2, "pending").is_err());
    assert!(read::<Pending>(&mut &65537u32.to_be_bytes()[..], "abc", 2, "pending").is_err());
    for indices in [&[][..], &[0], &[2, 1], &[1, 1], &[17]] {
        assert!(!valid_indices(indices))
    }
}
#[test]
fn mac_build7_public_byte_vectors() {
    let bytes = |first: u8, last: u8| hex(&(first..=last).collect::<Vec<_>>());
    let offer = Invite {
        v: 1,
        mode: "mock".into(),
        host: [192, 168, 17, 2].into(),
        port: 50321,
        sid: bytes(0, 15),
        token: bytes(16, 47),
        pin: bytes(48, 79),
        issued: 1800000000,
    };
    let check = |v: &[u8], len: usize, digest: &str| {
        assert_eq!(v.len(), len);
        assert_eq!(hex(&Sha256::digest(v)), digest)
    };
    check(
        offer.encode().unwrap().as_bytes(),
        360,
        "74978e8830f384da3472d003b9c895b9786d7e01730c7920e43c345f6f2fd18c",
    );
    let mut buf = vec![];
    send(
        &mut buf,
        &offer.sid,
        1,
        "request",
        &Request {
            token: offer.token.clone(),
        },
    )
    .unwrap();
    check(
        &buf,
        161,
        "a1e3fea4bbac645b471d5843b9ea34368920376329b1cb1d27d0ba140c4d75bd",
    );
    buf.clear();
    send(&mut buf, &offer.sid, 2, "pending", &Pending { count: 3 }).unwrap();
    check(
        &buf,
        96,
        "225dd8b6388d23a4013e874126ece1cf2f07757876badbf14205da6a4194caff",
    );
    buf.clear();
    send(
        &mut buf,
        &offer.sid,
        3,
        "grant",
        &Grant {
            devices: vec![fixture(1), fixture(4), fixture(16)],
        },
    )
    .unwrap();
    check(
        &buf,
        379,
        "dac94c0204cc050b35b746c7c1fed565476e943a8e8b98c06e63565724fe3685",
    );
    buf.clear();
    send(
        &mut buf,
        &offer.sid,
        4,
        "result",
        &Receipt {
            status: "committed".into(),
            added: 2,
            skipped: 1,
        },
    )
    .unwrap();
    check(
        &buf,
        128,
        "96efe99e702dee0a68ee58d9b7fd2257fbf619aeda162b72ec5611f185dabe52",
    );
}
