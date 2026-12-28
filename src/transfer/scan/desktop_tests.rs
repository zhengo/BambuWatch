//! No saved configuration or real devices. Only the opt-in loopback test uses TCP.
use super::*;
use crate::preview::{render, render_with_hits};
use base64::{Engine, engine::general_purpose::STANDARD};
use windows_sys::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDOWN, WM_LBUTTONUP};
fn inventory(n: u8) -> Vec<Device> {
    let protected = crate::store::crypt(b"DEMO0000", true).unwrap();
    (1..=n)
        .map(|i| Device {
            sn: format!("239DEMO{i:08}"),
            model: "H2D Pro".into(),
            ip: [10, 77, 0, 20 + i].into(),
            name: format!("打印室 · {i} 号机"),
            protected: protected.clone(),
        })
        .collect()
}
pub(super) fn phone(
    pipe: impl Read + Write,
    text: &str,
    der: rustls::pki_types::CertificateDer<'static>,
) -> Result<Receipt> {
    assert!(demo::parse(text).is_err());
    let plain = Zeroizing::new(STANDARD.decode(text.strip_prefix("PD3:").unwrap()).unwrap());
    let invite: Invite = serde_json::from_slice(&plain).unwrap();
    assert!(invite.mode == "live" && invite.v == 1 && invite.host == DEMO.ip);
    assert!(
        ![
            "打印室",
            "DEMO0000",
            "239DEMO",
            "H2D Pro",
            "devices",
            "code"
        ]
        .iter()
        .any(|k| std::str::from_utf8(&plain).unwrap().contains(k))
    );
    let (r, _) = demo::receive(pipe, invite, der, |g, count| {
        let mut last = 0;
        assert!(g.devices.len() == count);
        for d in &g.devices {
            let i = d.ip.octets()[3] - 20;
            assert!(
                i > last
                    && d.sn == format!("239DEMO{i:08}")
                    && d.name == format!("{i:02} 号机")
                    && d.code == "DEMO0000"
                    && d.model == "H2D Pro"
            );
            last = i;
        }
        Ok(Receipt {
            added: count,
            skipped: 0,
            status: "committed".into(),
        })
    })?;
    Ok(r)
}
fn wait(a: &mut App, want: Step) {
    let start = Instant::now();
    while a.transfer.step != want {
        a.pair_tick();
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{}",
            a.transfer.message
        );
        thread::sleep(Duration::from_millis(5));
    }
}
fn app(n: u8) -> App {
    let mut cfg = crate::Config::default();
    cfg.devices = inventory(n);
    let mut a = App::new(std::ptr::null_mut(), cfg);
    a.theme = crate::paint::Theme::get(false);
    a.dpi = 96;
    a.go(Page::ToPhone);
    a
}
#[test]
fn native_one_approval_refusal_and_leave() {
    let mut a = app(4);
    let before = a.cfg.clone();
    for accept in [false, true] {
        assert!(a.edits.is_empty() && a.transfer.job.is_none());
        a.act(Pair(Select(3)));
        let hits = render_with_hits(&a, "standard_pick_fourth");
        assert!(hits.iter().any(|(_, x)| *x == Pair(Build)));
        a.act(Pair(Build));
        let gate = a.transfer.job.as_ref().unwrap().gate.clone();
        assert!(a.transfer.step == Step::Invitation && gate.scope == DEMO);
        a.act(Pair(Allow));
        assert!(a.transfer.step == Step::Invitation);
        wait(&mut a, Step::Confirm);
        a.hits = render_with_hits(&a, "standard_approve");
        assert!(a.edits.is_empty() && a.transfer.job.as_ref().unwrap().qr.is_none());
        let r = a
            .hits
            .iter()
            .find(|(_, action)| *action == Pair(Allow))
            .unwrap()
            .0;
        let l = ((r.left + r.right) / 2) as isize | ((((r.top + r.bottom) / 2) as isize) << 16);

        a.test_mouse(WM_LBUTTONUP, l);
        assert!(a.transfer.step == Step::Confirm && !gate.transferred.load(Ordering::Acquire));
        if accept {
            a.test_mouse(WM_LBUTTONDOWN, l);
            a.test_mouse(WM_LBUTTONUP, l);
            a.act(Pair(Allow));
            wait(&mut a, Step::Done);
            assert!(
                gate.transferred.load(Ordering::Acquire)
                    && a.transfer.result.as_ref().unwrap().added == 1
            );
            render(&a, "standard_done");
        } else {
            a.act(Pair(Reject));
            wait(&mut a, Step::Failed);
            assert!(!gate.transferred.load(Ordering::Acquire));
        }
        assert!(a.cfg == before && a.transfer.job.is_none());
        a.go(Page::ToPhone);
    }
    a.act(Pair(All));
    a.act(Pair(Build));
    let g = a.transfer.job.as_ref().unwrap().gate.clone();
    a.act(crate::Action::Back);
    assert!(g.check().is_err() && a.transfer.job.is_none() && a.cfg == before);
    unsafe {
        windows_sys::Win32::Graphics::Gdi::DeleteObject(a.edit_brush);
    }
}
#[test]
fn batch_bounds_scope_conflicts_pages_and_commit() {
    let mut a = app(17);
    let d = &a.cfg.devices;
    assert!(Batch::selected(d, &[true; 17], DEMO).is_err());
    assert!(Batch::selected(d, &[false; 17], DEMO).is_err());
    let mut bad = d[..2].to_vec();
    bad[0].ip = [10, 77, 1, 22].into();
    assert!(Batch::selected(&bad, &[true, true], DEMO).is_err());
    bad[0].ip = bad[1].ip;
    assert!(Batch::selected(&bad, &[true, true], DEMO).is_err());
    bad[0].ip = d[0].ip;
    bad[1].sn = bad[0].sn.clone();
    assert!(Batch::selected(&bad, &[true, true], DEMO).is_err());
    for i in 0..17 {
        if i > 0 && i % 4 == 0 {
            a.act(Pair(PageBy(1)))
        }
        a.act(Pair(Select(i)));
    }
    assert!(a.transfer.count() == 16 && !a.transfer.selected[16]);
    for n in [16, 1] {
        if n == 1 {
            a.go(Page::ToPhone);
            a.act(Pair(Select(16)));
        }
        a.act(Pair(Build));
        wait(&mut a, Step::Confirm);
        a.act(Pair(Allow));
        wait(&mut a, Step::Done);
        assert!(a.transfer.result.as_ref().unwrap().added == n);
    }
    unsafe {
        windows_sys::Win32::Graphics::Gdi::DeleteObject(a.edit_brush);
    }
}
#[test]
fn no_decryption_until_allowed_and_stale_selection_aborts() {
    let mut a = app(1);
    for stale in [true, false] {
        a.cfg.devices[0].protected = vec![1, 2, 3];
        a.go(Page::ToPhone);
        a.act(Pair(All));
        a.act(Pair(Build));
        wait(&mut a, Step::Confirm);
        let g = a.transfer.job.as_ref().unwrap().gate.clone();
        if stale {
            a.cfg.devices.clear();
        }
        a.act(Pair(Allow));
        wait(&mut a, Step::Failed);
        assert!(!g.transferred.load(Ordering::Acquire));
        a.cfg.devices = inventory(1);
    }
    unsafe {
        windows_sys::Win32::Graphics::Gdi::DeleteObject(a.edit_brush);
    }
}

#[test]
#[ignore = "explicit local TCP diagnostic, synthetic data, no LAN access"]
fn synthetic_loopback_tls_approval() {
    use std::net::{Ipv4Addr, TcpStream};
    assert!(lan::Listener::new(DEMO).is_err());
    let endpoint = lan::Listener::new(lan::LOCAL).unwrap();
    let port = endpoint.port().unwrap();
    let session = Session::live(DEMO, port).unwrap();
    let encoded = session.offer.encode().unwrap();
    let cert = session.der.clone();
    let batch = Batch::selected(&inventory(3), &[true; 3], DEMO).unwrap();
    let client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(6)))
        .unwrap();
    let gate = Arc::new(Gate::new(lan::LOCAL));
    let channel = endpoint.accept(gate.clone()).unwrap();
    let check = channel.check_peer().unwrap();
    let mobile = thread::spawn(move || phone(client, &encoded, cert));
    let (tx, rx) = mpsc::channel();
    let (cmd, control) = mpsc::channel();
    let g = gate.clone();
    let server = thread::spawn(move || {
        serve_with(channel, session, 3, &g, &tx, &control, check, move || {
            batch.grant()
        })
    });
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(5)),
        Ok(Update::Pending(_))
    ));
    thread::sleep(Duration::from_millis(1450));
    assert!(!gate.transferred.load(Ordering::Acquire));
    cmd.send(Input::Allow).unwrap();
    let r = server.join().unwrap().unwrap();
    assert!(r.added == 3 && r == mobile.join().unwrap().unwrap());
}

#[test]
fn synthetic_qr_screen_layout() {
    // Only an expired, deterministic mock vector is ever rendered to a preview file.
    let invite = Invite {
        v: 1,
        mode: "mock".into(),
        host: [192, 168, 17, 2].into(),
        port: 50321,
        sid: "00".repeat(16),
        token: "11".repeat(32),
        pin: "22".repeat(32),
        issued: 1_600_000_000,
    };
    let text = invite.encode().unwrap();
    let mut a = app(3);
    a.act(Pair(All));
    let (_tx, updates) = mpsc::channel();
    let (commands, _rx) = mpsc::channel();
    let code =
        qrcodegen::QrCode::encode_binary(text.as_bytes(), qrcodegen::QrCodeEcc::Medium).unwrap();
    a.transfer.job = Some(Job {
        gate: Arc::new(Gate::new(DEMO)),
        updates,
        commands,
        qr: Some(code),
    });
    a.transfer.step = Step::Invitation;
    for dpi in [96, 120, 144, 192] {
        a.dpi = dpi;
        a.theme = crate::paint::Theme::get(dpi >= 144);
        render(&a, &format!("expired_pd3_test_{dpi}"));
    }
    a.end_pair();
    unsafe {
        windows_sys::Win32::Graphics::Gdi::DeleteObject(a.edit_brush);
    }
}
