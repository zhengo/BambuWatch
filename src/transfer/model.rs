pub use super::scope::Scope;
use super::{Fault, Result, wire::*};
use crate::store::{self, Config, Device};
use std::collections::HashSet;
#[derive(Clone)]
pub struct Plan {
    pub offer: Offer,
    pub original: Config,
    pub choices: Vec<Option<Op>>,
}
fn safe_label(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= 32
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
pub struct Prepared {
    pub config: Config,
    pub changed: Vec<usize>,
    pub result: Outcome,
}
impl Plan {
    pub fn new(mut offer: Offer, original: Config, net: Scope) -> Result<Self> {
        if !(1..=16).contains(&offer.items.len()) {
            return Err(Fault::Invalid);
        }
        let mut sns = HashSet::new();
        let mut ids = HashSet::new();
        let mut ips = HashSet::new();
        for v in &mut offer.items {
            v.sn.make_ascii_uppercase();
            if !valid_id(&v.id)
                || !crate::discovery::serial(&v.sn)
                || !safe_label(&v.name)
                || !safe_label(&v.model)
                || !net.permits(v.ip)
            {
                return Err(Fault::Invalid);
            }
            if !ids.insert(v.id.clone())
                || !ips.insert(v.ip)
                || !sns.insert(v.sn.clone())
                || original
                    .devices
                    .iter()
                    .any(|d| d.ip == v.ip && !d.sn.eq_ignore_ascii_case(&v.sn))
                || original
                    .devices
                    .iter()
                    .filter(|d| d.sn.eq_ignore_ascii_case(&v.sn))
                    .count()
                    > 1
            {
                return Err(Fault::Conflict);
            }
        }
        let choices = vec![None; offer.items.len()];
        Ok(Self {
            offer,
            original,
            choices,
        })
    }
    pub fn existing(&self, i: usize) -> Option<usize> {
        self.original
            .devices
            .iter()
            .position(|d| d.sn.eq_ignore_ascii_case(&self.offer.items[i].sn))
    }
    pub fn selected(&self) -> Result<Accept> {
        let mut selection = Vec::new();
        for (i, item) in self.offer.items.iter().enumerate() {
            if let Some(action) = self.choices[i] {
                if (action == Op::Add) != self.existing(i).is_none() {
                    return Err(Fault::Conflict);
                }
                selection.push(Pick {
                    id: item.id.clone(),
                    action,
                })
            }
        }
        if selection.is_empty() {
            return Err(Fault::Empty);
        }
        Ok(Accept { selection })
    }
    pub fn prepare(&self, grant: Grant) -> Result<Prepared> {
        let approved = self.selected()?.selection;
        if grant.entries.len() != approved.len() {
            return Err(Fault::Invalid);
        }
        for (e, p) in grant.entries.iter().zip(&approved) {
            if e.id != p.id
                || e.action != p.action
                || e.access.is_some() != (e.action != Op::Update)
            {
                return Err(Fault::Invalid);
            }
        }
        let mut config = self.original.clone();
        let mut changed = Vec::new();
        let mut result = Outcome {
            status: "committed".into(),
            added: 0,
            updated: 0,
            skipped: self.offer.items.len() - approved.len(),
        };
        for e in grant.entries {
            let item = self
                .offer
                .items
                .iter()
                .find(|a| a.id == e.id)
                .ok_or(Fault::Invalid)?;
            let protect = || {
                store::crypt(&e.access.as_ref().ok_or(Fault::Invalid)?[..], true)
                    .map_err(|_| Fault::Save)
            };
            let pos = if e.action == Op::Add {
                config.devices.push(Device {
                    name: item.name.clone(),
                    sn: item.sn.clone(),
                    ip: item.ip,
                    model: item.model.clone(),
                    protected: protect()?,
                });
                result.added += 1;
                config.devices.len() - 1
            } else {
                let idx = config
                    .devices
                    .iter()
                    .position(|d| d.sn.eq_ignore_ascii_case(&item.sn))
                    .ok_or(Fault::Conflict)?;
                let device = &mut config.devices[idx];
                device.ip = item.ip;
                device.model = item.model.clone();
                if e.action == Op::ReplaceAccess {
                    device.protected = protect()?
                }
                result.updated += 1;
                idx
            };
            changed.push(pos)
        }
        Ok(Prepared {
            config,
            changed,
            result,
        })
    }
}
impl Prepared {
    pub fn commit(
        &self,
        expected: &Config,
        current: &mut Config,
        save: impl FnOnce(&Config) -> Result<()>,
    ) -> Result<()> {
        if expected != current {
            return Err(Fault::Conflict);
        }
        save(&self.config)?;
        *current = self.config.clone();
        Ok(())
    }
}
