//! Writing a restored backup in one transaction, which the caller commits only after its own
//! part (the proxies' credentials) has succeeded too.

use cm_model::{Instance, Preferences, Proxy, Slot};
use jiff::Timestamp;
use rusqlite::Transaction;
use std::collections::HashSet;

use crate::error::StoreError;
use crate::folders::{self, FolderRecord};
use crate::{Store, instances, preferences, proxies};

/// What a restore writes. Proxies and accounts replace the rows with the same id; folders are
/// matched by path, and their accounts are added to the existing access. Nothing is deleted.
#[derive(Debug, Clone)]
pub struct RestoreRecords {
    pub proxies: Vec<Proxy>,
    /// New accounts need a free slot; existing ones keep theirs whatever this says. LAN access
    /// is always written off.
    pub instances: Vec<Instance>,
    pub folders: Vec<FolderRecord>,
    /// Saved listeners imported inactive; enabling is a separate explicit action.
    pub port_forwards: Vec<crate::PortForwardRecord>,
    /// Raised to this value, never lowered.
    pub next_slot: Slot,
    pub preferences: Preferences,
    /// When the folder access is granted.
    pub restored_at: Timestamp,
}

/// A restore that is written but not committed. Dropping it rolls everything back.
#[derive(Debug)]
pub struct StagedRestore<'a> {
    pub(crate) tx: Transaction<'a>,
    new_instances: HashSet<cm_model::InstanceId>,
}

impl StagedRestore<'_> {
    /// Account archives may preserve identity only for a newly inserted account.
    pub fn restore_browser_identity(
        &mut self,
        id: cm_model::InstanceId,
        identity: &crate::BrowserIdentity,
    ) -> Result<(), StoreError> {
        if !self.new_instances.contains(&id)
            || !crate::is_supported_browser_fingerprint_version(identity.algorithm_version)
            || identity.encryption_version != crate::BROWSER_ENCRYPTION_VERSION
            || identity
                .encryption_key_id
                .is_none_or(|id| id.as_uuid().is_nil())
        {
            return Err(StoreError::Corrupt("invalid imported browser identity"));
        }
        let changed = self.tx.execute(
            "UPDATE browser_identities SET seed = ?2, algorithm_version = ?3, encryption_version = ?4, encryption_key_id = ?5 WHERE instance_id = ?1",
            rusqlite::params![id.to_string(), identity.seed.as_slice(), identity.algorithm_version, identity.encryption_version, identity.encryption_key_id.map(|id| id.to_string())],
        )?;
        if changed != 1 {
            return Err(StoreError::Corrupt("missing imported browser identity"));
        }
        self.new_instances.remove(&id);
        Ok(())
    }

    pub fn commit(self) -> Result<(), StoreError> {
        self.tx.commit()?;
        Ok(())
    }
}

impl Store {
    /// Writes `records` without committing them.
    pub fn stage_restore(
        &mut self,
        records: &RestoreRecords,
    ) -> Result<StagedRestore<'_>, StoreError> {
        let tx = self.conn.transaction()?;
        let mut new_instances = HashSet::new();
        // Names are unique, so restored rows that trade names with each other first move out
        // of the way. An id is never a valid name, so it can't collide with one.
        for proxy in &records.proxies {
            tx.execute(
                "UPDATE proxies SET name = id WHERE id = ?1",
                [proxy.id.to_string()],
            )?;
        }
        for instance in &records.instances {
            tx.execute(
                "UPDATE instances SET name = id WHERE id = ?1",
                [instance.id.to_string()],
            )?;
        }
        for proxy in &records.proxies {
            proxies::upsert(&tx, proxy)?;
        }
        for instance in &records.instances {
            tx.execute(
                "DELETE FROM browser_local_services WHERE instance_id = ?1",
                [instance.id.to_string()],
            )?;
            // A backup carries no SSH access, SSH servers or collaboration setting, and a
            // restored account starts without them.
            tx.execute(
                "DELETE FROM ssh_access WHERE instance_id = ?1",
                [instance.id.to_string()],
            )?;
            tx.execute(
                "DELETE FROM ssh_server_access WHERE instance_id = ?1",
                [instance.id.to_string()],
            )?;
            tx.execute(
                "DELETE FROM team_settings WHERE instance_id = ?1",
                [instance.id.to_string()],
            )?;
            let existed: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM instances WHERE id = ?1)",
                [instance.id.to_string()],
                |row| row.get(0),
            )?;
            // Reaching the LAN is turned on again by the user, never by a restore or an import.
            let instance = Instance {
                lan_access: false,
                ..instance.clone()
            };
            instances::upsert(&tx, &instance)?;
            if !existed {
                crate::browser::insert(&tx, instance.id)?;
                new_instances.insert(instance.id);
            }
        }
        for record in &records.folders {
            folders::merge(&tx, record, records.restored_at)?;
        }
        for record in &records.port_forwards {
            let mut record = record.clone();
            record.enabled = false;
            crate::port_forwards::save(&tx, &record)?;
        }
        instances::raise_next_slot(&tx, records.next_slot)?;
        preferences::save(&tx, &records.preferences)?;
        Ok(StagedRestore { tx, new_instances })
    }
}
