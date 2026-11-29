//! Each account's own folder on this computer, which the daemon makes and shares with that
//! account only. A settings backup never carries them.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;

/// Where one account's own folder is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRecord {
    pub instance: InstanceId,
    /// Canonical path on this computer, as the folder was first made.
    pub path: String,
    pub created_at: Timestamp,
}

impl Store {
    /// Every account's own folder, sorted by path.
    pub fn list_workspaces(&self) -> Result<Vec<WorkspaceRecord>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT instance_id, path, created_at FROM workspaces ORDER BY path")?;
        let records = statement
            .query_map([], workspace_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }

    pub fn workspace(&self, instance: InstanceId) -> Result<Option<WorkspaceRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT instance_id, path, created_at FROM workspaces WHERE instance_id = ?1",
                [instance.to_string()],
                workspace_from_row,
            )
            .optional()?)
    }

    /// Records `path` as the account's own folder, unless it has one already: an account
    /// keeps the first path for good. Returns the record and whether it is new.
    pub fn record_workspace(
        &mut self,
        instance: InstanceId,
        path: &str,
        now: Timestamp,
    ) -> Result<(WorkspaceRecord, bool), StoreError> {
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
        // Only a second row for the account is skipped; a path another account has fails.
        let added = tx.execute(
            "INSERT INTO workspaces (instance_id, path, created_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (instance_id) DO NOTHING",
            params![instance.to_string(), path, millis(now)],
        )?;
        let record = tx.query_row(
            "SELECT instance_id, path, created_at FROM workspaces WHERE instance_id = ?1",
            [instance.to_string()],
            workspace_from_row,
        )?;
        tx.commit()?;
        Ok((record, added > 0))
    }
}

fn workspace_from_row(row: &Row<'_>) -> rusqlite::Result<WorkspaceRecord> {
    Ok(WorkspaceRecord {
        instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
        path: row.get("path")?,
        created_at: timestamp(row, "created_at")?,
    })
}
