use cm_model::InstanceId;
use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, user_version, version_after};
use super::pilot_names_migration_tests::insert_account;
use super::*;
use crate::TeamWorkerRecord;

const CODEX: &str = include_str!("../migrations/0081_codex.sql");
const ANTIGRAVITY: &str = include_str!("../migrations/0082_antigravity.sql");

type Has = (bool, bool);

const CLAUDE_ALONE: Has = (true, false);
const CODEX_ALONE: Has = (false, true);
const BOTH: Has = (true, true);

#[test]
fn antigravity_follows_codex() {
    assert_eq!([CODEX, ANTIGRAVITY].map(version_after), [81, 82]);
}

/// A database from before Antigravity with one account for each of `kinds`, each with a card and a
/// goal of the first provider it has, and with Codex's records where it has Codex.
fn earlier(path: &Path, kinds: &[Has]) -> Vec<InstanceId> {
    let mut conn = Connection::open(path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(path), &MIGRATIONS[..version_after(CODEX)]).unwrap();
    assert_eq!(user_version(&conn), 81);
    let accounts = kinds.iter().zip(1..).map(|((claude, codex), slot)| {
        let id = insert_account(&conn, slot, &format!("Account {slot}"));
        conn.execute(
            "UPDATE instances SET has_claude = ?2, has_codex = ?3 WHERE id = ?1",
            rusqlite::params![id.to_string(), claude, codex],
        )
        .unwrap();
        let provider = if *claude { "claude" } else { "codex" };
        let is_lead = slot == 1;
        conn.execute_batch(&format!(
            "INSERT OR IGNORE INTO crew_projects (id, folders, created_at, updated_at) \
             VALUES ('g00001', '[]', 1, 1); \
             INSERT INTO crew_goals (id, project_id, title, folder, state, lead_instance, \
             lead_provider, created_at, updated_at) \
             VALUES ('o0000{slot}', 'g00001', 'Ship', '/repo', 'idle', '{id}', '{provider}', 1, 1); \
             INSERT INTO crew_members (id, project_id, name, avatar, instance_id, provider, \
             is_lead, position) VALUES ('m0000{slot}', 'g00001', 'Member {slot}', \
             '{{\"kind\":\"icon\",\"icon\":\"lead\",\"color\":\"amber\"}}', '{id}', '{provider}', \
             {is_lead}, {slot});"
        ))
        .unwrap();
        if *codex {
            conn.execute_batch(&format!(
                "INSERT INTO codex_accounts (instance_id, version, models) \
                 VALUES ('{id}', '0.189.0', '[]'); \
                 INSERT INTO codex_threads (instance_id, thread_id, cwd, created_at, updated_at) \
                 VALUES ('{id}', '0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b', '/repo', 1, 2);"
            ))
            .unwrap();
        }
        id
    });
    accounts.collect()
}

fn goes_up_unchanged(kinds: &[Has]) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let accounts = earlier(&path, kinds);
    let before = contents(&Connection::open(&path).unwrap());
    assert_eq!(before["instances"].1.len(), kinds.len());

    let store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    for (table, (columns, rows)) in &before {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    let now = store.list_instances().unwrap();
    let now = now
        .iter()
        .map(|one| (one.id, (one.has_claude, one.has_codex), one.has_antigravity));
    let expected = accounts.iter().zip(kinds);
    assert!(now.eq(expected.map(|(id, has)| (*id, *has, false))));
    let project = store.crew_project("g00001").unwrap().unwrap();
    for (id, (claude, _)) in accounts.iter().zip(kinds) {
        let worker = if *claude {
            TeamWorkerRecord::Account(*id)
        } else {
            TeamWorkerRecord::Codex(*id)
        };
        assert!(project.members.iter().any(|member| member.worker == worker));
    }

    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(schema(&store.conn), schema(&fresh.conn));
    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(user_version(&backup), 81);
    assert_eq!(contents(&backup), before);
}

#[test]
fn a_database_with_claude_alone_goes_up_unchanged() {
    goes_up_unchanged(&[CLAUDE_ALONE, CLAUDE_ALONE]);
}

/// The one the order of the migration's steps is for.
#[test]
fn a_database_with_codex_alone_goes_up_unchanged() {
    goes_up_unchanged(&[CODEX_ALONE]);
}

#[test]
fn a_database_with_every_kind_of_account_goes_up_unchanged() {
    goes_up_unchanged(&[BOTH, CODEX_ALONE, CLAUDE_ALONE]);
}

#[test]
fn an_account_has_at_least_one_of_the_three() {
    let store = Store::open_in_memory().unwrap();
    let id = insert_account(&store.conn, 1, "Work").to_string();
    let set = |has: [i64; 3]| {
        store.conn.execute(
            "UPDATE instances SET has_claude = ?2, has_codex = ?3, has_antigravity = ?4 \
             WHERE id = ?1",
            rusqlite::params![id, has[0], has[1], has[2]],
        )
    };
    for has in [[0, 0, 1], [0, 1, 0], [0, 1, 1], [1, 0, 1], [1, 1, 1]] {
        assert_eq!(set(has).unwrap(), 1, "{has:?}");
    }
    for has in [[0, 0, 0], [0, 0, 2], [2, 0, 1], [0, 2, 1], [1, 0, -1]] {
        assert!(set(has).is_err(), "{has:?}");
    }
}

#[test]
fn a_card_and_a_goal_are_of_one_of_the_three() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    earlier(&path, &[CLAUDE_ALONE]);
    let store = Store::open(&path).unwrap();
    for (word, is_taken) in [("antigravity", true), ("agy", false), ("codex", true)] {
        for sql in [
            "UPDATE crew_members SET provider = ?1",
            "UPDATE crew_goals SET lead_provider = ?1",
        ] {
            assert_eq!(store.conn.execute(sql, [word]).is_ok(), is_taken, "{sql}");
        }
    }
}
