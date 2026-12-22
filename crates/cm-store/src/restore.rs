//! Writing a restored backup in one transaction, which the caller commits only after its own
//! part (the proxies' credentials) has succeeded too.

use cm_model::{Instance, Preferences, Proxy, Slot};
use jiff::Timestamp;
use rusqlite::Transaction;

use crate::error::StoreError;
use crate::folders::{self, FolderRecord};
use crate::{Store, instances, preferences, proxies, region};

/// What a restore writes. Proxies and accounts replace the rows with the same id; folders are
/// matched by path, and their accounts are added to the existing access. Nothing is deleted, but
/// every time zone that one of the proxies confirmed has to be confirmed again.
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
}

impl StagedRestore<'_> {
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
        // One may go through another that comes later, so they are all there before any does.
        for proxy in &records.proxies {
            let alone = Proxy {
                front_id: None,
                ..proxy.clone()
            };
            proxies::upsert(&tx, &alone)?;
        }
        for proxy in records.proxies.iter().filter(|p| p.front_id.is_some()) {
            proxies::upsert(&tx, proxy)?;
        }
        // The way to them may be another one now, also for accounts that are not restored.
        region::forget_confirmed(&tx, records.proxies.iter().map(|proxy| proxy.id))?;
        for instance in &records.instances {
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
            // Reaching the LAN is turned on again by the user, never by a restore or an import.
            let instance = Instance {
                lan_access: false,
                ..instance.clone()
            };
            instances::upsert(&tx, &instance)?;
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
        Ok(StagedRestore { tx })
    }
}
