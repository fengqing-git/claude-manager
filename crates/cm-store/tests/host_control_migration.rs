#![allow(clippy::unwrap_used)]

use std::path::Path;

use cm_model::InstanceId;
use cm_store::{McpEnabled, Store};
use rusqlite::Connection;

/// The schema the last release before `0047_host_control_for_everyone.sql` left behind.
fn database_before_host_control_for_everyone(path: &Path) -> Connection {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| file.file_name().unwrap().to_str().unwrap() < "0047")
        .collect();
    files.sort();
    let connection = Connection::open(path).unwrap();
    for file in &files {
        connection
            .execute_batch(&std::fs::read_to_string(file).unwrap())
            .unwrap();
    }
    let version = u32::try_from(files.len()).unwrap();
    connection
        .pragma_update(None, "user_version", version)
        .unwrap();
    connection
}

#[test]
fn accounts_chosen_for_host_control_lose_the_choice_and_keep_chrome_devtools() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let connection = database_before_host_control_for_everyone(&path);
    let id = InstanceId::generate();
    connection
        .execute(
            "INSERT INTO instances (id, slot, name, color, timezone, locale, cpus, memory_mib, \
             disk_gib, sort_order, created_at, updated_at) \
             VALUES (?1, 1, 'Work', 'blue', 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0)",
            [id.to_string()],
        )
        .unwrap();
    for server in ["builtin:hostctl", "builtin:chrome-devtools"] {
        connection
            .execute(
                "INSERT INTO mcp_enabled (server_id, instance_id) VALUES (?1, ?2)",
                [server, &id.to_string()],
            )
            .unwrap();
    }
    drop(connection);

    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.mcp_enabled().unwrap(),
        [McpEnabled {
            server: "builtin:chrome-devtools".into(),
            instance: id,
        }]
    );
}
