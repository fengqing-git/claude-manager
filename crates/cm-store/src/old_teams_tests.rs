//! What the collaboration before the crew kept stays in its tables; it goes with the accounts
//! it is about, and with a reset.

use rusqlite::params_from_iter;
use rusqlite::types::Value;

use crate::Store;
use crate::team::tests::account;

/// A row in every table of the old collaboration, about `account` wherever a row names one:
/// text is `x` and numbers are 1, so that rows name each other.
fn filled(store: &mut Store, account: &str) -> Vec<String> {
    let tables: Vec<String> = {
        let mut statement = store
            .conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'team%' \
                 AND name NOT LIKE '%\\_fts%' ESCAPE '\\' ORDER BY name",
            )
            .unwrap();
        let names = statement.query_map([], |row| row.get(0)).unwrap();
        names.collect::<Result<_, _>>().unwrap()
    };
    store
        .conn
        .execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    store
        .conn
        .execute(
            "INSERT INTO host_agents (id, name, kind, program, args, concurrency, created_at) \
             VALUES ('x', 'x', 'custom', '/x', '[]', 1, 1)",
            [],
        )
        .unwrap();
    for table in &tables {
        let of_accounts: Vec<String> = {
            let mut statement = store
                .conn
                .prepare(&format!(
                    "SELECT \"from\" FROM pragma_foreign_key_list('{table}') WHERE \"table\" = 'instances'"
                ))
                .unwrap();
            let names = statement.query_map([], |row| row.get(0)).unwrap();
            names.collect::<Result<_, _>>().unwrap()
        };
        let columns: Vec<(String, String)> = {
            let mut statement = store
                .conn
                .prepare(&format!(
                    "SELECT name, type FROM pragma_table_info('{table}')"
                ))
                .unwrap();
            let columns = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap();
            columns.collect::<Result<_, _>>().unwrap()
        };
        let values = columns.iter().map(|(name, kind)| {
            if of_accounts.contains(name) {
                Value::Text(account.to_owned())
            } else if kind.eq_ignore_ascii_case("text") {
                Value::Text("x".to_owned())
            } else {
                Value::Integer(1)
            }
        });
        let names: Vec<&str> = columns.iter().map(|(name, _)| name.as_str()).collect();
        let marks = vec!["?"; names.len()].join(", ");
        store
            .conn
            .execute(
                &format!(
                    "INSERT INTO {table} ({}) VALUES ({marks})",
                    names.join(", ")
                ),
                params_from_iter(values),
            )
            .unwrap_or_else(|error| panic!("{table}: {error}"));
    }
    store
        .conn
        .execute_batch("PRAGMA foreign_keys = ON; PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    tables
}

fn rows(store: &Store, table: &str) -> i64 {
    store
        .conn
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
}

#[test]
fn a_reset_clears_every_table() {
    let mut store = Store::open_in_memory().unwrap();
    let account = account(&mut store, "Work");
    let tables = filled(&mut store, &account.to_string());
    assert!(tables.len() > 25, "{tables:?}");
    store.erase(&[account], &[]).unwrap();
    let left: Vec<&String> = tables
        .iter()
        .filter(|table| rows(&store, table) > 0)
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// 「刪除團隊」 of before the crew: the project of the team's id takes the team with it.
#[test]
fn a_deleted_projects_old_team_goes_with_it() {
    let mut store = Store::open_in_memory().unwrap();
    let account = account(&mut store, "Work");
    let tables = filled(&mut store, &account.to_string());
    store.delete_crew_project("other1").unwrap();
    assert!(tables.iter().all(|table| rows(&store, table) == 1));
    store.delete_crew_project("x").unwrap();
    let left: Vec<&str> = tables
        .iter()
        .filter(|table| rows(&store, table) > 0)
        .map(String::as_str)
        .collect();
    // What is the accounts' and the workers' own, whatever the team.
    let others = [
        "team_account_models",
        "team_agent_limits",
        "team_agents",
        "team_helpers",
        "team_outcomes",
        "team_pause",
        "team_projects",
        "team_quota",
        "team_settings",
        "team_worker_holds",
        "team_worker_profiles",
    ];
    assert_eq!(left, others);
}

#[test]
fn a_deleted_accounts_own_rows_go_with_it() {
    let mut store = Store::open_in_memory().unwrap();
    let account = account(&mut store, "Work");
    let tables = filled(&mut store, &account.to_string());
    store.delete_instance(account, false).unwrap();
    for table in [
        "team_settings",
        "team_helpers",
        "team_members",
        "team_quota",
    ] {
        assert!(tables.iter().any(|known| known == table), "{table}");
        assert_eq!(rows(&store, table), 0, "{table}");
    }
    assert_eq!(rows(&store, "teams"), 1, "a team outlives its account");
}
