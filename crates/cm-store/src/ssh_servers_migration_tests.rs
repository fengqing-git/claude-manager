use cm_model::{InstanceId, ProxyId, SshServerId};

use super::*;
use crate::{SshAuthRecord, SshRouteRecord, SshServerRecord};

fn has_table(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |row| row.get(0),
    )
    .unwrap()
}

/// Inserts a raw row, so the table's own constraints decide.
fn insert(
    conn: &Connection,
    id: &str,
    name: &str,
    auth: &str,
    route: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO ssh_servers (id, name, host, port, user, auth_kind, key_algorithm, \
             key_fingerprint, public_key, key_origin, key_has_passphrase, route_kind, \
             jump_server_id, proxy_id, host_key, note, created_at, updated_at) \
             VALUES (?1, ?2, 'h', 22, 'u', {auth}, {route}, NULL, '', 0, 0)"
        ),
        [id, name],
    )
    .map(drop)
}

const PASSWORD: &str = "'password', NULL, NULL, NULL, NULL, 0";
const DIRECT: &str = "'direct', NULL, NULL";

#[test]
fn databases_from_before_ssh_servers_start_without_any() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..26]).unwrap();
    assert!(!has_table(&conn, "ssh_servers"));
    // Version 26 as the released app left it, with an account it created.
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 0, ?2, 0)",
        rusqlite::params![
            id.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    crate::browser::insert(&conn, id).unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    assert!(has_table(&store.conn, "ssh_servers"));
    assert!(has_table(&store.conn, "ssh_server_access"));
    assert!(store.list_ssh_servers().unwrap().is_empty());
    assert_eq!(store.list_instances().unwrap().len(), 1);

    let server = SshServerRecord {
        id: SshServerId::generate(),
        name: "web".into(),
        host: "web.example.com".into(),
        port: 22,
        user: "deploy".into(),
        auth: SshAuthRecord::Password,
        route: SshRouteRecord::Direct,
        host_key: None,
        note: String::new(),
        created_at: jiff::Timestamp::UNIX_EPOCH,
        updated_at: jiff::Timestamp::UNIX_EPOCH,
    };
    store.create_ssh_server(&server, &[id]).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.list_ssh_servers().unwrap(),
        std::slice::from_ref(&server)
    );
    assert_eq!(store.ssh_server_access().unwrap(), [(server.id, id)]);
}

#[test]
fn the_table_only_takes_known_kinds_with_their_columns() {
    let store = Store::open_in_memory().unwrap();
    let conn = &store.conn;
    let id = |n: u32| format!("01920000-0000-7000-8000-00000000000{n}");
    insert(conn, &id(1), "ok", PASSWORD, DIRECT).unwrap();

    let refused = [
        ("'token', NULL, NULL, NULL, NULL, 0", DIRECT),
        ("'key', NULL, NULL, NULL, NULL, 0", DIRECT),
        ("'key', 'a', 'f', 'p', 'stolen', 0", DIRECT),
        ("'key', 'a', 'f', 'p', 'imported', 2", DIRECT),
        ("'password', 'a', NULL, NULL, NULL, 0", DIRECT),
        ("'password', NULL, NULL, NULL, NULL, 1", DIRECT),
        (PASSWORD, "'tunnel', NULL, NULL"),
        (PASSWORD, "'jump', NULL, NULL"),
        (PASSWORD, "'proxy', NULL, NULL"),
        (
            PASSWORD,
            "'direct', '01920000-0000-7000-8000-000000000001', NULL",
        ),
    ];
    for (auth, route) in refused {
        assert!(
            insert(conn, &id(2), "bad", auth, route).is_err(),
            "{auth} / {route}"
        );
    }
    insert(
        conn,
        &id(2),
        "keyed",
        "'key', 'a', 'f', 'p', 'imported', 1",
        DIRECT,
    )
    .unwrap();
    assert!(
        insert(conn, &id(3), "OK", PASSWORD, DIRECT).is_err(),
        "names are unique ignoring case"
    );
}

#[test]
fn references_are_enforced() {
    let store = Store::open_in_memory().unwrap();
    let conn = &store.conn;
    let bastion = "01920000-0000-7000-8000-000000000001";
    let stranger = ProxyId::generate().to_string();
    assert!(
        insert(
            conn,
            bastion,
            "self",
            PASSWORD,
            &format!("'jump', '{bastion}', NULL")
        )
        .is_err(),
        "a server never jumps through itself"
    );
    assert!(
        insert(
            conn,
            bastion,
            "p",
            PASSWORD,
            &format!("'proxy', NULL, '{stranger}'")
        )
        .is_err(),
        "the proxy must exist"
    );
    insert(conn, bastion, "bastion", PASSWORD, DIRECT).unwrap();
    let web = "01920000-0000-7000-8000-000000000002";
    insert(
        conn,
        web,
        "web",
        PASSWORD,
        &format!("'jump', '{bastion}', NULL"),
    )
    .unwrap();
    assert!(
        conn.execute("DELETE FROM ssh_servers WHERE id = ?1", [bastion])
            .is_err(),
        "a jump server is not deleted from under another"
    );
    assert!(
        conn.execute(
            "INSERT INTO ssh_server_access VALUES (?1, ?2)",
            [web.to_owned(), InstanceId::generate().to_string()],
        )
        .is_err(),
        "the account must exist"
    );
}
