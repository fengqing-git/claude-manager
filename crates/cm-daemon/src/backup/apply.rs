//! Writing a planned restore: the database and the Keychain succeed or fail together. Runs on
//! the store's thread with the store locked, so nothing else changes the configuration in
//! between, and the work finishes even if the request that asked for it goes away.

use std::collections::{HashMap, HashSet};

use cm_model::{Instance, InstanceId, Preferences, Proxy, ProxyCredentials, ProxyId};
use cm_platform::{SecretError, SecretStore};
use cm_proto::{ApiError, RestoreReport};
use cm_proxy_link::LinkSecret;
use cm_store::{FolderRecord, Store, StoreError};
use jiff::Timestamp;
use zeroize::Zeroizing;

use super::format::{Payload, Settings};
use super::plan::{self, FolderScan};
use crate::errors::{Chain, api};

/// A committed restore, as now stored.
pub(super) struct Applied {
    pub(super) report: RestoreReport,
    pub(super) proxies: Vec<Proxy>,
    pub(super) instances: Vec<Instance>,
    /// Accounts the restore created.
    pub(super) created: HashSet<InstanceId>,
    pub(super) folders: Vec<FolderRecord>,
    pub(super) preferences: Preferences,
    /// Restored without credentials, but some may still be stored from before.
    pub(super) stale_credentials: Vec<ProxyId>,
}

/// Reads the configuration, plans the restore, stages it in a transaction, stores the
/// proxies' secrets, and commits. If storing a secret fails, the transaction is dropped
/// unwritten; if committing fails, the secrets are put back as they were.
pub(super) fn apply(
    store: &mut Store,
    secrets: &dyn SecretStore,
    backup: &Payload,
    scans: &HashMap<String, FolderScan>,
    now: Timestamp,
) -> Result<Result<Applied, ApiError>, StoreError> {
    let current = settings(store)?;
    if let Err(error) = leaves_hidden_proxies_alone(store, backup) {
        return Ok(Err(error));
    }
    let plan = match plan::plan(&current, backup, scans, now) {
        Ok(plan) => plan,
        Err(error) => return Ok(Err(error)),
    };
    let existing: HashSet<ProxyId> = current.proxies.iter().map(|proxy| proxy.id).collect();
    let known: HashSet<InstanceId> = current
        .instances
        .iter()
        .map(|instance| instance.id)
        .collect();
    let mut staged = store.stage_restore(&plan.records)?;
    for instance in &plan.records.instances {
        if !known.contains(&instance.id) {
            crate::providers::accounts::save_left_behind(&mut staged, instance)?;
        }
    }
    let written = match store_secrets(secrets, &plan.secrets, &existing) {
        Ok(written) => written,
        Err(error) => return Ok(Err(api(error))),
    };
    if let Err(error) = staged.commit() {
        written.undo(secrets);
        return Err(error);
    }

    let proxy_ids: HashSet<ProxyId> = plan.records.proxies.iter().map(|proxy| proxy.id).collect();
    let instance_ids: HashSet<InstanceId> = plan
        .records
        .instances
        .iter()
        .map(|instance| instance.id)
        .collect();
    let paths: HashSet<&str> = backup
        .folders
        .iter()
        .map(|folder| folder.path.as_str())
        .collect();
    let mut proxies = store.list_proxies()?;
    proxies.retain(|proxy| proxy_ids.contains(&proxy.id));
    let mut instances = store.list_instances()?;
    instances.retain(|instance| instance_ids.contains(&instance.id));
    let mut folders = store.list_folders()?;
    folders.retain(|record| paths.contains(record.folder.path.as_str()));
    Ok(Ok(Applied {
        created: instance_ids.difference(&known).copied().collect(),
        stale_credentials: plan
            .secrets
            .iter()
            .filter(|(id, secret)| {
                !matches!(secret, LinkSecret::Socks(Some(_))) && existing.contains(id)
            })
            .map(|(id, _)| *id)
            .collect(),
        preferences: store.load_preferences()?,
        report: plan.report,
        proxies,
        instances,
        folders,
    }))
}

/// A restore never touches a hidden proxy or a company-managed account, and never gives a
/// hidden proxy to another account: a backup that names any (made by hand, since backups leave
/// them out) is refused whole.
fn leaves_hidden_proxies_alone(store: &Store, backup: &Payload) -> Result<(), ApiError> {
    let hidden = store.hidden_proxies().map_err(api)?;
    let mut owners = store.company_managed().map_err(api)?;
    owners.extend(
        store
            .list_instances()
            .map_err(api)?
            .into_iter()
            .filter(|instance| instance.proxy_id.is_some_and(|id| hidden.contains(&id)))
            .map(|instance| instance.id),
    );
    let names_hidden = backup
        .proxies
        .iter()
        .any(|proxy| hidden.contains(&proxy.id))
        || backup.instances.iter().any(|instance| {
            owners.contains(&instance.id)
                || instance.proxy_id.is_some_and(|id| hidden.contains(&id))
        });
    if names_hidden {
        return Err(crate::errors::proxy_managed());
    }
    Ok(())
}

/// What a new backup holds: everything stored but company-managed accounts and accounts with
/// a hidden proxy, which stay on this computer (their proxy may never leave it in a file the
/// user can open, and a restore must not unlock it).
pub(super) fn backup_settings(store: &Store) -> Result<Settings, StoreError> {
    let mut settings = settings(store)?;
    let hidden = store.hidden_proxies()?;
    let mut left_out: HashSet<InstanceId> = store.company_managed()?.into_iter().collect();
    left_out.extend(
        settings
            .instances
            .iter()
            .filter(|instance| instance.proxy_id.is_some_and(|id| hidden.contains(&id)))
            .map(|instance| instance.id),
    );
    settings
        .instances
        .retain(|instance| !left_out.contains(&instance.id));
    settings
        .port_forwards
        .retain(|rule| !left_out.contains(&rule.instance));
    for record in &mut settings.folders {
        record.instances.retain(|id| !left_out.contains(id));
        record.read_only.retain(|id| !left_out.contains(id));
    }
    settings
        .folders
        .retain(|record| !record.instances.is_empty());
    Ok(settings)
}

/// Everything stored, read in one go.
pub(super) fn settings(store: &Store) -> Result<Settings, StoreError> {
    Ok(Settings {
        instances: store.list_instances()?,
        proxies: store.list_proxies()?,
        folders: store.list_folders()?,
        port_forwards: store.port_forwards()?,
        next_slot: store.next_slot()?,
        preferences: store.load_preferences()?,
    })
}

/// A secret replaced or removed so far, with what was stored before.
enum Replaced {
    Credentials(ProxyId, Option<ProxyCredentials>),
    Core(ProxyId, Option<Zeroizing<Vec<u8>>>),
}

/// Secrets replaced or removed so far, in order.
#[derive(Default)]
struct Written {
    replaced: Vec<Replaced>,
}

impl Written {
    /// Stores one restored proxy's credentials or node. A node still stored for a proxy that
    /// is restored without one goes in the same step: it contradicts the restored record, and
    /// no account could use the proxy.
    fn replace(
        &mut self,
        secrets: &dyn SecretStore,
        id: ProxyId,
        secret: &LinkSecret,
        is_existing: bool,
    ) -> Result<(), SecretError> {
        let stored_core = secrets.proxy_core(id)?;
        match secret {
            LinkSecret::Core(spec) => {
                secrets.set_proxy_core(id, spec.as_json().as_bytes())?;
                self.replaced.push(Replaced::Core(id, stored_core));
            }
            LinkSecret::Socks(credentials) => {
                if stored_core.is_some() {
                    secrets.delete_proxy_core(id)?;
                    self.replaced.push(Replaced::Core(id, stored_core));
                }
                if let Some(credentials) = credentials {
                    let previous = if is_existing {
                        secrets.proxy_credentials(id)?
                    } else {
                        None
                    };
                    secrets.set_proxy_credentials(id, credentials)?;
                    self.replaced.push(Replaced::Credentials(id, previous));
                }
            }
        }
        Ok(())
    }

    /// Puts back what was stored before, most recent first. A failure is only logged: the
    /// restore has failed already, and the original error is the one worth reporting.
    fn undo(self, secrets: &dyn SecretStore) {
        for replaced in self.replaced.into_iter().rev() {
            let (id, undone) = match replaced {
                Replaced::Credentials(id, Some(credentials)) => {
                    (id, secrets.set_proxy_credentials(id, &credentials))
                }
                Replaced::Credentials(id, None) => (id, secrets.delete_proxy_credentials(id)),
                Replaced::Core(id, Some(json)) => (id, secrets.set_proxy_core(id, &json)),
                Replaced::Core(id, None) => (id, secrets.delete_proxy_core(id)),
            };
            if let Err(error) = undone {
                tracing::warn!(proxy = %id, error = %Chain(&error), "could not put back a proxy's secret after a failed restore");
            }
        }
    }
}

/// Stores the credentials or node of every restored proxy that has some. What was stored
/// before is read first so it can be put back.
fn store_secrets(
    secrets: &dyn SecretStore,
    wanted: &[(ProxyId, LinkSecret)],
    existing: &HashSet<ProxyId>,
) -> Result<Written, SecretError> {
    let mut written = Written::default();
    for (id, secret) in wanted {
        if let Err(error) = written.replace(secrets, *id, secret, existing.contains(id)) {
            written.undo(secrets);
            return Err(error);
        }
    }
    Ok(written)
}

#[cfg(test)]
#[path = "front_node_tests.rs"]
mod front_node_tests;

#[cfg(test)]
#[path = "front_proxy_tests.rs"]
mod front_proxy_tests;

#[cfg(test)]
#[path = "hidden_tests.rs"]
mod hidden_tests;
