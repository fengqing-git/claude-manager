//! Moving an account's Linux disk to another folder (`disk_moves`, `docs/data-model.md`): how far
//! the move of each account is, so that one cut short is undone or finished at the next start.
//! Which disk the account has changes only in [`Store::switch_disk`] and
//! [`Store::switch_disk_back`], together with the move's step.

use std::str::FromStr;

use cm_model::{DiskLocationId, InstanceId, ParseEnumError};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use crate::Store;
use crate::convert::{converted, millis, parsed, parsed_optional, timestamp};
use crate::disk_locations::location_of;
use crate::error::StoreError;

const COLUMNS: &str = "instance_id, move_id, from_location_id, to_location_id, step, started_at, \
     total_bytes, error";

/// How far a move is, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskMoveStep {
    /// Keeping the account from starting.
    Holding,
    /// Whether the new folder takes the disk.
    Checking,
    Copying,
    /// Comparing the copy with the original.
    Verifying,
    /// The copy is complete and about to become the account's disk.
    Switching,
    /// The account has the new disk; the old one stays until Linux started from the new one.
    Confirming,
    RemovingOld,
}

impl DiskMoveStep {
    pub const ALL: &[Self] = &[
        Self::Holding,
        Self::Checking,
        Self::Copying,
        Self::Verifying,
        Self::Switching,
        Self::Confirming,
        Self::RemovingOld,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Holding => "holding",
            Self::Checking => "checking",
            Self::Copying => "copying",
            Self::Verifying => "verifying",
            Self::Switching => "switching",
            Self::Confirming => "confirming",
            Self::RemovingOld => "removing_old",
        }
    }

    /// Whether the account has the new disk by then.
    pub fn is_switched(self) -> bool {
        matches!(self, Self::Confirming | Self::RemovingOld)
    }
}

impl FromStr for DiskMoveStep {
    type Err = ParseEnumError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|step| step.as_str() == text)
            .ok_or_else(|| ParseEnumError {
                kind: "disk move step",
                value: text.to_owned(),
            })
    }
}

/// The one move an account may have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskMoveRecord {
    pub instance: InstanceId,
    pub move_id: Uuid,
    /// `None` is the data folder.
    pub from: Option<DiskLocationId>,
    pub to: Option<DiskLocationId>,
    pub step: DiskMoveStep,
    pub started_at: Timestamp,
    /// How much there is to copy, once measured.
    pub total_bytes: Option<u64>,
    /// Why it stopped where it is.
    pub error: Option<String>,
}

impl DiskMoveRecord {
    /// Where the account's disk is while the move is at `step`.
    fn location_at(&self, step: DiskMoveStep) -> Option<DiskLocationId> {
        if step.is_switched() {
            self.to
        } else {
            self.from
        }
    }
}

impl Store {
    /// Oldest first.
    pub fn disk_moves(&self) -> Result<Vec<DiskMoveRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM disk_moves ORDER BY started_at, instance_id"
        ))?;
        let moves = statement
            .query_map([], move_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(moves)
    }

    /// Records a move that starts where the account's disk is.
    pub fn begin_disk_move(&mut self, record: &DiskMoveRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let is_elsewhere = location_of(&tx, record.instance)? != record.from;
        if is_elsewhere || record.to == record.from || record.step.is_switched() {
            return Err(StoreError::DiskMoveMismatch);
        }
        let begun = tx.execute(
            &format!(
                "INSERT INTO disk_moves ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT (instance_id) DO NOTHING"
            ),
            params![
                record.instance.to_string(),
                record.move_id.to_string(),
                record.from.map(|id| id.to_string()),
                record.to.map(|id| id.to_string()),
                record.step.as_str(),
                millis(record.started_at),
                to_sql(record.total_bytes),
                record.error,
            ],
        )?;
        if begun == 0 {
            return Err(StoreError::DiskMoveInProgress);
        }
        tx.commit()?;
        Ok(())
    }

    /// Records how far the move is. It passes the switch, either way, only through
    /// [`Self::switch_disk`] and [`Self::switch_disk_back`].
    pub fn save_disk_move(
        &mut self,
        instance: InstanceId,
        move_id: Uuid,
        step: DiskMoveStep,
        total_bytes: Option<u64>,
        error: Option<&str>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let record = current(&tx, instance, move_id)?;
        if step.is_switched() != record.step.is_switched() {
            return Err(StoreError::DiskMoveMismatch);
        }
        tx.execute(
            "UPDATE disk_moves SET step = ?2, total_bytes = ?3, error = ?4 WHERE instance_id = ?1",
            params![
                instance.to_string(),
                step.as_str(),
                to_sql(total_bytes),
                error
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The copy is the account's disk from now on, and the move waits for Linux to start from it.
    pub fn switch_disk(&mut self, instance: InstanceId, move_id: Uuid) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let record = current(&tx, instance, move_id)?;
        if record.step != DiskMoveStep::Switching {
            return Err(StoreError::DiskMoveMismatch);
        }
        set_location(&tx, instance, record.to)?;
        tx.execute(
            "UPDATE disk_moves SET step = ?2, error = NULL WHERE instance_id = ?1",
            params![instance.to_string(), DiskMoveStep::Confirming.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The disk the account came with, untouched since the switch, is its disk again, and the
    /// move is over. Not once removing it has begun.
    pub fn switch_disk_back(
        &mut self,
        instance: InstanceId,
        move_id: Uuid,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let record = current(&tx, instance, move_id)?;
        if record.step != DiskMoveStep::Confirming {
            return Err(StoreError::DiskMoveMismatch);
        }
        set_location(&tx, instance, record.from)?;
        delete(&tx, instance)?;
        tx.commit()?;
        Ok(())
    }

    /// Forgets the move; the account keeps the disk it has.
    pub fn end_disk_move(&mut self, instance: InstanceId, move_id: Uuid) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        current(&tx, instance, move_id)?;
        delete(&tx, instance)?;
        tx.commit()?;
        Ok(())
    }
}

/// The account's move, as long as it is `move_id` and the account's disk is where its step says.
fn current(
    conn: &Connection,
    instance: InstanceId,
    move_id: Uuid,
) -> Result<DiskMoveRecord, StoreError> {
    let record = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM disk_moves WHERE instance_id = ?1 AND move_id = ?2"),
            [instance.to_string(), move_id.to_string()],
            move_from_row,
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound {
            what: "disk move",
            id: move_id.to_string(),
        })?;
    if location_of(conn, instance)? != record.location_at(record.step) {
        return Err(StoreError::DiskMoveMismatch);
    }
    Ok(record)
}

fn set_location(
    conn: &Connection,
    instance: InstanceId,
    location: Option<DiskLocationId>,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE instances SET disk_location_id = ?2 WHERE id = ?1",
        params![instance.to_string(), location.map(|id| id.to_string())],
    )?;
    Ok(())
}

fn delete(conn: &Connection, instance: InstanceId) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM disk_moves WHERE instance_id = ?1",
        [instance.to_string()],
    )?;
    Ok(())
}

fn to_sql(bytes: Option<u64>) -> Option<i64> {
    bytes.map(|bytes| i64::try_from(bytes).unwrap_or(i64::MAX))
}

fn move_from_row(row: &Row<'_>) -> rusqlite::Result<DiskMoveRecord> {
    Ok(DiskMoveRecord {
        instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
        move_id: parsed(row, "move_id", Uuid::try_parse)?,
        from: parsed_optional(row, "from_location_id", str::parse::<DiskLocationId>)?,
        to: parsed_optional(row, "to_location_id", str::parse::<DiskLocationId>)?,
        step: parsed(row, "step", str::parse::<DiskMoveStep>)?,
        started_at: timestamp(row, "started_at")?,
        total_bytes: converted(row, "total_bytes", |bytes: Option<i64>| {
            bytes.map(u64::try_from).transpose()
        })?,
        error: row.get("error")?,
    })
}

#[cfg(test)]
#[path = "disk_moves_tests.rs"]
mod tests;
