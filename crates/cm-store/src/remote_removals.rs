//! Phones to remove from the member at the account server: ones that signed in with this
//! computer's QR code and never paired (docs/daemon-chat/remote.md). The daemon tries until the
//! server has removed each one.

use jiff::Timestamp;
use rusqlite::{Row, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;

/// Most removals kept waiting; more are not taken.
pub const MAX_REMOTE_REMOVALS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRemovalRecord {
    /// The phone's device id at the account server.
    pub device_id: String,
    /// The member it signed in to.
    pub user_id: String,
    pub added_at: Timestamp,
    /// Tries so far that the server did not take.
    pub attempts: u32,
}

impl Store {
    /// Oldest first.
    pub fn remote_removals(&self) -> Result<Vec<RemoteRemovalRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT device_id, user_id, added_at, attempts FROM remote_removals \
             ORDER BY added_at, device_id",
        )?;
        let records = statement
            .query_map([], removal_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }

    /// Whether it was added: not when the device waits already or [`MAX_REMOTE_REMOVALS`] do.
    pub fn add_remote_removal(&mut self, record: &RemoteRemovalRecord) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let waiting: i64 =
            tx.query_row("SELECT count(*) FROM remote_removals", [], |row| row.get(0))?;
        if usize::try_from(waiting).unwrap_or(usize::MAX) >= MAX_REMOTE_REMOVALS {
            return Ok(false);
        }
        let added = tx.execute(
            "INSERT OR IGNORE INTO remote_removals (device_id, user_id, added_at, attempts) \
             VALUES (?1, ?2, ?3, ?4)",
            params![
                record.device_id,
                record.user_id,
                millis(record.added_at),
                record.attempts
            ],
        )? > 0;
        tx.commit()?;
        Ok(added)
    }

    pub fn set_remote_removal_attempts(
        &mut self,
        device_id: &str,
        attempts: u32,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE remote_removals SET attempts = ?2 WHERE device_id = ?1",
            params![device_id, attempts],
        )?;
        Ok(())
    }

    /// Whether the device was waiting.
    pub fn delete_remote_removal(&mut self, device_id: &str) -> Result<bool, StoreError> {
        Ok(self.conn.execute(
            "DELETE FROM remote_removals WHERE device_id = ?1",
            [device_id],
        )? > 0)
    }

    /// Drops every removal not for `user_id`, or all of them without one; returns how many
    /// went.
    pub fn retain_remote_removals(&mut self, user_id: Option<&str>) -> Result<usize, StoreError> {
        let deleted = match user_id {
            Some(user) => self
                .conn
                .execute("DELETE FROM remote_removals WHERE user_id != ?1", [user])?,
            None => self.conn.execute("DELETE FROM remote_removals", [])?,
        };
        Ok(deleted)
    }
}

fn removal_from_row(row: &Row<'_>) -> rusqlite::Result<RemoteRemovalRecord> {
    Ok(RemoteRemovalRecord {
        device_id: row.get("device_id")?,
        user_id: row.get("user_id")?,
        added_at: timestamp(row, "added_at")?,
        attempts: row.get("attempts")?,
    })
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;
    use pretty_assertions::assert_eq;

    use super::*;

    fn removal(device: u32, user: &str, at: Timestamp) -> RemoteRemovalRecord {
        RemoteRemovalRecord {
            device_id: format!("{device:08x}-0000-4000-8000-000000000001"),
            user_id: user.to_owned(),
            added_at: at,
            attempts: 0,
        }
    }

    #[test]
    fn removals_wait_until_deleted_oldest_first() {
        let mut store = Store::open_in_memory().unwrap();
        let now = Timestamp::from_second(1_800_000_000).unwrap();
        let later = removal(2, "user-1", now + SignedDuration::from_secs(5));
        let first = removal(1, "user-1", now);
        assert!(store.add_remote_removal(&later).unwrap());
        assert!(store.add_remote_removal(&first).unwrap());
        // The same device waits once.
        assert!(!store.add_remote_removal(&first).unwrap());
        store
            .set_remote_removal_attempts(&first.device_id, 3)
            .unwrap();
        let waiting = store.remote_removals().unwrap();
        assert_eq!(
            waiting,
            vec![
                RemoteRemovalRecord {
                    attempts: 3,
                    ..first.clone()
                },
                later.clone()
            ]
        );
        assert!(store.delete_remote_removal(&first.device_id).unwrap());
        assert!(!store.delete_remote_removal(&first.device_id).unwrap());
        assert_eq!(store.remote_removals().unwrap(), vec![later]);
    }

    #[test]
    fn at_most_so_many_wait() {
        let mut store = Store::open_in_memory().unwrap();
        let now = Timestamp::from_second(1_800_000_000).unwrap();
        for device in 0..MAX_REMOTE_REMOVALS {
            let device = u32::try_from(device).unwrap();
            assert!(
                store
                    .add_remote_removal(&removal(device, "u", now))
                    .unwrap()
            );
        }
        assert!(!store.add_remote_removal(&removal(999, "u", now)).unwrap());
        assert_eq!(store.remote_removals().unwrap().len(), MAX_REMOTE_REMOVALS);
    }

    #[test]
    fn another_member_s_removals_go() {
        let mut store = Store::open_in_memory().unwrap();
        let now = Timestamp::from_second(1_800_000_000).unwrap();
        store.add_remote_removal(&removal(1, "zoe", now)).unwrap();
        store.add_remote_removal(&removal(2, "mika", now)).unwrap();
        assert_eq!(store.retain_remote_removals(Some("zoe")).unwrap(), 1);
        assert_eq!(store.remote_removals().unwrap()[0].user_id, "zoe");
        assert_eq!(store.retain_remote_removals(None).unwrap(), 1);
        assert!(store.remote_removals().unwrap().is_empty());
    }

    #[test]
    fn rows_that_are_not_removals_are_refused() {
        let store = Store::open_in_memory().unwrap();
        for (device, user) in [
            ("short", "zoe"),
            ("10000000-0000-4000-8000-000000000001", ""),
        ] {
            let refused = store.conn.execute(
                "INSERT INTO remote_removals (device_id, user_id, added_at) VALUES (?1, ?2, 0)",
                params![device, user],
            );
            assert!(refused.is_err(), "{device} {user}");
        }
    }
}
