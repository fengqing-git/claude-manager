//! What one plugin was granted when it was installed: scopes of the daemon's methods, the
//! host's services, the domains it may reach, and for a plugin of accounts, its accounts.

use std::collections::BTreeSet;

use cm_model::InstanceId;
use cm_plugin_channel::RESERVED_PERMISSIONS;
use cm_plugin_channel::exports::AttachKind;
use cm_proto::plugin_api::Scope;
use thiserror::Error;

/// Who published the plugin, which sets its limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Tier {
    Regular,
    Partner,
    Official,
}

impl Tier {
    /// How many times the regular limits apply; `None` when there are none.
    pub(crate) fn factor(self) -> Option<u32> {
        match self {
            Self::Regular => Some(1),
            Self::Partner => Some(2),
            Self::Official => None,
        }
    }
}

/// A service of the plugin host that needs to be granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Service {
    Network,
    Notify,
    Storage,
    Ui,
}

impl Service {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "network" => Self::Network,
            "notify" => Self::Notify,
            "storage" => Self::Storage,
            "ui" => Self::Ui,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum GrantError {
    #[error("unknown permission {0:?}")]
    UnknownPermission(String),
    #[error("{0:?} is not a domain")]
    Domain(String),
}

#[derive(Debug, Clone)]
pub(crate) struct Grant {
    kind: AttachKind,
    tier: Tier,
    scopes: Vec<Scope>,
    services: BTreeSet<Service>,
    reserved: BTreeSet<&'static str>,
    domains: Vec<String>,
    accounts: BTreeSet<InstanceId>,
}

impl Grant {
    /// `permissions` as the signed document names them, with those it implies; every plugin has
    /// its storage. Names this daemon does not know are refused rather than ignored.
    pub(crate) fn new(
        kind: AttachKind,
        tier: Tier,
        permissions: &[String],
        domains: &[String],
        accounts: Vec<InstanceId>,
    ) -> Result<Self, GrantError> {
        let mut scopes = Vec::new();
        let mut services = BTreeSet::from([Service::Storage]);
        let mut reserved = BTreeSet::new();
        for name in permissions {
            if let Some(service) = Service::parse(name) {
                services.insert(service);
            } else if let Some(kept) = RESERVED_PERMISSIONS.iter().find(|kept| **kept == name) {
                reserved.insert(*kept);
            } else {
                let scope = serde_json::from_value::<Scope>(serde_json::Value::from(name.as_str()))
                    .map_err(|_| GrantError::UnknownPermission(name.clone()))?;
                if !scopes.contains(&scope) {
                    scopes.push(scope);
                }
            }
        }
        let domains = domains
            .iter()
            .map(|domain| normal_domain(domain).ok_or_else(|| GrantError::Domain(domain.clone())))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            kind,
            tier,
            scopes,
            services,
            reserved,
            domains,
            accounts: accounts.into_iter().collect(),
        })
    }

    pub(crate) fn kind(&self) -> AttachKind {
        self.kind
    }

    pub(crate) fn tier(&self) -> Tier {
        self.tier
    }

    pub(crate) fn is_account_level(&self) -> bool {
        self.kind == AttachKind::Account
    }

    pub(crate) fn has_scope(&self, scope: Scope) -> bool {
        self.scopes.contains(&scope)
    }

    pub(crate) fn has(&self, service: Service) -> bool {
        self.services.contains(&service)
    }

    /// What this grant names of the permissions only native official plugins may have
    /// ([`RESERVED_PERMISSIONS`]).
    pub(crate) fn reserved(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.reserved.iter().copied()
    }

    /// Whether the plugin may act for `account`: any account for a plugin of the whole app,
    /// its own for a plugin of accounts.
    pub(crate) fn may_act_for(&self, account: InstanceId) -> bool {
        !self.is_account_level() || self.accounts.contains(&account)
    }

    pub(crate) fn accounts(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.accounts.iter().copied()
    }

    /// Whether `host` is one of the domains, exactly.
    pub(crate) fn declares(&self, host: &str) -> bool {
        normal_domain(host).is_some_and(|host| self.domains.contains(&host))
    }

    pub(crate) fn domains(&self) -> &[String] {
        &self.domains
    }

    /// Every permission by its manifest name, in order, for the plugin's start configuration.
    pub(crate) fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .scopes
            .iter()
            .filter_map(|scope| serde_json::to_value(scope).ok())
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();
        names.extend(self.services.iter().map(|service| {
            match service {
                Service::Network => "network",
                Service::Notify => "notify",
                Service::Storage => "storage",
                Service::Ui => "ui",
            }
            .to_owned()
        }));
        names.extend(self.reserved.iter().map(|name| (*name).to_owned()));
        names.sort();
        names
    }
}

/// A host name in lower case without its final dot; `None` for anything else, IP addresses
/// included.
pub(crate) fn normal_domain(domain: &str) -> Option<String> {
    let domain = domain
        .strip_suffix('.')
        .unwrap_or(domain)
        .to_ascii_lowercase();
    if domain.is_empty() || domain.len() > 253 || domain.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }
    let labels_fit = domain.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    });
    let has_name = domain
        .rsplit('.')
        .next()
        .is_some_and(|top| top.bytes().any(|byte| byte.is_ascii_lowercase()));
    (labels_fit && has_name && domain.contains('.')).then_some(domain)
}
