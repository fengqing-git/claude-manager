//! The usage limits the paired phones were told an account reached, and whether they were told
//! it is back (docs/daemon-chat/remote.md, 額度通知): one row per account and window kind, so
//! that a reached limit is announced once, its end once, and a restart repeats neither.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::params;

use crate::Store;
use crate::convert::{millis, optional_timestamp, parsed, timestamp};
use crate::error::StoreError;
use crate::team_quota::MAX_QUOTA_KIND_BYTES;

/// One limit an account reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaAlertRecord {
    pub instance: InstanceId,
    /// Claude Code's name for the window, such as `five_hour`.
    pub kind: String,
    /// When the phones were told it was reached.
    pub reached_at: Timestamp,
    /// When the account may work again, as last known.
    pub until: Option<Timestamp>,
    /// When the phones were told it is back; `None` while it is not.
    pub restored_at: Option<Timestamp>,
}

impl Store {
    /// Every limit kept, by account and then kind.
    pub fn quota_alerts(&self) -> Result<Vec<QuotaAlertRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT instance_id, kind, reached_at, until, restored_at FROM remote_quota_alerts \
             ORDER BY instance_id, kind",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(QuotaAlertRecord {
                instance: parsed(row, "instance_id", str::parse)?,
                kind: row.get("kind")?,
                reached_at: timestamp(row, "reached_at")?,
                until: optional_timestamp(row, "until")?,
                restored_at: optional_timestamp(row, "restored_at")?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps `record` in place of the one of the same account and kind. A kind that is not 1–64
    /// bytes is refused.
    pub fn save_quota_alert(&mut self, record: &QuotaAlertRecord) -> Result<(), StoreError> {
        if record.kind.is_empty() || record.kind.len() > MAX_QUOTA_KIND_BYTES {
            return Err(StoreError::Corrupt("quota alert"));
        }
        self.conn.execute(
            "INSERT INTO remote_quota_alerts (instance_id, kind, reached_at, until, restored_at) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (instance_id, kind) DO UPDATE SET reached_at = excluded.reached_at, \
             until = excluded.until, restored_at = excluded.restored_at",
            params![
                record.instance.to_string(),
                record.kind,
                millis(record.reached_at),
                record.until.map(millis),
                record.restored_at.map(millis),
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "remote_quota_alerts_tests.rs"]
mod tests;
