//! Synthetic only. No access to user settings, actual interfaces or printer sockets.
use super::*;

use sha2::{Digest, Sha256};
use std::io::Cursor;
use zeroize::Zeroizing;

fn auth() -> Auth {
    Auth {
        sid: mock::SID,
        hint: *b"0012",
        pin: Zeroizing::new(*b"00345678"),
    }
}
#[test]
fn mac_cross_platform_fixtures() {
    let a = auth();
    let (hint, pin) = code(&mock::SAMPLE.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(hint == a.hint && pin == a.pin);
    assert!(code(&"0012-0034-999X".encode_utf16().collect::<Vec<_>>()).is_err());
    let binding = bound_context(&a.sid, &hint, &std::array::from_fn(|i| i as u8));
    assert_eq!(
        hex(&Sha256::digest(&binding[..])),
        "d9c738db0d544e60db96b0005f9f8b0ab314ba0cbf18a3d627ddf969da606638"
    );
    let k = kdf_output(&pin, &a.sid);
    assert_eq!(
        hex(&Sha256::digest(&k[..])),
        "1497e2aeef35a9c01fac188cc07c172ce732d12a4b5b992bc80c30485a53fb56"
    );
}
#[test]
fn tls_pake_both_confirm_and_commit() {
    let g = Arc::new(Gate::new(network::sample()));
    let (client, peer) = mock::pipe(g.clone());
    let sg = g.clone();
    let server = thread::spawn(move || mock::phone(peer, sg, "bwpair.local", false));
    let (tx, rx) = mpsc::channel();
    let mut before = mock::original();
    let initial = before.clone();
    let cfg = std::cell::RefCell::new(&mut before);
    let saved = std::cell::Cell::new(false);
    let result = receive(client, auth(), initial.clone(), &g, &rx, |msg| match msg {
        Progress::Preview(mut p, display) => {
            assert!(display == *g.mock_display.lock().unwrap());
            assert!(p.choices.iter().all(|v| v.is_none()));
            p.choices[0] = Some(Op::Add);
            p.choices[1] = Some(Op::Update);
            tx.send(Command::Accept(p)).unwrap()
        }
        Progress::Phone => {
            assert!(!saved.get() && !g.phone.load(Ordering::Acquire));
            g.phone.store(true, Ordering::Release)
        }
        Progress::Save(batch) => {
            assert!(g.phone.load(Ordering::Acquire));
            let result = batch.commit(&initial, &mut cfg.borrow_mut(), |_| Ok(()));
            saved.set(true);
            tx.send(Command::Saved(result)).unwrap();
        }
        _ => unreachable!(),
    });
    assert_eq!(result, Ok(()));
    let receipt = server.join().unwrap().unwrap();
    assert_eq!((receipt.added, receipt.updated, receipt.skipped), (1, 1, 1));
    assert_eq!(before.devices.len(), 4);
    assert!(
        before.devices[0].name == initial.devices[0].name
            && before.devices[0].protected == initial.devices[0].protected
    );
    assert!(before.devices[1..3] == initial.devices[1..3]);
    assert!(store_crypt(&before.devices[3].protected).as_slice() == b"00MOCK01");
}
fn store_crypt(p: &[u8]) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(crate::store::crypt(p, false).unwrap())
}
#[test]
fn reject_wrong_code_or_channel_binding_or_certificate_before_offer() {
    for (bad_code, host, wrong_binding) in [
        (true, "bwpair.local", false),
        (false, "untrusted.local", false),
        (false, "bwpair.local", true),
    ] {
        let g = Arc::new(Gate::new(network::sample()));
        let (client, peer) = mock::pipe(g.clone());
        let sg = g.clone();
        let server = thread::spawn(move || mock::phone(peer, sg, host, wrong_binding));
        let (_tx, rx) = mpsc::channel();
        let mut a = auth();
        if bad_code {
            a.pin[0] = b'9'
        }
        let result = receive(client, a, Config::default(), &g, &rx, |_| {
            panic!("premature app data")
        });
        assert_eq!(
            result,
            Err(if host == "bwpair.local" {
                Fault::Auth
            } else {
                Fault::Tls
            })
        );
        assert!(server.join().unwrap().is_err());
    }
}
#[test]
fn cancellation_expiration_and_no_second_confirmation() {
    let mut old = Gate::new(network::sample());
    old.until = Instant::now() - Duration::from_secs(1);
    assert_eq!(old.check(), Err(Fault::Expired));
    for cancel_before in [true, false] {
        let g = Arc::new(Gate::new(network::sample()));
        let (client, peer) = mock::pipe(g.clone());
        let sg = g.clone();
        let server = thread::spawn(move || mock::phone(peer, sg, "bwpair.local", false));
        let (tx, rx) = mpsc::channel();
        let result = receive(client, auth(), mock::original(), &g, &rx, |msg| match msg {
            Progress::Preview(mut p, _) if !cancel_before => {
                p.choices[0] = Some(Op::Add);
                tx.send(Command::Accept(p)).unwrap();
            }
            Progress::Preview(_, _) | Progress::Phone => g.closed.store(true, Ordering::Release),
            _ => panic!("commit without both confirmations"),
        });
        assert!(result.is_err());
        assert!(server.join().unwrap().is_err());
    }
}
#[test]
fn strict_wire_limits_and_replay() {
    let mut buf = vec![];
    send(&mut buf, "s", 4, "offer", &mock::offer()).unwrap();
    assert!(read::<Offer>(&mut &buf[..], "s", 4, "offer").is_ok());
    assert!(read::<Offer>(&mut &buf[..], "s", 5, "offer").is_err());
    assert!(read::<Offer>(&mut &buf[..], "other", 4, "offer").is_err());
    assert!(read::<Offer>(&mut &buf[..], "s", 4, "grant").is_err());
    assert!(read::<Offer>(&mut Cursor::new(65537u32.to_be_bytes()), "s", 4, "offer").is_err());
    let bad = br#"{"v":1,"v":1,"sid":"s","seq":4,"type":"offer","body":{"items":[]}}"#;
    let dup = [&(bad.len() as u32).to_be_bytes()[..], bad.as_slice()].concat();
    assert!(read::<Offer>(&mut &dup[..], "s", 4, "offer").is_err());
    assert!(
        serde_json::from_str::<Entry>(r#"{"id":"x","action":"update","accessCode":null}"#).is_err()
    );
}
#[test]
fn no_silent_replacement_or_partial_save() {
    let cfg = mock::original();
    let mut p = Plan::new(mock::offer(), cfg.clone(), network::sample()).unwrap();
    assert!(p.selected().is_err());
    p.choices[1] = Some(Op::Add);
    assert!(p.selected().is_err());
    p.choices[1] = Some(Op::Update);
    let grant = || Grant {
        entries: vec![Entry {
            id: p.offer.items[1].id.clone(),
            action: Op::ReplaceAccess,
            access: Some(Zeroizing::new(*b"00123456")),
        }],
    };
    assert!(p.prepare(grant()).is_err());
    p.choices[1] = Some(Op::ReplaceAccess);
    let batch = p.prepare(grant()).unwrap();
    let mut current = cfg.clone();
    assert_eq!(
        batch.commit(&cfg, &mut current, |_| Err(Fault::Save)),
        Err(Fault::Save)
    );
    assert!(current == cfg);
    current.sound = !current.sound;
    assert_eq!(
        batch.commit(&cfg, &mut current, |_| panic!()),
        Err(Fault::Conflict)
    );
    let mut current = cfg.clone();
    batch.commit(&cfg, &mut current, |_| Ok(())).unwrap();
    assert!(store_crypt(&current.devices[0].protected).as_slice() == b"00123456");
    assert!(current.devices[0].name == cfg.devices[0].name);
}
#[test]
fn subnet_and_duplicate_records() {
    let net = network::sample();
    for addr in [
        [8, 8, 8, 8],
        [10, 77, 0, 0],
        [10, 77, 0, 255],
        [10, 77, 0, 2],
        [10, 77, 1, 1],
    ] {
        assert!(!net.permits(addr.into()))
    }
    let mut o = mock::offer();
    o.items[0].sn = o.items[1].sn.to_lowercase();
    assert!(Plan::new(o, Config::default(), net).is_err());
    let mut o = mock::offer();
    o.items[2].ip = o.items[0].ip;
    assert!(Plan::new(o, Config::default(), net).is_err());
    let mut o = mock::offer();
    o.items[0].ip = mock::original().devices[0].ip;
    assert!(Plan::new(o, mock::original(), net).is_err());
}
#[test]
fn lab_whitelist_rejects_any_nonfixture() {
    let offer = lab::fixtures();
    assert!(lab::review(offer.clone(), Config::default()).is_ok());
    let mut grant = Grant {
        entries: vec![Entry {
            id: offer.items[0].id.clone(),
            action: Op::Add,
            access: Some(Zeroizing::new(*b"TESTONLY")),
        }],
    };
    assert!(lab::validate(&grant).is_ok());
    grant.entries[0].access = Some(Zeroizing::new(*b"BADVALUE"));
    assert!(lab::validate(&grant).is_err());
    for field in 0..6 {
        let mut bad = offer.clone();
        match field {
            0 => bad.items[1].name.push('X'),
            1 => bad.items[0].ip = [10, 0, 0, 10].into(),
            2 => bad.items[0].model = "H2D".into(),
            3 => bad.items[0].sn.push('1'),
            4 => bad.items.reverse(),
            _ => bad.items.clear(),
        }
        assert!(lab::review(bad, Config::default()).is_err());
    }
}
#[test]
fn missing_receipt_does_not_undo_a_commit() {
    let origin = mock::original();
    let mut state = origin.clone();
    let mut p = Plan::new(mock::offer(), origin.clone(), network::sample()).unwrap();
    p.choices[0] = Some(Op::Add);
    let grant = Grant {
        entries: vec![Entry {
            id: p.offer.items[0].id.clone(),
            action: Op::Add,
            access: Some(Zeroizing::new(*b"TESTONLY")),
        }],
    };
    let batch = p.prepare(grant).unwrap();
    batch.commit(&origin, &mut state, |_| Ok(())).unwrap();
    let (a, b) = mock::pipe(Arc::new(Gate::new(network::sample())));
    drop(b);
    assert!(send(&mut { a }, "mock", 7, "result", &batch.result).is_err());
    let review = Plan::new(mock::offer(), state, network::sample()).unwrap();
    assert!(review.existing(0).is_some() && review.choices[0].is_none());
}
#[test]
fn batch_sixteen_then_skip_already_present() {
    let mut o = mock::offer();
    for n in 4..=16u8 {
        o.items.push(Item {
            id: format!("{n:032x}"),
            name: format!("模拟 {n}"),
            model: "H2D Pro".into(),
            sn: format!("239MOCK000000{n:02}"),
            ip: [10, 77, 0, 100 + n].into(),
        })
    }
    let mut p = Plan::new(o.clone(), Config::default(), network::sample()).unwrap();
    p.choices.fill(Some(Op::Add));
    let g = Grant {
        entries: p
            .selected()
            .unwrap()
            .selection
            .into_iter()
            .map(|e| Entry {
                id: e.id,
                action: e.action,
                access: Some(Zeroizing::new(*b"TESTONLY")),
            })
            .collect(),
    };
    let b = p.prepare(g).unwrap();
    assert_eq!(b.result.added, 16);
    assert!(
        Plan::new(o.clone(), b.config, network::sample())
            .unwrap()
            .selected()
            .is_err()
    );
    o.items.push(o.items[0].clone());
    assert!(Plan::new(o, Config::default(), network::sample()).is_err());
}
#[cfg(feature = "lab")]
#[test]
fn mac_lab_two_items_across_three_in_memory_sessions() {
    let mut cfg = lab::original();
    let original = cfg.clone();
    for (round, expected) in [(0, (1, 0, 1)), (1, (1, 1, 0)), (2, (0, 1, 1))] {
        let g = Arc::new(Gate::new(network::test_lab_scope()));
        let (client, peer) = mock::pipe(g.clone());
        let sg = g.clone();
        let server = thread::spawn(move || mock::phone(peer, sg, "bwpair.local", false));
        let (tx, rx) = mpsc::channel();
        let initial = cfg.clone();
        let current = std::cell::RefCell::new(&mut cfg);
        receive(client, auth(), initial.clone(), &g, &rx, |msg| match msg {
            Progress::Preview(mut plan, display) => {
                assert!(display == *g.mock_display.lock().unwrap());
                assert_eq!(plan.offer.items.len(), 2);
                assert!(plan.choices.iter().all(Option::is_none));
                assert_eq!(plan.existing(0), if round == 0 { None } else { Some(3) });
                plan.choices[0] = Some([Op::Add, Op::Update, Op::ReplaceAccess][round]);
                if round == 1 {
                    plan.choices[1] = Some(Op::Add)
                }
                tx.send(Command::Accept(plan)).unwrap()
            }
            Progress::Phone => g.phone.store(true, Ordering::Release),
            Progress::Save(batch) => {
                assert!(g.phone.load(Ordering::Acquire));
                let status = batch.commit(&initial, &mut current.borrow_mut(), |_| Ok(()));
                tx.send(Command::Saved(status)).unwrap()
            }
            _ => unreachable!(),
        })
        .unwrap();
        let report = server.join().unwrap().unwrap();
        assert_eq!(report.status, "committed");
        assert_eq!((report.added, report.updated, report.skipped), expected);
        assert_eq!(cfg.devices.len(), if round == 0 { 4 } else { 5 });
        assert!(cfg.devices[..3] == original.devices[..]);
        assert!(store_crypt(&cfg.devices[3].protected).as_slice() == b"TESTONLY");
        if round == 1 {
            assert!(cfg.devices[3].protected == initial.devices[3].protected)
        }
    }
}
#[test]
fn malformed_grants_are_discarded_before_commit() {
    let mut plan = Plan::new(mock::offer(), mock::original(), network::sample()).unwrap();
    plan.choices[0] = Some(Op::Add);
    plan.choices[1] = Some(Op::Update);
    let valid = || Grant {
        entries: vec![
            Entry {
                id: plan.offer.items[0].id.clone(),
                action: Op::Add,
                access: Some(Zeroizing::new(*b"TESTONLY")),
            },
            Entry {
                id: plan.offer.items[1].id.clone(),
                action: Op::Update,
                access: None,
            },
        ],
    };
    for case in 0..6 {
        let mut g = valid();
        match case {
            0 => g.entries.reverse(),
            1 => g.entries[0].access = None,
            2 => g.entries[1].access = Some(Zeroizing::new(*b"TESTONLY")),
            3 => g.entries[0].id = plan.offer.items[2].id.clone(),
            4 => g.entries.truncate(1),
            _ => g.entries[1].id = g.entries[0].id.clone(),
        }
        assert!(plan.prepare(g).is_err())
    }
}
