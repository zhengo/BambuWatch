//! PD3 receive: only a foreground invitation can lead to a local commit.
use super::*;
use crate::store::{self, Config, Device};
use serde::Deserialize;
use std::net::Ipv4Addr;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IncomingRequest {
    token: String,
    count: usize,
}
impl Drop for IncomingRequest {
    fn drop(&mut self) {
        self.token.zeroize()
    }
}

impl Job {
    pub(super) fn receive(scope: Scope) -> Result<Self> {
        // Neither a preview nor a test harness may open a production receiver.
        if cfg!(test) {
            return Err(Error::Privacy);
        }
        let gate = Arc::new(Gate::new(scope));
        let endpoint = lan::Listener::new(scope)?;
        let session = Session::receive(scope, endpoint.port()?)?;
        let encoded = session.offer.encode()?;
        let qr = qrcodegen::QrCode::encode_binary(encoded.as_bytes(), qrcodegen::QrCodeEcc::Medium)
            .map_err(|_| Error::Invalid)?;
        let (tx, updates) = mpsc::channel();
        let (commands, rx) = mpsc::channel();
        let g = gate.clone();
        thread::Builder::new().spawn(move || {
            let result = endpoint
                .accept(g.clone())
                .and_then(|socket| accept(socket, session, &g, &tx, &rx));
            finish(result, &g, &tx)
        })?;
        record_diag(Diag::Receiving);
        Ok(Self {
            gate,
            updates,
            commands,
            qr: Some(qr),
        })
    }
}
fn accept(
    socket: lan::Channel,
    mut session: Session,
    gate: &Gate,
    tx: &Sender<Update>,
    rx: &Receiver<Input>,
) -> Result<Receipt> {
    if session.offer.mode != "receive" {
        return Err(Error::Invalid);
    }
    let valid_peer = socket.check_peer()?;
    let phone = socket.peer_ip();
    let (mut tls, display) = handshake(socket, session.config.clone(), &session.offer, gate)?;
    let sid = session.offer.sid.clone();
    let req: IncomingRequest = read(&mut tls, &sid, 1, "request")?;
    if !session.offer.accepts(&req.token) {
        return Err(Error::Invalid);
    }
    let count = req.count;
    drop(req);
    session.offer.token.zeroize();
    let mut next = 2;
    let result = (|| {
        if !(1..=16).contains(&count) {
            return Err(Error::Invalid);
        }
        let no_extra_data = |conn: &mut rustls::ServerConnection| -> Result<()> {
            if !matches!(conn.reader().read(&mut [0u8;1]),Err(e) if e.kind()==io::ErrorKind::WouldBlock)
            {
                return Err(Error::Invalid);
            }
            Ok(())
        };
        gate.check()?;
        valid_peer()?;
        no_extra_data(&mut tls.conn)?;
        tx.send(Update::Incoming(hex(&display).to_ascii_uppercase(), count))
            .map_err(|_| Error::Cancelled)?;
        if !matches!(gate.wait(rx, &valid_peer)?, Input::ReceiverReady) {
            return Err(Error::Cancelled);
        }
        valid_peer()?;
        no_extra_data(&mut tls.conn)?;
        gate.check()?;
        send(&mut tls, &sid, 2, "accept", &Pending { count })?;
        next = 4;
        let grant: Grant = read(&mut tls, &sid, 3, "grant")?;
        gate.check()?;
        let batch = prepare(grant, count, gate.scope, phone)?;
        no_extra_data(&mut tls.conn)?;
        valid_peer()?;
        gate.check()?;
        // Only DPAPI ciphertext crosses to the owner of the configuration.
        let (reply, answer) = mpsc::channel();
        tx.send(Update::Prepared(batch, reply))
            .map_err(|_| Error::Cancelled)?;
        let receipt = loop {
            match answer.recv_timeout(Duration::from_millis(80)) {
                Ok(r) => break r?,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::Cancelled),
                Err(mpsc::RecvTimeoutError::Timeout) => gate.check()?,
            }
        };
        if send(&mut tls, &sid, 4, "result", &receipt).is_err() {
            record_diag(Diag::ReplyLost);
        }
        Ok(receipt)
    })();
    if let Err(err) = &result {
        let reason = match err {
            Error::Cancelled => "cancelled",
            Error::Expired => "expired",
            Error::Conflict | Error::Changed => "conflict",
            Error::Save => "saveFailed",
            _ => "invalid",
        };
        let kind = if reason == "cancelled" {
            "cancel"
        } else {
            "error"
        };
        let _ = send(
            &mut tls,
            &sid,
            next,
            kind,
            &Reason {
                reason: reason.into(),
            },
        );
    }
    tls.conn.send_close_notify();
    let _ = tls.flush();
    result
}

fn prepare(grant: Grant, count: usize, scope: Scope, phone: Ipv4Addr) -> Result<Vec<Device>> {
    if grant.devices.len() != count {
        return Err(Error::Invalid);
    }
    let valid_text = |s: &str, max: usize| {
        !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control)
    };
    let mut batch = Vec::<Device>::with_capacity(count);
    for row in grant.devices {
        let sample = row.sn.starts_with("SIMULATED")
            || row
                .sn
                .strip_prefix("239")
                .is_some_and(|s| s.starts_with("MOCK") || s.starts_with("DEMO"));
        if !valid_text(&row.name, 32)
            || !valid_text(&row.model, 64)
            || !crate::discovery::serial(&row.sn)
            || row.sn.bytes().any(|b| b.is_ascii_lowercase())
            || sample
            || !scope.permits(row.ip)
            || row.ip == phone
            || row.code.len() != 8
            || !row.code.bytes().all(|c| c.is_ascii_alphanumeric())
        {
            return Err(Error::Invalid);
        }
        if batch.iter().any(|d| d.sn == row.sn || d.ip == row.ip) {
            return Err(Error::Conflict);
        }
        let protected = store::crypt(row.code.as_bytes(), true).map_err(|_| Error::Save)?;
        batch.push(Device {
            sn: row.sn.clone(),
            name: row.name.clone(),
            model: row.model.clone(),
            ip: row.ip,
            protected,
        });
    }
    Ok(batch)
}

// Executed on the UI thread. No live state is mutated until the atomic replacement succeeds.
pub(super) fn commit(
    cfg: &mut Config,
    original: &[Device],
    gate: &Gate,
    batch: Vec<Device>,
    count: usize,
) -> Result<Receipt> {
    if cfg!(test) {
        return Err(Error::Privacy);
    }
    gate.check()?;
    if cfg.devices != original {
        return Err(Error::Changed);
    }
    if batch.len() != count || !(1..=16).contains(&count) {
        return Err(Error::Invalid);
    }
    let mut candidate = cfg.clone();
    for row in batch {
        if original
            .iter()
            .any(|d| d.ip == row.ip && !d.sn.eq_ignore_ascii_case(&row.sn))
        {
            return Err(Error::Conflict);
        }
        if !original.iter().any(|d| d.sn.eq_ignore_ascii_case(&row.sn)) {
            candidate.devices.push(row)
        }
    }
    let added = candidate.devices.len() - original.len();
    let check = || -> Result<()> {
        if store::load().map_err(|_| Error::Save)? != *cfg {
            return Err(Error::Changed);
        }
        if !super::panel::interfaces().contains(&gate.scope) {
            return Err(Error::Network);
        }
        gate.check()
    };
    check()?;
    if added > 0 {
        let mut reason = Error::Save;
        store::save_checked(&candidate, || {
            check().map_err(|e| {
                reason = e;
                io::Error::other("import cancelled")
            })
        })
        .map_err(|_| reason)?;
        *cfg = candidate;
    }
    Ok(Receipt {
        status: "committed".into(),
        added,
        skipped: count - added,
    })
}
