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
    /// Restored as SOCKS5 over a proxy whose node is still stored.
    pub(super) stale_cores: Vec<ProxyId>,
}

/// Reads the configuration, plans the restore, stages it in a transaction, stores the
/// credentials, and commits. If storing the credentials fails, the transaction is dropped
/// unwritten; if committing fails, the credentials are put back as they were.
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
    let existing_cores: HashSet<ProxyId> = current
        .proxies
        .iter()
        .filter(|proxy| !proxy.protocol.is_native())
        .map(|proxy| proxy.id)
        .collect();
    let staged = store.stage_restore(&plan.records)?;
    let written = match store_secrets(secrets, &plan.secrets, &existing, &existing_cores) {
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
    let known: HashSet<InstanceId> = current
        .instances
        .iter()
        .map(|instance| instance.id)
        .collect();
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
        stale_cores: plan
            .secrets
            .iter()
            .filter(|(id, secret)| {
                matches!(secret, LinkSecret::Socks(_)) && existing_cores.contains(id)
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

/// A secret replaced so far, with what it replaced.
enum Replaced {
    Credentials(ProxyId, Option<ProxyCredentials>),
    Core(ProxyId, Option<Zeroizing<Vec<u8>>>),
}

/// Secrets replaced so far, in order.
#[derive(Default)]
struct Written {
    replaced: Vec<Replaced>,
}

impl Written {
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

/// Stores the credentials or node of every restored proxy that has some. Proxies that already
/// existed may have them stored; those are read first so they can be put back.
fn store_secrets(
    secrets: &dyn SecretStore,
    wanted: &[(ProxyId, LinkSecret)],
    existing: &HashSet<ProxyId>,
    existing_cores: &HashSet<ProxyId>,
) -> Result<Written, SecretError> {
    let mut written = Written::default();
    for (id, secret) in wanted {
        let replaced = match secret {
            LinkSecret::Socks(None) => continue,
            LinkSecret::Socks(Some(credentials)) => {
                let stored = if existing.contains(id) {
                    secrets.proxy_credentials(*id)
                } else {
                    Ok(None)
                };
                stored.and_then(|previous| {
                    secrets
                        .set_proxy_credentials(*id, credentials)
                        .map(|()| Replaced::Credentials(*id, previous))
                })
            }
            LinkSecret::Core(spec) => {
                let stored = if existing_cores.contains(id) {
                    secrets.proxy_core(*id)
                } else {
                    Ok(None)
                };
                stored.and_then(|previous| {
                    secrets
                        .set_proxy_core(*id, spec.as_json().as_bytes())
                        .map(|()| Replaced::Core(*id, previous))
                })
            }
        };
        match replaced {
            Ok(replaced) => written.replaced.push(replaced),
            Err(error) => {
                written.undo(secrets);
                return Err(error);
            }
        }
    }
    Ok(written)
}

#[cfg(test)]
#[path = "hidden_tests.rs"]
mod hidden_tests;
