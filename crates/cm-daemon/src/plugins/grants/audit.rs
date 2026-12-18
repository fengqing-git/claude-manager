//! A granted session's record, between how `cm-store` keeps it and how the app reads it: who,
//! when, and the names of the methods they were refused; never what they did.

use cm_proto::{PluginGrantEnd, PluginGrantRecord, PluginGrantRefusal};
use cm_store::{PluginGrantRow, Store, StoreError};
use jiff::Timestamp;
use serde_json::Value;

/// The reason's name, the same for plugins, the app and the records.
pub(super) fn word(why: PluginGrantEnd) -> String {
    match serde_json::to_value(why) {
        Ok(Value::String(word)) => word,
        _ => "other".to_owned(),
    }
}

fn reason(word: String) -> PluginGrantEnd {
    serde_json::from_value(Value::String(word)).unwrap_or(PluginGrantEnd::Other)
}

/// A daemon that never got to stop took its session with it: the record says so, before this
/// one starts another.
pub(crate) fn close_records(store: &mut Store) -> Result<(), StoreError> {
    let reason = word(PluginGrantEnd::DaemonStopped);
    let left = store.finish_plugin_grants(&reason, Timestamp::now())?;
    if left > 0 {
        tracing::info!(left, "the last run's granted session ended with it");
    }
    Ok(())
}

pub(super) fn record(row: PluginGrantRow) -> PluginGrantRecord {
    let (ended_at, reason) = row.ended.map(|(at, word)| (at, reason(word))).unzip();
    PluginGrantRecord {
        id: row.id,
        plugin: row.plugin_id,
        slug: row.slug,
        name: row.name,
        peer_label: row.peer_label,
        requested_at: row.requested_at,
        allowed_at: row.allowed_at,
        started_at: row.started_at,
        ended_at,
        reason,
        connections: row.connections,
        refused: row
            .refused
            .into_iter()
            .map(|(method, count)| PluginGrantRefusal { method, count })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_reason_reads_as_it_was_written() {
        for why in [
            PluginGrantEnd::Refused,
            PluginGrantEnd::ByPerson,
            PluginGrantEnd::TimeLimit,
            PluginGrantEnd::DaemonStopped,
        ] {
            assert_eq!(reason(word(why)), why);
        }
        assert_eq!(word(PluginGrantEnd::ByPerson), "byPerson");
        assert_eq!(reason("somethingNewer".to_owned()), PluginGrantEnd::Other);
    }

    #[test]
    fn a_session_the_last_run_left_open_ended_with_it() {
        let now = Timestamp::now();
        let mut store = Store::open_in_memory().unwrap();
        let left = PluginGrantRow {
            id: "00000000-0000-4000-8000-000000000001".to_owned(),
            plugin_id: "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10".to_owned(),
            slug: "sample-plugin".to_owned(),
            name: "Sample".to_owned(),
            peer_label: "Peer".to_owned(),
            requested_at: now,
            allowed_at: Some(now),
            started_at: Some(now),
            ended: None,
            connections: 2,
            refused: Vec::new(),
        };
        store.save_plugin_grant(&left, now).unwrap();
        close_records(&mut store).unwrap();
        let records = store.plugin_grants(10).unwrap();
        let ended: Vec<_> = records.into_iter().map(|row| record(row).reason).collect();
        assert_eq!(ended, [Some(PluginGrantEnd::DaemonStopped)]);
    }
}
