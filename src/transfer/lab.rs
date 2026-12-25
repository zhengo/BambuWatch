//! Explicit allow-list for the Mac/iPhone synthetic interoperability build only.
//! This never participates in endpoint discovery or connection routing.
use super::{
    Config, Fault, Result,
    model::{Plan, Scope},
    wire::{Grant, Offer},
};
#[cfg(feature = "lab")]
pub fn original() -> Config {
    let mut cfg = Config::default();
    for row in 1..=3u8 {
        cfg.devices.push(crate::store::Device {
            name: format!("本机样机 {row}"),
            sn: format!("239MOCK0000001{row}"),
            ip: [10, 77, 0, 60 + row].into(),
            model: "H2D Pro".into(),
            protected: crate::store::crypt(b"TESTONLY", true).unwrap_or_default(),
        })
    }
    cfg
}
pub fn review(offer: Offer, original: Config) -> Result<Plan> {
    if offer.items.len() != 2 {
        return Err(Fault::Invalid);
    }
    for (i, it) in offer.items.iter().enumerate() {
        let n = i + 1;
        if it.name != format!("模拟设备 {n}")
            || it.sn != format!("SIMULATED000{n}")
            || it.model != "H2D Pro"
            || it.ip.octets() != [10, 0, 0, n as u8]
        {
            return Err(Fault::Invalid);
        }
    }
    // These literals are data in the agreed vector, never routable endpoints.
    Plan::new(
        offer,
        original,
        Scope {
            ip: [10, 0, 0, 254].into(),
            mask: 0xffffff00,
            index: 0,
        },
    )
}
pub fn validate(grant: &Grant) -> Result<()> {
    for e in &grant.entries {
        if e.access.as_ref().is_some_and(|s| &s[..] != b"TESTONLY") {
            return Err(Fault::Invalid);
        }
    }
    Ok(())
}
#[cfg(test)]
pub fn fixtures() -> Offer {
    Offer {
        items: (1..=2u8)
            .map(|n| super::Item {
                name: format!("模拟设备 {n}"),
                model: "H2D Pro".into(),
                sn: format!("SIMULATED000{n}"),
                ip: [10, 0, 0, n].into(),
                id: super::hex(&rand::random::<[u8; 16]>()),
            })
            .collect(),
    }
}
