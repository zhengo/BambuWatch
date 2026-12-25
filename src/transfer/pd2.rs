//! Existing iOS PD2 envelope. At most three selected printers per QR for older app builds.
use super::{Fault, Result};
use crate::store::{self, Device};
use base64::{Engine, engine::general_purpose::STANDARD};
use qrcodegen::{QrCode, QrCodeEcc};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use std::io::Write;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::{Zeroize, Zeroizing};
pub const BATCH: usize = 3;
const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub struct Card {
    pub qr: QrCode,
    pub phrase: Zeroizing<String>,
    pub until: Instant,
    pub reveal: bool,
}
pub fn seal(devices: &[(usize, &Device)]) -> Result<(Zeroizing<String>, Zeroizing<String>)> {
    if !(1..=BATCH).contains(&devices.len()) {
        return Err(Fault::Empty);
    }
    let rng = SystemRandom::new();
    let mut raw = Zeroizing::new([0u8; 12]);
    rng.fill(&mut raw[..]).map_err(|_| Fault::Save)?;
    let mut phrase = Zeroizing::new(String::with_capacity(12));
    for &b in raw.iter() {
        phrase.push(ALPHABET[b as usize % 32] as char)
    }
    let mut salt = [0u8; 16];
    let mut nonce = [0; 12];
    rng.fill(&mut salt).map_err(|_| Fault::Save)?;
    rng.fill(&mut nonce).map_err(|_| Fault::Save)?;
    let mut key = Zeroizing::new([0u8; 32]);
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(phrase.as_bytes(), &salt, 600000, &mut key[..]);
    let issued = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Fault::Invalid)?
        .as_secs();
    let mut buffer = Zeroizing::new(Vec::<u8>::with_capacity(1024));
    write!(&mut *buffer, "{{\"issued\":{issued},\"devices\":[")?;
    for (i, &(ordinal, d)) in devices.iter().enumerate() {
        if !crate::discovery::serial(&d.sn)
            || !d.ip.is_private()
            || devices[..i]
                .iter()
                .any(|(_, e)| d.sn.eq_ignore_ascii_case(&e.sn) || e.ip == d.ip)
        {
            return Err(Fault::Conflict);
        }
        let pass = Zeroizing::new(store::crypt(&d.protected, false).map_err(|_| Fault::Save)?);
        if pass.len() != 8 || !pass.iter().all(u8::is_ascii_alphanumeric) {
            return Err(Fault::Invalid);
        }
        if i != 0 {
            buffer.push(b',')
        }
        // Only bounded ASCII identifiers and sanitized sequence names go into this frame.
        write!(
            &mut *buffer,
            "{{\"sn\":\"{}\",\"ip\":\"{}\",\"name\":\"{:02} 号机\",\"code\":\"",
            d.sn.to_ascii_uppercase(),
            d.ip,
            ordinal + 1
        )?;
        buffer.extend_from_slice(&pass);
        buffer.extend_from_slice(b"\"}");
    }
    buffer.extend_from_slice(b"]}");
    let aes = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key[..]).map_err(|_| Fault::Save)?);
    aes.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(b"PD2:"),
        &mut *buffer,
    )
    .map_err(|_| Fault::Save)?;
    key.zeroize();
    let envelope = [salt.as_slice(), nonce.as_slice(), &buffer[..]].concat();
    Ok((
        Zeroizing::new(format!("PD2:{}", STANDARD.encode(envelope))),
        phrase,
    ))
}
impl Card {
    pub fn new(devices: &[(usize, &Device)]) -> Result<Self> {
        let until = Instant::now() + Duration::from_secs(300);
        let (sealed, phrase) = seal(devices)?;
        let qr = QrCode::encode_binary(sealed.as_bytes(), QrCodeEcc::Medium)
            .map_err(|_| Fault::Invalid)?;
        Ok(Self {
            qr,
            phrase,
            until,
            reveal: false,
        })
    }
}
#[test]
fn pd2_fourth_machine_uses_original_number() {
    use sha2::Sha256;
    let device = Device {
        name: "仅供内部识别的虚构备注".into(),
        model: "H2D Pro".into(),
        sn: "SIMULATED0004".into(),
        ip: [10, 77, 0, 54].into(),
        protected: store::crypt(b"00MOCK00", true).unwrap(),
    };
    let (qr, pin) = seal(&[(3, &device)]).unwrap();
    let mut bytes = STANDARD.decode(qr.strip_prefix("PD2:").unwrap()).unwrap();
    let mut key = Zeroizing::new([0; 32]);
    pbkdf2::pbkdf2_hmac::<Sha256>(pin.as_bytes(), &bytes[..16], 600000, &mut key[..]);
    let aes = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key[..]).unwrap());
    let nonce: [u8; 12] = bytes[16..28].try_into().unwrap();
    let p = aes
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(b"PD2:"),
            &mut bytes[28..],
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(p).unwrap();
    assert!(v["devices"][0]["name"] == "04 号机" && v["devices"][0]["code"] == "00MOCK00");
    assert_eq!(v["devices"].as_array().unwrap().len(), 1);
    assert!(!v.to_string().contains(&device.name));
    assert!(v["devices"][0]["sn"] == device.sn && v["devices"][0]["ip"] == device.ip.to_string());
    assert!(!qr.contains("00MOCK00") && !qr.contains(pin.as_str()));
}
