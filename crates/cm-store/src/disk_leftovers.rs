//! What deleted accounts, and moves of others, left in a folder for disks that was away
//! (`disk_leftovers`, `docs/data-model.md`). Nothing else says who may delete it once the folder is
//! back, so the records outlast the accounts, the folders and [`Store::erase`].

use cm_model::{DiskLocationId, InstanceId};
use jiff::Timestamp;
use rusqlite::{Row, params};
use uuid::Uuid;

use crate::Store;
use crate::convert::{millis, parsed, parsed_optional, timestamp};
use crate::error::StoreError;

/// One folder an account left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskLeftoverRecord {
    /// The folder for disks it is in.
    pub location: DiskLocationId,
    /// Its name there.
    pub folder: String,
    /// The account, usually a deleted one.
    pub instance: InstanceId,
    /// The move whose marker it has to have. Without one it is the disk the account had.
    pub move_id: Option<Uuid>,
    /// Where the folder for disks was then.
    pub path: String,
    /// What the account was called.
    pub account: String,
    /// When the account was deleted, or its move given up.
    pub deleted_at: Timestamp,
}

impl Store {
    /// Oldest first.
    pub fn disk_leftovers(&self) -> Result<Vec<DiskLeftoverRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT location_id, folder, instance_id, move_id, path, account, deleted_at \
             FROM disk_leftovers ORDER BY deleted_at, location_id, folder",
        )?;
        let leftovers = statement
            .query_map([], leftover_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(leftovers)
    }

    /// Records all of `leftovers` or none; one that is recorded already is replaced.
    pub fn add_disk_leftovers(
        &mut self,
        leftovers: &[DiskLeftoverRecord],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        for leftover in leftovers {
            tx.execute(
                "INSERT OR REPLACE INTO disk_leftovers \
                 (location_id, folder, instance_id, move_id, path, account, deleted_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    leftover.location.to_string(),
                    leftover.folder,
                    leftover.instance.to_string(),
                    leftover.move_id.map(|id| id.to_string()),
                    leftover.path,
                    leftover.account,
                    millis(leftover.deleted_at),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Forgets `leftovers`; ones that are not recorded are fine.
    pub fn remove_disk_leftovers(
        &mut self,
        leftovers: &[DiskLeftoverRecord],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        for leftover in leftovers {
            tx.execute(
                "DELETE FROM disk_leftovers WHERE location_id = ?1 AND folder = ?2",
                params![leftover.location.to_string(), leftover.folder],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn leftover_from_row(row: &Row<'_>) -> rusqlite::Result<DiskLeftoverRecord> {
    Ok(DiskLeftoverRecord {
        location: parsed(row, "location_id", str::parse::<DiskLocationId>)?,
        folder: row.get("folder")?,
        instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
        move_id: parsed_optional(row, "move_id", str::parse::<Uuid>)?,
        path: row.get("path")?,
        account: row.get("account")?,
        deleted_at: timestamp(row, "deleted_at")?,
    })
}

#[cfg(test)]
#[path = "disk_leftovers_tests.rs"]
mod tests;
