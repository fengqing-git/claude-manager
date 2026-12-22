//! Proxies that go through another one of the backup first: only they need version 4, what a
//! backup may not claim about a route, and restoring routes whole or not at all.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use cm_model::ProxyName;
use cm_platform::MemoryStore;
use cm_proto::ErrorCode;
use secrecy::ExposeSecret;
use serde_json::{Value, json};

use super::front_node_tests::{StickyNodes, refuse_commits, restore};
use super::*;
use crate::backup::error::BackupError;
use crate::backup::fixtures::{self, decode_value, fronted_socks, json_of, node_of, proxy_of};
use crate::backup::format::encode;

const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com";

/// A SOCKS5 server with a password.
fn server(name: &str) -> Proxy {
    Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse(name).unwrap(),
        ..fixtures::settings().proxies.remove(0)
    }
}

/// Servers that each go through the next one; this computer connects to the last.
fn line(names: &[&str]) -> Vec<Proxy> {
    let mut proxies: Vec<Proxy> = names.iter().map(|name| server(name)).collect();
    for index in 1..proxies.len() {
        proxies[index - 1].front_id = Some(proxies[index].id);
    }
    proxies
}

/// A backup of just `proxies`. A server's user name is its own name; what has no password runs
/// [`TROJAN`].
fn backup(proxies: &[Proxy], password: &str) -> Payload {
    let mut settings = fixtures::settings();
    settings.instances.clear();
    settings.folders.clear();
    settings.proxies = proxies.to_vec();
    let (mut credentials, mut cores) = (BTreeMap::new(), BTreeMap::new());
    for proxy in proxies {
        if proxy.has_credentials {
            let login = ProxyCredentials {
                username: proxy.name.as_str().to_owned(),
                password: password.into(),
            };
            credentials.insert(proxy.id, login);
        } else {
            cores.insert(proxy.id, node_of(TROJAN));
        }
    }
    Payload::new(settings, credentials, cores, Timestamp::UNIX_EPOCH).unwrap()
}

/// The route `exit` → `osaka` (a node) → `tokyo`, and a backup of the same proxies in which
/// all of it differs: who goes through whom, the passwords, and `osaka`, now a server.
fn route_and_change() -> (Payload, Payload) {
    let [mut exit, tokyo] = ["exit", "tokyo"].map(server);
    let mut osaka = proxy_of("osaka", &node_of(TROJAN));
    osaka.front_id = Some(tokyo.id);
    exit.front_id = Some(osaka.id);
    let route = backup(&[exit.clone(), osaka.clone(), tokyo.clone()], "first");
    let changed = [
        Proxy {
            front_id: None,
            ..exit.clone()
        },
        Proxy {
            id: osaka.id,
            front_id: Some(exit.id),
            ..server("osaka")
        },
        Proxy {
            front_id: Some(osaka.id),
            ..tokyo
        },
    ];
    (route, backup(&changed, "second"))
}

/// Every proxy's record, user name with password, and node, sorted by the proxy's name.
fn kept(store: &Store, secrets: &dyn SecretStore) -> Vec<(Proxy, Option<String>, Option<String>)> {
    let proxies = store.list_proxies().unwrap();
    proxies
        .into_iter()
        .map(|proxy| {
            let login = secrets.proxy_credentials(proxy.id).unwrap();
            let login = login.map(|login| {
                let password = login.password.expose_secret();
                format!("{}:{password}", login.username)
            });
            let node = secrets.proxy_core(proxy.id).unwrap();
            let node = node.map(|node| String::from_utf8(node.to_vec()).unwrap());
            (proxy, login, node)
        })
        .collect()
}

fn is_corrupt(json: &Value) -> bool {
    matches!(decode_value(json), Err(BackupError::Corrupt(_)))
}

/// Word for word what Apps from before version 4 write, so those still read it.
#[test]
fn without_a_front_a_backup_is_written_as_before() {
    let (node, fronted) = (node_of(TROJAN), fronted_socks());
    let mut settings = fixtures::settings();
    settings.proxies.push(proxy_of("osaka", &node));
    settings.proxies.push(proxy_of("static", &fronted));
    let ids: Vec<ProxyId> = settings.proxies.iter().map(|proxy| proxy.id).collect();
    let login = ProxyCredentials {
        username: "user".to_owned(),
        password: "proxy-secret-7319".into(),
    };
    let record = |index: usize, server: &str, secrets: &str| {
        let id = ids[index];
        let dates = r#""createdAt":"1970-01-01T00:00:00Z","updatedAt":"1970-01-01T00:00:00Z""#;
        format!(r#"{{"id":"{id}",{server},"credentials":{secrets},{dates}}}"#)
    };
    let (node_text, fronted_text) = (json!(node.as_json()), json!(fronted.as_json()));
    let records = [
        record(
            0,
            r#""name":"tokyo","host":"proxy.example.com","port":1080"#,
            r#"{"username":"user","password":"proxy-secret-7319"}"#,
        ),
        record(
            1,
            r#""name":"osaka","host":"node.example.com","port":443"#,
            &format!(r#"null,"protocol":"trojan","detail":"TLS","core":{node_text}"#),
        ),
        record(
            2,
            r#""name":"static","host":"203.0.113.9","port":1080"#,
            &format!(r#"null,"detail":"chained","core":{fronted_text}"#),
        ),
    ];

    for version in 1..=records.len() {
        let mut settings = settings.clone();
        settings.proxies.truncate(version);
        let payload = Payload::new(
            settings,
            BTreeMap::from([(ids[0], login.clone())]),
            BTreeMap::from([(ids[1], node.clone()), (ids[2], fronted.clone())]),
            Timestamp::UNIX_EPOCH,
        )
        .unwrap();
        let text = String::from_utf8(encode(&payload).unwrap().to_vec()).unwrap();
        let start = format!(
            r#"{{"format":"cm-backup","version":{version},"createdAt":"1970-01-01T00:00:00Z","#
        );
        assert!(text.starts_with(&start), "{text}");
        let proxies = records[..version].join(",");
        let proxies = format!(r#"],"proxies":[{proxies}],"folders":["#);
        assert!(text.contains(&proxies), "{text}");
    }
}

#[test]
fn a_route_stays_inside_its_backup_and_ends() {
    let names = ["a", "b", "c", "d", "e", "f"];
    let longest = json_of(&backup(&line(&names[1..]), "pass"));
    assert_eq!(longest["version"], 4);
    let proxies = &longest["proxies"];
    assert_eq!(proxies[0]["front"], proxies[1]["id"]);
    assert!(proxies[4].get("front").is_none());
    let decoded = decode_value(&longest).unwrap();
    assert_eq!(decoded.version, 4);
    assert_eq!(decoded.proxies[0].front, Some(decoded.proxies[1].id));

    assert!(is_corrupt(&json_of(&backup(&line(&names), "pass"))));
    let broken = |change: &dyn Fn(&mut Value)| {
        let mut json = longest.clone();
        change(&mut json);
        is_corrupt(&json)
    };
    for version in 1..=3 {
        let is_refused = broken(&|json| json["version"] = json!(version));
        assert!(is_refused, "version {version}");
    }
    let last_goes_through =
        |front: Value| broken(&|json| json["proxies"][4]["front"] = front.clone());
    assert!(last_goes_through(json!(ProxyId::generate())), "a stranger");
    assert!(last_goes_through(proxies[4]["id"].clone()), "itself");
    assert!(last_goes_through(proxies[0]["id"].clone()), "the first");
    assert!(last_goes_through(json!("tokyo")), "a name");
    assert!(!last_goes_through(Value::Null), "none");
    for index in [0_usize, 4] {
        let hide = |json: &mut Value| {
            json["proxies"][index]["host"] = json!(cm_store::HIDDEN_PROXY_HOST);
            json["proxies"][index]["port"] = json!(cm_store::HIDDEN_PROXY_PORT);
        };
        assert!(broken(&hide), "a hidden proxy at {index}");
    }
}

#[test]
fn a_route_comes_back_whole_whatever_was_there() {
    let (route, changed) = route_and_change();
    let ids: Vec<ProxyId> = route.proxies.iter().map(|proxy| proxy.id).collect();
    let mut direct = json_of(&route);
    for proxy in direct["proxies"].as_array_mut().unwrap() {
        proxy.as_object_mut().unwrap().remove("front");
    }
    let direct = decode_value(&direct).unwrap();
    let node = node_of(TROJAN);

    for (case, before) in [
        ("a fresh computer", None),
        ("over the same proxies on their own", Some(&direct)),
        ("over another route", Some(&changed)),
    ] {
        let mut store = Store::open_in_memory().unwrap();
        let secrets = MemoryStore::new();
        if let Some(before) = before {
            restore(&mut store, &secrets, before).unwrap();
        }
        restore(&mut store, &secrets, &route).unwrap();
        let stored = kept(&store, &secrets);
        let found: Vec<_> = stored
            .iter()
            .map(|(proxy, login, node)| {
                // A password that nothing uses any more is forgotten after the restore.
                let login = login.as_deref().filter(|_| proxy.has_credentials);
                (proxy.id, proxy.front_id, login, node.as_deref())
            })
            .collect();
        let expected = [
            (ids[0], Some(ids[1]), Some("exit:first"), None),
            (ids[1], Some(ids[2]), None, Some(node.as_json())),
            (ids[2], None, Some("tokyo:first"), None),
        ];
        assert_eq!(found, expected, "{case}");

        restore(&mut store, &secrets, &direct).unwrap();
        let proxies = store.list_proxies().unwrap();
        assert!(
            proxies.iter().all(|proxy| proxy.front_id.is_none()),
            "a backup from before the route: {case}"
        );
    }
}

#[test]
fn a_restore_that_cannot_be_committed_leaves_routes_and_secrets_alone() {
    let (route, changed) = route_and_change();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("state.db");
    let mut store = Store::open(&path).unwrap();
    let secrets = MemoryStore::new();
    restore(&mut store, &secrets, &route).unwrap();
    let before = kept(&store, &secrets);
    refuse_commits(&path);

    let now = Timestamp::UNIX_EPOCH;
    let refused = apply(&mut store, &secrets, &changed, &HashMap::new(), now).err();
    let reason = Chain(&refused.unwrap()).to_string();
    assert!(reason.contains("FOREIGN KEY"), "{reason}");
    assert_eq!(kept(&store, &secrets), before);
}

/// The first proxy's password is replaced by then, and `osaka`'s node can't be removed.
#[test]
fn a_restore_that_fails_halfway_puts_routes_and_secrets_back() {
    let (route, changed) = route_and_change();
    let mut store = Store::open_in_memory().unwrap();
    let secrets = StickyNodes::default();
    restore(&mut store, &secrets, &route).unwrap();
    let before = kept(&store, &secrets);

    let refused = restore(&mut store, &secrets, &changed).err().unwrap();
    assert_eq!(refused.code, ErrorCode::KeychainFailed);
    assert_eq!(kept(&store, &secrets), before);
}

#[test]
fn a_restore_never_makes_a_route_of_this_computer_too_long() {
    let here = line(&["third", "second", "first", "exit"]);
    let mut route = line(&["exit", "osaka", "tokyo"]);
    route[0].id = here[3].id;
    let mut store = Store::open_in_memory().unwrap();
    let secrets = MemoryStore::new();
    restore(&mut store, &secrets, &backup(&here, "first")).unwrap();
    let before = kept(&store, &secrets);

    let longer = backup(&route, "second");
    let refused = restore(&mut store, &secrets, &longer).err().unwrap();
    assert_eq!(refused.code, ErrorCode::ProxyFrontInvalid);
    assert_eq!(refused.param("reason"), Some("too_many"));
    assert_eq!(refused.param("limit"), Some("4"));
    assert_eq!(refused.param("proxy"), Some("third"));
    assert_eq!(kept(&store, &secrets), before);

    // `second` then goes through four, which is as many as may be.
    let on_its_own = Proxy {
        front_id: None,
        ..here[0].clone()
    };
    store.update_proxy(&on_its_own).unwrap();
    restore(&mut store, &secrets, &longer).unwrap();
    let exit = store.proxy(route[0].id).unwrap().unwrap();
    assert_eq!(exit.front_id, Some(route[1].id));
}

#[test]
fn a_front_that_is_hidden_here_refuses_the_restore() {
    let (mut store, _, delivered) = hidden_tests::store();
    let mut route = line(&["exit", "front"]);
    route[1].id = delivered.proxy_id.unwrap();
    route[0].front_id = delivered.proxy_id;
    let secrets = MemoryStore::new();
    let refused = restore(&mut store, &secrets, &backup(&route, "pass"));
    assert_eq!(refused.err().unwrap().code, ErrorCode::ProxyManaged);
    assert!(store.proxy(route[0].id).unwrap().is_none());
    assert!(secrets.proxy_credentials(route[0].id).unwrap().is_none());
}
