//! The accounts this computer's own `ssh` may reach. A settings backup never carries them.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::params;

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;

/// SSH access turned on for one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshAccessRecord {
    pub instance: InstanceId,
    pub created_at: Timestamp,
}

impl Store {
    /// Every account with SSH access, in the order it was turned on.
    pub fn list_ssh_access(&self) -> Result<Vec<SshAccessRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT instance_id, created_at FROM ssh_access ORDER BY created_at, instance_id",
        )?;
        let records = statement
            .query_map([], |row| {
                Ok(SshAccessRecord {
                    instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    created_at: timestamp(row, "created_at")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }

    pub fn is_ssh_access_enabled(&self, instance: InstanceId) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM ssh_access WHERE instance_id = ?1)",
            [instance.to_string()],
            |row| row.get(0),
        )?)
    }

    /// Turns SSH access on for `instance`. Returns whether that changed anything: an account
    /// that already has it keeps the time it was first turned on.
    pub fn enable_ssh_access(
        &mut self,
        instance: InstanceId,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM instances WHERE id = ?1)",
            [instance.to_string()],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(StoreError::NotFound {
                what: "account",
                id: instance.to_string(),
            });
        }
        let added = tx.execute(
            "INSERT INTO ssh_access (instance_id, created_at) VALUES (?1, ?2) \
             ON CONFLICT DO NOTHING",
            params![instance.to_string(), millis(now)],
        )?;
        tx.commit()?;
        Ok(added > 0)
    }

    /// Turns SSH access off for `instance`. Returns whether it was on.
    pub fn disable_ssh_access(&mut self, instance: InstanceId) -> Result<bool, StoreError> {
        let removed = self.conn.execute(
            "DELETE FROM ssh_access WHERE instance_id = ?1",
            [instance.to_string()],
        )?;
        Ok(removed > 0)
    }
}
