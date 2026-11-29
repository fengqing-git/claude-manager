//! Portable saved rules. Import always requires an explicit enable afterwards.

use std::collections::HashSet;
use std::net::Ipv4Addr;

use cm_model::InstanceId;
use cm_store::PortForwardRecord;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SavedPortForward {
    pub id: String,
    pub instance: InstanceId,
    pub bind_address: String,
    pub host_port: u16,
    pub guest_port: u16,
    pub enabled: bool,
}

impl From<PortForwardRecord> for SavedPortForward {
    fn from(record: PortForwardRecord) -> Self {
        Self {
            id: record.id,
            instance: record.instance,
            bind_address: record.bind_address,
            host_port: record.host_port,
            guest_port: record.guest_port,
            enabled: record.enabled,
        }
    }
}

impl SavedPortForward {
    pub(crate) fn inactive(&self) -> PortForwardRecord {
        PortForwardRecord {
            id: self.id.clone(),
            instance: self.instance,
            bind_address: self.bind_address.clone(),
            host_port: self.host_port,
            guest_port: self.guest_port,
            enabled: false,
        }
    }
}

pub(crate) fn valid(records: &[SavedPortForward], accounts: &HashSet<InstanceId>) -> bool {
    let mut ids = HashSet::new();
    let mut bindings = HashSet::new();
    records.len() <= 64
        && records.iter().all(|record| {
            uuid::Uuid::parse_str(&record.id).is_ok_and(|id| !id.is_nil())
                && ids.insert(&record.id)
                && accounts.contains(&record.instance)
                && record.host_port > 0
                && record.guest_port > 0
                && record.bind_address.parse::<Ipv4Addr>().is_ok_and(|ip| {
                    ip.to_string() == record.bind_address
                        && (ip == Ipv4Addr::LOCALHOST || ip.is_private())
                })
                && (!record.enabled || bindings.insert((&record.bind_address, record.host_port)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_rules_preserve_addresses_but_require_explicit_enable() {
        let instance = InstanceId::generate();
        let mut rule = SavedPortForward {
            id: uuid::Uuid::now_v7().to_string(),
            instance,
            bind_address: "192.168.1.20".into(),
            host_port: 3001,
            guest_port: 3000,
            enabled: true,
        };
        assert!(valid(&[rule.clone()], &HashSet::from([instance])));
        let imported = rule.inactive();
        assert!(!imported.enabled);
        assert_eq!(imported.bind_address, "192.168.1.20");
        assert_eq!(imported.host_port, 3001);
        assert!(!valid(&[rule.clone()], &HashSet::new()));
        assert!(!valid(
            &[rule.clone(), rule.clone()],
            &HashSet::from([instance])
        ));
        rule.bind_address = "0.0.0.0".into();
        assert!(!valid(&[rule], &HashSet::from([instance])));
    }
}
