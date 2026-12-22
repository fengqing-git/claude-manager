//! The folders outside the data folder that hold accounts' Linux disks (`disk_locations`,
//! `docs/data-model.md`). An account refers to its folder by id, so one whose drive letter or
//! mount point changed is corrected here alone.

use cm_model::{DiskLocationId, InstanceId, Slot};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{converted, millis, parsed, parsed_optional, timestamp};
use crate::error::StoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskLocationRecord {
    /// Also in the folder's `location.json`.
    pub id: DiskLocationId,
    /// Absolute and canonical: the folder itself, with one folder in it for each account.
    pub path: String,
    pub created_at: Timestamp,
}

impl Store {
    /// Oldest first.
    pub fn disk_locations(&self) -> Result<Vec<DiskLocationRecord>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id, path, created_at FROM disk_locations ORDER BY created_at, id")?;
        let locations = statement
            .query_map([], location_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(locations)
    }

    pub fn add_disk_location(&mut self, location: &DiskLocationRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        ensure_path_free(&tx, &location.path, location.id)?;
        let added = tx.execute(
            "INSERT INTO disk_locations (id, path, created_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (id) DO NOTHING",
            params![
                location.id.to_string(),
                location.path,
                millis(location.created_at)
            ],
        )?;
        if added == 0 {
            return Err(StoreError::DiskLocationTaken(location.id.to_string()));
        }
        tx.commit()?;
        Ok(())
    }

    /// Records where the folder is now; the accounts with their disk in it follow.
    pub fn relocate_disk_location(
        &mut self,
        id: DiskLocationId,
        path: &str,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        ensure_path_free(&tx, path, id)?;
        let changed = tx.execute(
            "UPDATE disk_locations SET path = ?2 WHERE id = ?1",
            params![id.to_string(), path],
        )?;
        if changed == 0 {
            return Err(not_found(id));
        }
        tx.commit()?;
        Ok(())
    }

    /// Refused while an account's disk is there or on its way there or from there, and while new
    /// accounts go there.
    pub fn remove_disk_location(&mut self, id: DiskLocationId) -> Result<(), StoreError> {
        let is_for_new_accounts = self.load_preferences()?.new_account_disk_location == Some(id);
        let tx = self.conn.transaction()?;
        let users = users(&tx, id)?;
        if is_for_new_accounts || !users.is_empty() {
            return Err(StoreError::DiskLocationInUse { users });
        }
        let removed = tx.execute("DELETE FROM disk_locations WHERE id = ?1", [id.to_string()])?;
        if removed == 0 {
            return Err(not_found(id));
        }
        tx.commit()?;
        Ok(())
    }
}

/// Which folder the account's disk is in; `None` is the data folder.
pub(crate) fn location_of(
    conn: &Connection,
    instance: InstanceId,
) -> Result<Option<DiskLocationId>, StoreError> {
    conn.query_row(
        "SELECT disk_location_id FROM instances WHERE id = ?1",
        [instance.to_string()],
        |row| parsed_optional(row, "disk_location_id", str::parse::<DiskLocationId>),
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound {
        what: "account",
        id: instance.to_string(),
    })
}

/// Deletes the folders' records nothing refers to any more, and says which.
pub(crate) fn erase_unused(conn: &Connection) -> Result<Vec<DiskLocationRecord>, StoreError> {
    let mut statement = conn.prepare(
        "DELETE FROM disk_locations WHERE NOT EXISTS (SELECT 1 FROM instances \
         WHERE disk_location_id = disk_locations.id) AND NOT EXISTS (SELECT 1 FROM disk_moves \
         WHERE disk_locations.id IN (from_location_id, to_location_id)) \
         RETURNING id, path, created_at",
    )?;
    let erased = statement
        .query_map([], location_from_row)?
        .collect::<Result<_, _>>()?;
    Ok(erased)
}

fn users(conn: &Connection, id: DiskLocationId) -> Result<Vec<Slot>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT slot FROM instances LEFT JOIN disk_moves ON instance_id = id \
         WHERE ?1 IN (disk_location_id, from_location_id, to_location_id) ORDER BY slot",
    )?;
    let users = statement
        .query_map([id.to_string()], |row| {
            converted(row, "slot", <Slot as TryFrom<u32>>::try_from)
        })?
        .collect::<Result<_, _>>()?;
    Ok(users)
}

fn ensure_path_free(
    conn: &Connection,
    path: &str,
    except: DiskLocationId,
) -> Result<(), StoreError> {
    let is_taken: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM disk_locations WHERE path = ?1 AND id <> ?2)",
        params![path, except.to_string()],
        |row| row.get(0),
    )?;
    if is_taken {
        return Err(StoreError::DiskLocationTaken(path.to_owned()));
    }
    Ok(())
}

fn not_found(id: DiskLocationId) -> StoreError {
    StoreError::NotFound {
        what: "disk location",
        id: id.to_string(),
    }
}

fn location_from_row(row: &Row<'_>) -> rusqlite::Result<DiskLocationRecord> {
    Ok(DiskLocationRecord {
        id: parsed(row, "id", str::parse::<DiskLocationId>)?,
        path: row.get("path")?,
        created_at: timestamp(row, "created_at")?,
    })
}

#[cfg(test)]
#[path = "disk_locations_tests.rs"]
pub(crate) mod tests;
