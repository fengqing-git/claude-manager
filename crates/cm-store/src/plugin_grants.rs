//! The records of granted sessions (docs/plugins.md〈授權會話〉): who used Claude Manager on this
//! computer through an official plugin, and when. Never what they did.

use jiff::{SignedDuration, Timestamp};
use rusqlite::{Connection, Row, params};

use crate::Store;
use crate::convert::{converted, millis, optional_timestamp, timestamp};
use crate::error::StoreError;

/// Records of sessions asked for longer ago than this are dropped.
pub const PLUGIN_GRANT_DAYS: i64 = 90;
/// The most records kept.
pub const MAX_PLUGIN_GRANTS: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginGrantRow {
    /// A UUID of the daemon's.
    pub id: String,
    pub plugin_id: String,
    pub slug: String,
    /// The plugin's name when it asked.
    pub name: String,
    pub peer_label: String,
    pub requested_at: Timestamp,
    pub allowed_at: Option<Timestamp>,
    pub started_at: Option<Timestamp>,
    /// When and why it ended, as `PluginGrantEnd` words it.
    pub ended: Option<(Timestamp, String)>,
    pub connections: u32,
    /// The methods it was refused and how often, the most often first.
    pub refused: Vec<(String, u32)>,
}

impl Store {
    /// Writes a session as it stands at `now`, in place of what was written of it before, and
    /// drops the records that are too old or too many.
    pub fn save_plugin_grant(
        &mut self,
        row: &PluginGrantRow,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let (ended_at, reason) = match &row.ended {
            Some((at, reason)) => (Some(millis(*at)), Some(reason)),
            None => (None, None),
        };
        let seq: i64 = tx.query_row(
            "INSERT INTO plugin_grants (id, plugin_id, slug, name, peer_label, requested_at, \
             allowed_at, started_at, ended_at, reason, connections) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT (id) DO UPDATE SET allowed_at = excluded.allowed_at, \
             started_at = excluded.started_at, ended_at = excluded.ended_at, \
             reason = excluded.reason, connections = excluded.connections RETURNING seq",
            params![
                row.id,
                row.plugin_id,
                row.slug,
                row.name,
                row.peer_label,
                millis(row.requested_at),
                row.allowed_at.map(millis),
                row.started_at.map(millis),
                ended_at,
                reason,
                row.connections,
            ],
            |saved| saved.get(0),
        )?;
        for (method, count) in &row.refused {
            tx.execute(
                "INSERT INTO plugin_grant_refusals (grant_seq, method, count) \
                 VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET count = excluded.count",
                params![seq, method, count],
            )?;
        }
        prune(&tx, now)?;
        tx.commit()?;
        Ok(())
    }

    /// The newest records first, at most `limit`.
    pub fn plugin_grants(&self, limit: usize) -> Result<Vec<PluginGrantRow>, StoreError> {
        let mut grants = self.conn.prepare(
            "SELECT seq, id, plugin_id, slug, name, peer_label, requested_at, allowed_at, \
             started_at, ended_at, reason, connections \
             FROM plugin_grants ORDER BY seq DESC LIMIT ?1",
        )?;
        let mut refusals = self.conn.prepare(
            "SELECT method, count FROM plugin_grant_refusals WHERE grant_seq = ?1 \
             ORDER BY count DESC, method",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut rows = grants
            .query_map([limit], |row| {
                Ok((row.get::<_, i64>("seq")?, from_row(row)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (seq, row) in &mut rows {
            row.refused = refusals
                .query_map([*seq], |refusal| {
                    Ok((refusal.get("method")?, count(refusal, "count")?))
                })?
                .collect::<Result<_, _>>()?;
        }
        Ok(rows.into_iter().map(|(_, row)| row).collect())
    }

    /// Ends every record the last run left open: none of those sessions outlived it. Answers
    /// how many there were.
    pub fn finish_plugin_grants(
        &mut self,
        reason: &str,
        at: Timestamp,
    ) -> Result<usize, StoreError> {
        Ok(self.conn.execute(
            "UPDATE plugin_grants SET ended_at = ?1, reason = ?2 WHERE ended_at IS NULL",
            params![millis(at), reason],
        )?)
    }
}

/// Numbers grow by one per session and only the oldest are ever deleted, so the newest records
/// have the highest.
fn prune(conn: &Connection, now: Timestamp) -> Result<(), StoreError> {
    let cutoff = now
        .checked_sub(SignedDuration::from_hours(24 * PLUGIN_GRANT_DAYS))
        .unwrap_or(Timestamp::MIN);
    conn.execute(
        "DELETE FROM plugin_grants WHERE requested_at < ?1",
        [millis(cutoff)],
    )?;
    let keep = i64::try_from(MAX_PLUGIN_GRANTS).unwrap_or(i64::MAX);
    conn.execute(
        "DELETE FROM plugin_grants WHERE seq <= (SELECT max(seq) FROM plugin_grants) - ?1",
        [keep],
    )?;
    Ok(())
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<PluginGrantRow> {
    let reason: Option<String> = row.get("reason")?;
    Ok(PluginGrantRow {
        id: row.get("id")?,
        plugin_id: row.get("plugin_id")?,
        slug: row.get("slug")?,
        name: row.get("name")?,
        peer_label: row.get("peer_label")?,
        requested_at: timestamp(row, "requested_at")?,
        allowed_at: optional_timestamp(row, "allowed_at")?,
        started_at: optional_timestamp(row, "started_at")?,
        ended: optional_timestamp(row, "ended_at")?.zip(reason),
        connections: count(row, "connections")?,
        refused: Vec::new(),
    })
}

fn count(row: &Row<'_>, column: &str) -> rusqlite::Result<u32> {
    converted(row, column, |count: i64| u32::try_from(count))
}

#[cfg(test)]
#[path = "plugin_grants_tests.rs"]
mod tests;
