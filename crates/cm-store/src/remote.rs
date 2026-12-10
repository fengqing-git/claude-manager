//! Phone remote control: what the settings show about each paired phone, and the audit log of
//! what phones did here (docs/daemon-chat/remote.md). The keys live in the keychain; a row here
//! means nothing without them.

use jiff::{SignedDuration, Timestamp};
use rusqlite::{Connection, Row, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, timestamp};
use crate::error::StoreError;

/// Audit entries older than this are dropped.
pub const REMOTE_AUDIT_DAYS: i64 = 90;
/// The audit log keeps at most this many entries.
pub const MAX_REMOTE_AUDIT: usize = 10_000;

const PHONE_COLUMNS: &str = "phone, device_id, name, platform, app_version, paired_at, \
     confirmed_at, last_seen_at, can_answer, can_full_access, notify_needs_you, \
     notify_finished, language, push_state, is_signed_out, notify_failed, notify_detailed, \
     can_start_stop, notify_quota_reached, notify_quota_restored, can_terminal, features";
/// The most bytes the features a phone asked for take, joined with spaces.
const MAX_FEATURES_BYTES: usize = 256;

/// One paired phone as this computer describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePhoneRecord {
    /// The UUID the daemon made when the phone paired.
    pub phone: String,
    /// The phone's device id at the relay server.
    pub device_id: String,
    pub name: String,
    /// `ios`, `android` or `other`.
    pub platform: String,
    pub app_version: String,
    pub paired_at: Timestamp,
    /// When the phone first opened a session after pairing.
    pub confirmed_at: Option<Timestamp>,
    pub last_seen_at: Timestamp,
    pub can_answer: bool,
    pub can_full_access: bool,
    /// The copy of the switch to start and stop accounts.
    pub can_start_stop: bool,
    /// The copy of the switch to use a conversation's terminal.
    pub can_terminal: bool,
    /// What the phone asked for beyond the first version in its last `computer.get`, as the
    /// contract words them (`chatTerminal`); only plain words are kept.
    pub features: Vec<String>,
    pub notify_needs_you: bool,
    pub notify_finished: bool,
    pub notify_failed: bool,
    /// Whether a notification says what is asked, such as the command to approve.
    pub notify_detailed: bool,
    /// An account's usage limit was reached; it is back.
    pub notify_quota_reached: bool,
    pub notify_quota_restored: bool,
    pub language: Option<String>,
    /// `unknown`, `registered` or `unregistered`.
    pub push_state: String,
    pub is_signed_out: bool,
}

/// One audit entry. `action` is a short code such as `paired` or `sessionStarted`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAuditRecord {
    pub at: Timestamp,
    pub phone: Option<String>,
    pub action: String,
    pub instance: Option<String>,
    pub conversation: Option<String>,
    /// `succeeded`, `refused` or `failed`.
    pub outcome: String,
    /// How many of what it records, where it counts something: keys pressed, a size class.
    pub amount: Option<u64>,
}

impl Store {
    /// In the order they were paired.
    pub fn remote_phones(&self) -> Result<Vec<RemotePhoneRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {PHONE_COLUMNS} FROM remote_phones ORDER BY paired_at, phone"
        ))?;
        let records = statement
            .query_map([], phone_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }

    /// Adds the phone, or replaces the row with the same id.
    pub fn save_remote_phone(&mut self, record: &RemotePhoneRecord) -> Result<(), StoreError> {
        save_phone(&self.conn, record)
    }

    /// Records when each phone was last seen; phones without a row are skipped.
    pub fn set_remote_last_seen(&mut self, seen: &[(String, Timestamp)]) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        for (phone, at) in seen {
            tx.execute(
                "UPDATE remote_phones SET last_seen_at = ?2 WHERE phone = ?1",
                params![phone, millis(*at)],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether there was such a phone.
    pub fn delete_remote_phone(&mut self, phone: &str) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .execute("DELETE FROM remote_phones WHERE phone = ?1", [phone])?
            > 0)
    }

    /// Deletes every phone not in `keep`; returns the ids deleted.
    pub fn retain_remote_phones(&mut self, keep: &[String]) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.transaction()?;
        let existing: Vec<String> = {
            let mut statement = tx.prepare("SELECT phone FROM remote_phones ORDER BY phone")?;
            statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        let deleted: Vec<String> = existing
            .into_iter()
            .filter(|phone| !keep.contains(phone))
            .collect();
        for phone in &deleted {
            tx.execute("DELETE FROM remote_phones WHERE phone = ?1", [phone])?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Appends an entry and drops what is past the retention.
    pub fn add_remote_audit(&mut self, record: &RemoteAuditRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO remote_audit \
             (at, phone, action, instance_id, conversation, outcome, amount) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                millis(record.at),
                record.phone,
                record.action,
                record.instance,
                record.conversation,
                record.outcome,
                record
                    .amount
                    .map(|amount| i64::try_from(amount).unwrap_or(i64::MAX)),
            ],
        )?;
        let id = tx.last_insert_rowid();
        prune_audit(&tx, id, record.at)?;
        tx.commit()?;
        Ok(())
    }

    /// Every entry whose action is one of `actions`, for any phone or none, newest first, at
    /// most `limit`.
    pub fn remote_audit(
        &self,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<RemoteAuditRecord>, StoreError> {
        if actions.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let placeholders = (0..actions.len())
            .map(|index| format!("?{}", index + 2))
            .collect::<Vec<_>>()
            .join(", ");
        let mut statement = self.conn.prepare(&format!(
            "SELECT at, phone, action, instance_id, conversation, outcome, amount \
             FROM remote_audit WHERE action IN ({placeholders}) ORDER BY at DESC, id DESC LIMIT ?1"
        ))?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&limit];
        values.extend(actions.iter().map(|action| action as &dyn rusqlite::ToSql));
        let records = statement
            .query_map(values.as_slice(), audit_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }

    /// `phone`'s entries whose action is one of `actions`, newest first, at most `limit`.
    pub fn remote_activity(
        &self,
        phone: &str,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<RemoteAuditRecord>, StoreError> {
        if actions.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let placeholders = (0..actions.len())
            .map(|index| format!("?{}", index + 3))
            .collect::<Vec<_>>()
            .join(", ");
        let mut statement = self.conn.prepare(&format!(
            "SELECT at, phone, action, instance_id, conversation, outcome, amount \
             FROM remote_audit WHERE phone = ?1 AND action IN ({placeholders}) ORDER BY at DESC, id DESC LIMIT ?2"
        ))?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&phone, &limit];
        values.extend(actions.iter().map(|action| action as &dyn rusqlite::ToSql));
        let records = statement
            .query_map(values.as_slice(), audit_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }
}

fn save_phone(conn: &Connection, record: &RemotePhoneRecord) -> Result<(), StoreError> {
    conn.execute(
        &format!(
            "INSERT OR REPLACE INTO remote_phones ({PHONE_COLUMNS}) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
             ?18, ?19, ?20, ?21, ?22)"
        ),
        params![
            record.phone,
            record.device_id,
            record.name,
            record.platform,
            record.app_version,
            millis(record.paired_at),
            record.confirmed_at.map(millis),
            millis(record.last_seen_at),
            record.can_answer,
            record.can_full_access,
            record.notify_needs_you,
            record.notify_finished,
            record.language,
            record.push_state,
            record.is_signed_out,
            record.notify_failed,
            record.notify_detailed,
            record.can_start_stop,
            record.notify_quota_reached,
            record.notify_quota_restored,
            record.can_terminal,
            joined_features(&record.features),
        ],
    )?;
    Ok(())
}

/// Ids grow by one per entry and only the oldest are ever deleted, so the newest entries are
/// the highest ids.
fn prune_audit(conn: &Connection, newest: i64, now: Timestamp) -> Result<(), StoreError> {
    let cutoff = now
        .checked_sub(SignedDuration::from_hours(24 * REMOTE_AUDIT_DAYS))
        .unwrap_or(Timestamp::MIN);
    conn.execute("DELETE FROM remote_audit WHERE at < ?1", [millis(cutoff)])?;
    let keep = i64::try_from(MAX_REMOTE_AUDIT).unwrap_or(i64::MAX);
    conn.execute(
        "DELETE FROM remote_audit WHERE id <= ?1",
        [newest.saturating_sub(keep)],
    )?;
    Ok(())
}

/// The plain words of `features`, joined with spaces, as many as fit.
fn joined_features(features: &[String]) -> String {
    let mut joined = String::new();
    for feature in features.iter().filter(|feature| is_plain_word(feature)) {
        if joined.len() + 1 + feature.len() > MAX_FEATURES_BYTES {
            break;
        }
        if !joined.is_empty() {
            joined.push(' ');
        }
        joined.push_str(feature);
    }
    joined
}

fn is_plain_word(word: &str) -> bool {
    (1..=32).contains(&word.len()) && word.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn phone_from_row(row: &Row<'_>) -> rusqlite::Result<RemotePhoneRecord> {
    Ok(RemotePhoneRecord {
        phone: row.get("phone")?,
        device_id: row.get("device_id")?,
        name: row.get("name")?,
        platform: row.get("platform")?,
        app_version: row.get("app_version")?,
        paired_at: timestamp(row, "paired_at")?,
        confirmed_at: optional_timestamp(row, "confirmed_at")?,
        last_seen_at: timestamp(row, "last_seen_at")?,
        can_answer: row.get("can_answer")?,
        can_full_access: row.get("can_full_access")?,
        can_start_stop: row.get("can_start_stop")?,
        can_terminal: row.get("can_terminal")?,
        features: row
            .get::<_, String>("features")?
            .split(' ')
            .filter(|feature| is_plain_word(feature))
            .map(str::to_owned)
            .collect(),
        notify_needs_you: row.get("notify_needs_you")?,
        notify_finished: row.get("notify_finished")?,
        notify_failed: row.get("notify_failed")?,
        notify_detailed: row.get("notify_detailed")?,
        notify_quota_reached: row.get("notify_quota_reached")?,
        notify_quota_restored: row.get("notify_quota_restored")?,
        language: row.get("language")?,
        push_state: row.get("push_state")?,
        is_signed_out: row.get("is_signed_out")?,
    })
}

fn audit_from_row(row: &Row<'_>) -> rusqlite::Result<RemoteAuditRecord> {
    Ok(RemoteAuditRecord {
        at: timestamp(row, "at")?,
        phone: row.get("phone")?,
        action: row.get("action")?,
        instance: row.get("instance_id")?,
        conversation: row.get("conversation")?,
        outcome: row.get("outcome")?,
        amount: row
            .get::<_, Option<i64>>("amount")?
            .and_then(|amount| u64::try_from(amount).ok()),
    })
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
