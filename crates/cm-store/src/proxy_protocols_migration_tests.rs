use std::num::NonZeroU16;

use cm_model::{Host, Proxy, ProxyId, ProxyName, ProxyProtocol};
use jiff::Timestamp;

use super::*;
use crate::{RestoreRecords, hidden_proxy_address};

fn proxy(name: &str, protocol: ProxyProtocol, detail: Option<&str>) -> Proxy {
    Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse(name).unwrap(),
        host: Host::parse("node.example.com").unwrap(),
        port: NonZeroU16::new(443).unwrap(),
        has_credentials: false,
        protocol,
        detail: detail.map(str::to_owned),
        front_id: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

fn records(store: &Store, proxies: Vec<Proxy>) -> RestoreRecords {
    RestoreRecords {
        proxies,
        instances: Vec::new(),
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: store.next_slot().unwrap(),
        preferences: store.load_preferences().unwrap(),
        restored_at: Timestamp::UNIX_EPOCH,
    }
}

#[test]
fn proxies_from_before_protocols_are_socks5() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..30]).unwrap();
    // Version 30 as the released app left it: a proxy and a hidden one.
    let (visible, hidden) = (ProxyId::generate(), ProxyId::generate());
    conn.execute(
        "INSERT INTO proxies (id, name, host, port, has_credentials, created_at, updated_at) \
         VALUES (?1, 'tokyo', 'proxy.example.com', 1080, 1, 0, 0)",
        [visible.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO proxies (id, name, host, port, has_credentials, hidden, created_at, \
         updated_at) VALUES (?1, 'managed-1', 'hidden.invalid', 1, 0, 1, 0, 0)",
        [hidden.to_string()],
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let proxies = store.list_proxies().unwrap();
    assert_eq!(proxies.len(), 1);
    assert_eq!(proxies[0].protocol, ProxyProtocol::Socks5);
    assert_eq!(proxies[0].detail, None);
    assert!(proxies[0].has_credentials, "other columns stay");
    let (found, is_hidden) = store.any_proxy(hidden).unwrap().unwrap();
    assert!(is_hidden);
    assert_eq!(
        (found.protocol, found.detail),
        (ProxyProtocol::Socks5, None)
    );
}

#[test]
fn protocols_and_details_are_stored_and_replaced() {
    let mut store = Store::open_in_memory().unwrap();
    let mut vless = proxy("tokyo", ProxyProtocol::Vless, Some("REALITY · TCP"));
    store.create_proxy(&vless).unwrap();
    assert_eq!(store.proxy(vless.id).unwrap().unwrap(), vless);
    assert_eq!(store.proxy_by_name("TOKYO").unwrap().unwrap(), vless);

    vless.protocol = ProxyProtocol::Socks5;
    vless.detail = None;
    vless.has_credentials = true;
    store.update_proxy(&vless).unwrap();
    assert_eq!(store.list_proxies().unwrap(), vec![vless.clone()]);

    let mut restored = vless.clone();
    restored.protocol = ProxyProtocol::Wireguard;
    restored.detail = Some("WireGuard".to_owned());
    let added = proxy("osaka", ProxyProtocol::Hysteria2, None);
    let staged = store
        .stage_restore(&records(&store, vec![restored.clone(), added.clone()]))
        .unwrap();
    staged.commit().unwrap();
    assert_eq!(store.proxy(vless.id).unwrap().unwrap(), restored);
    assert_eq!(store.proxy(added.id).unwrap().unwrap(), added);
}

#[test]
fn the_columns_take_only_known_protocols_and_short_details() {
    let mut store = Store::open_in_memory().unwrap();
    let saved = proxy("tokyo", ProxyProtocol::Trojan, None);
    store.create_proxy(&saved).unwrap();
    let id = saved.id.to_string();
    for statement in [
        "UPDATE proxies SET protocol = 'naive' WHERE id = ?1",
        "UPDATE proxies SET protocol = 'tuic' WHERE id = ?1",
        "UPDATE proxies SET protocol = 'hysteria' WHERE id = ?1",
        "UPDATE proxies SET protocol = 'SOCKS5' WHERE id = ?1",
        "UPDATE proxies SET detail = '' WHERE id = ?1",
        "UPDATE proxies SET detail = printf('%.65c', 'a') WHERE id = ?1",
    ] {
        assert!(store.conn.execute(statement, [&id]).is_err(), "{statement}");
    }
    store
        .conn
        .execute(
            "UPDATE proxies SET detail = printf('%.64c', 'a') WHERE id = ?1",
            [&id],
        )
        .unwrap();
    let too_long = proxy("osaka", ProxyProtocol::Vmess, Some(&"a".repeat(65)));
    assert!(store.create_proxy(&too_long).is_err());
}

#[test]
fn a_hidden_row_says_nothing_of_its_protocol() {
    let mut store = Store::open_in_memory().unwrap();
    let (host, port) = hidden_proxy_address();
    let mut placeholder = proxy("managed-1", ProxyProtocol::Socks5, None);
    placeholder.host = host;
    placeholder.port = port;

    let mut telling = placeholder.clone();
    telling.id = ProxyId::generate();
    telling.name = ProxyName::parse("managed-2").unwrap();
    telling.protocol = ProxyProtocol::Vless;
    let mut staged = store
        .stage_restore(&records(&store, vec![telling.clone()]))
        .unwrap();
    assert!(matches!(
        staged.hide_proxy(telling.id),
        Err(StoreError::Corrupt(_))
    ));
    drop(staged);

    let mut staged = store
        .stage_restore(&records(&store, vec![placeholder.clone()]))
        .unwrap();
    staged.hide_proxy(placeholder.id).unwrap();
    staged.commit().unwrap();
    let id = placeholder.id.to_string();
    for statement in [
        "UPDATE proxies SET protocol = 'vless' WHERE id = ?1",
        "UPDATE proxies SET detail = 'REALITY · TCP' WHERE id = ?1",
    ] {
        assert!(store.conn.execute(statement, [&id]).is_err(), "{statement}");
    }
    let (found, _) = store.any_proxy(placeholder.id).unwrap().unwrap();
    assert_eq!(
        (found.protocol, found.detail),
        (ProxyProtocol::Socks5, None)
    );
}
