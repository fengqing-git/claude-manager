//! Servers as clients see them, from the store's records.

use cm_model::{InstanceId, SshServerId};
use cm_proto::{SshAuth, SshHostKey, SshKeyInfo, SshKeyOrigin, SshRoute, SshServer};
use cm_store::{SshAuthRecord, SshRouteRecord, SshServerRecord};

/// What one store read gives: every server and every access row.
#[derive(Debug, Default, Clone)]
pub(crate) struct Loaded {
    pub(crate) servers: Vec<SshServerRecord>,
    pub(crate) access: Vec<(SshServerId, InstanceId)>,
}

impl Loaded {
    pub(crate) fn server(&self, id: SshServerId) -> Option<&SshServerRecord> {
        self.servers.iter().find(|server| server.id == id)
    }

    pub(crate) fn accounts(&self, id: SshServerId) -> Vec<InstanceId> {
        self.access
            .iter()
            .filter(|(server, _)| *server == id)
            .map(|(_, instance)| *instance)
            .collect()
    }

    pub(crate) fn allows(&self, id: SshServerId, instance: InstanceId) -> bool {
        self.access.contains(&(id, instance))
    }

    pub(crate) fn views(&self) -> Vec<SshServer> {
        self.servers
            .iter()
            .map(|server| view(server, self.accounts(server.id)))
            .collect()
    }
}

pub(crate) fn view(record: &SshServerRecord, accounts: Vec<InstanceId>) -> SshServer {
    SshServer {
        id: record.id,
        name: record.name.clone(),
        host: record.host.clone(),
        port: record.port,
        user: record.user.clone(),
        auth: match &record.auth {
            SshAuthRecord::Password => SshAuth::Password,
            SshAuthRecord::Key {
                algorithm,
                fingerprint,
                public_key,
                origin,
                has_passphrase,
            } => SshAuth::Key(SshKeyInfo {
                algorithm: algorithm.clone(),
                fingerprint: fingerprint.clone(),
                public_key: public_key.clone(),
                origin: if origin == "generated" {
                    SshKeyOrigin::Generated
                } else {
                    SshKeyOrigin::Imported
                },
                has_passphrase: *has_passphrase,
            }),
        },
        route: route(record.route),
        host_key: record.host_key.as_deref().and_then(host_key),
        note: record.note.clone(),
        accounts,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

pub(crate) fn route(route: SshRouteRecord) -> SshRoute {
    match route {
        SshRouteRecord::Direct => SshRoute::Direct,
        SshRouteRecord::Jump(via) => SshRoute::Jump { via },
        SshRouteRecord::Proxy(proxy) => SshRoute::Proxy { proxy },
    }
}

pub(crate) fn route_record(route: SshRoute) -> SshRouteRecord {
    match route {
        SshRoute::Direct => SshRouteRecord::Direct,
        SshRoute::Jump { via } => SshRouteRecord::Jump(via),
        SshRoute::Proxy { proxy } => SshRouteRecord::Proxy(proxy),
    }
}

/// A stored host key line, shown; `None` if it no longer parses.
pub(crate) fn host_key(line: &str) -> Option<SshHostKey> {
    let key = cm_ssh::HostKey::parse_openssh(line).ok()?;
    Some(key_view(&key))
}

pub(crate) fn key_view(key: &cm_ssh::HostKey) -> SshHostKey {
    SshHostKey {
        algorithm: key.algorithm(),
        fingerprint: key.fingerprint(),
    }
}
