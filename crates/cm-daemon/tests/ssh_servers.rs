//! `sshServer.*` through the protocol: registering servers with their secrets in the
//! (in-memory) keychain, the checks on what clients send, jump chains and proxies, who may
//! use a server, and what deleting an account or resetting everything leaves behind. No SSH
//! server is reached: tests that connect use a port where nothing listens.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_platform::SecretStore;
use cm_proto::method;
use cm_proto::{
    DeleteInstance, DraftSshServer, ErrorCode, Event, NewSshServer, ProxyTarget,
    RESET_CONFIRMATION, ResetParams, SetSshServerAccess, SshAuth, SshAuthInput, SshForwardTarget,
    SshKeyOrigin, SshRoute, SshSecret, SshServer, SshServerTarget, TestSshServer, UpdateSshServer,
};
use common::{TestDaemon, create_instance, create_proxy, fast_timing, next_event, test_shortcuts};
use serde_json::Value;
use tempfile::TempDir;

/// A daemon whose home folder (for `~/.ssh/config`) is a temporary one.
async fn start_daemon() -> TestDaemon {
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
        guest_browser: cm_daemon::GuestBrowserChoice::Always,
    })
    .await
}

fn new_server(name: &str, auth: SshAuthInput) -> NewSshServer {
    NewSshServer {
        name: name.into(),
        host: "127.0.0.1".into(),
        port: 1,
        user: "deploy".into(),
        auth,
        route: SshRoute::Direct,
        host_key: None,
        note: String::new(),
        accounts: Vec::new(),
    }
}

fn password(text: &str) -> SshAuthInput {
    SshAuthInput::Password {
        password: SshSecret::new(text),
    }
}

fn update(server: &SshServer, auth: SshAuthInput) -> UpdateSshServer {
    UpdateSshServer {
        server: server.id,
        name: server.name.clone(),
        host: server.host.clone(),
        port: server.port,
        user: server.user.clone(),
        auth,
        route: server.route,
        host_key: None,
        note: server.note.clone(),
    }
}

fn stored(daemon: &TestDaemon, server: &SshServer) -> Option<Value> {
    daemon
        .secrets
        .ssh_secret(&server.id.to_string())
        .unwrap()
        .map(|bytes| serde_json::from_slice(&bytes).unwrap())
}

fn host_key() -> String {
    cm_ssh::public_key_line(&cm_ssh::generate_ed25519(), "")
}

#[tokio::test]
async fn servers_are_added_listed_changed_and_removed_with_their_secrets() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let work = create_instance(&client, "Work", None).await.instance.id;

    let mut new = new_server("prod-web", password("hunter2"));
    new.accounts = vec![work];
    new.note = "the shop's web server".into();
    let added = client.call::<method::SshServerAdd>(new).await.unwrap();
    assert_eq!(added.auth, SshAuth::Password);
    assert_eq!(added.accounts, [work]);
    assert_eq!(added.host_key, None);
    assert_eq!(
        stored(&daemon, &added).unwrap(),
        serde_json::json!({"password": "hunter2"})
    );
    let Event::SshServersChanged(announced) = next_event(&mut events, |event| {
        matches!(event, Event::SshServersChanged(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(announced, std::slice::from_ref(&added));
    let listed = client.call::<method::SshServerList>(()).await.unwrap();
    assert_eq!(listed, std::slice::from_ref(&added));
    assert!(!serde_json::to_string(&listed).unwrap().contains("hunter2"));

    // A key, decrypted once and stored without its passphrase.
    let key = cm_ssh::generate_ed25519();
    let text = cm_ssh::encode_private_key(&key).unwrap();
    let keyed = client
        .call::<method::SshServerAdd>(new_server(
            "Build.1",
            SshAuthInput::Key {
                private_key: SshSecret::new(text.as_str()),
                passphrase: None,
            },
        ))
        .await
        .unwrap();
    let SshAuth::Key(info) = &keyed.auth else {
        panic!("expected a key");
    };
    assert_eq!(info.algorithm, "ssh-ed25519");
    assert_eq!(info.origin, SshKeyOrigin::Imported);
    assert_eq!(info.fingerprint, cm_ssh::key_fingerprint(&key));
    assert!(stored(&daemon, &keyed).unwrap()["privateKey"].is_string());

    // A key file, read once.
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("id_ed25519");
    std::fs::write(&file, text.as_bytes()).unwrap();
    let from_file = client
        .call::<method::SshServerAdd>(new_server(
            "from-file",
            SshAuthInput::KeyFile {
                path: file.to_str().unwrap().into(),
                passphrase: None,
            },
        ))
        .await
        .unwrap();
    assert!(matches!(from_file.auth, SshAuth::Key(_)));
    let generated = client
        .call::<method::SshServerAdd>(new_server(
            "generated",
            SshAuthInput::Generate {
                install_password: None,
            },
        ))
        .await
        .unwrap();
    let SshAuth::Key(info) = &generated.auth else {
        panic!("expected a key");
    };
    assert_eq!(info.origin, SshKeyOrigin::Generated);
    assert!(info.public_key.ends_with(" claude-manager"));

    // Changing the address forgets the trusted key; keeping the sign-in keeps the secret.
    let mut changed = update(&added, SshAuthInput::Keep);
    changed.host_key = Some(host_key());
    let trusted = client
        .call::<method::SshServerUpdate>(changed)
        .await
        .unwrap();
    assert!(trusted.host_key.is_some());
    assert!(trusted.updated_at > added.updated_at);
    let mut moved = update(&trusted, SshAuthInput::Keep);
    moved.host = "Example.COM".into();
    let moved = client.call::<method::SshServerUpdate>(moved).await.unwrap();
    assert_eq!(moved.host, "example.com");
    assert_eq!(moved.host_key, None);
    assert_eq!(moved.accounts, [work]);
    assert_eq!(stored(&daemon, &moved).unwrap()["password"], "hunter2");
    let renamed = client
        .call::<method::SshServerUpdate>(update(&moved, password("new-password")))
        .await
        .unwrap();
    assert_eq!(
        stored(&daemon, &renamed).unwrap()["password"],
        "new-password"
    );

    client
        .call::<method::SshServerRemove>(SshServerTarget { server: keyed.id })
        .await
        .unwrap();
    assert_eq!(stored(&daemon, &keyed), None, "the secret goes with it");
    let missing = client
        .call::<method::SshServerRemove>(SshServerTarget { server: keyed.id })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    daemon.stop().await;
}

#[tokio::test]
async fn what_clients_send_is_checked() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    client
        .call::<method::SshServerAdd>(new_server("prod", password("pw")))
        .await
        .unwrap();
    let refused = |new: NewSshServer| {
        let client = &client;
        async move { client.call::<method::SshServerAdd>(new).await.unwrap_err() }
    };
    assert_eq!(
        refused(new_server("PROD", password("pw"))).await.code,
        ErrorCode::NameTaken
    );
    assert_eq!(
        refused(new_server("two words", password("pw"))).await.code,
        ErrorCode::SshServerNameInvalid
    );
    let mut bad_host = new_server("a", password("pw"));
    bad_host.host = "bad host".into();
    assert_eq!(refused(bad_host).await.code, ErrorCode::InvalidHost);
    let mut bad_port = new_server("b", password("pw"));
    bad_port.port = 0;
    assert_eq!(refused(bad_port).await.code, ErrorCode::InvalidPort);
    let mut bad_user = new_server("c", password("pw"));
    bad_user.user = "two words".into();
    assert_eq!(refused(bad_user).await.code, ErrorCode::InvalidRequest);
    let mut long_note = new_server("d", password("pw"));
    long_note.note = "n".repeat(501);
    assert_eq!(refused(long_note).await.code, ErrorCode::InvalidRequest);
    assert_eq!(
        refused(new_server("e", SshAuthInput::Keep)).await.code,
        ErrorCode::InvalidRequest
    );
    let junk_key = SshAuthInput::Key {
        private_key: SshSecret::new("not a key"),
        passphrase: None,
    };
    assert_eq!(
        refused(new_server("f", junk_key)).await.code,
        ErrorCode::SshKeyInvalid
    );
    let mut bad_key = new_server("g", password("pw"));
    bad_key.host_key = Some("not a host key".into());
    assert_eq!(refused(bad_key).await.code, ErrorCode::InvalidRequest);
    let unknown = refused(NewSshServer {
        accounts: vec![cm_model::InstanceId::generate()],
        ..new_server("h", password("pw"))
    })
    .await;
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let listed = client.call::<method::SshServerList>(()).await.unwrap();
    assert_eq!(listed.len(), 1, "nothing refused was saved");
    assert!(
        daemon
            .secrets
            .ssh_secret(&listed[0].id.to_string())
            .unwrap()
            .is_some()
    );
    daemon.stop().await;
}

#[tokio::test]
async fn jump_chains_and_proxies_must_exist_and_stay_in_use() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let bastion = client
        .call::<method::SshServerAdd>(new_server("bastion", password("pw")))
        .await
        .unwrap();
    let mut behind = new_server("internal", password("pw"));
    behind.route = SshRoute::Jump { via: bastion.id };
    let internal = client.call::<method::SshServerAdd>(behind).await.unwrap();
    let in_use = client
        .call::<method::SshServerRemove>(SshServerTarget { server: bastion.id })
        .await
        .unwrap_err();
    assert_eq!(in_use.code, ErrorCode::SshServerInUse);
    assert_eq!(in_use.param("name"), Some("internal"));
    // The bastion may not go through the server behind it.
    let mut looping = update(&bastion, SshAuthInput::Keep);
    looping.route = SshRoute::Jump { via: internal.id };
    let refused = client
        .call::<method::SshServerUpdate>(looping)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    let mut nowhere = new_server("nowhere", password("pw"));
    nowhere.route = SshRoute::Jump {
        via: cm_model::SshServerId::generate(),
    };
    assert_eq!(
        client
            .call::<method::SshServerAdd>(nowhere)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );

    let proxy = create_proxy(&client, "Office").await;
    let mut proxied = new_server("proxied", password("pw"));
    proxied.route = SshRoute::Proxy { proxy };
    client.call::<method::SshServerAdd>(proxied).await.unwrap();
    let refused = client
        .call::<method::ProxyDelete>(ProxyTarget { id: proxy })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProxyInUse);
    assert_eq!(refused.param("servers"), Some("proxied"));
    daemon.stop().await;
}

#[tokio::test]
async fn a_proxy_run_by_xray_carries_ssh_routes_too() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let node = client
        .call::<method::ProxyCreate>(cm_proto::NewProxy {
            name: "Node".into(),
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some("trojan://ssh-route-pass@node.example.com:443?sni=node.example.com".into()),
        })
        .await
        .unwrap();
    assert_eq!(node.protocol, cm_model::ProxyProtocol::Trojan);
    let mut proxied = new_server("through-node", password("pw"));
    proxied.route = SshRoute::Proxy { proxy: node.id };
    let server = client.call::<method::SshServerAdd>(proxied).await.unwrap();
    assert_eq!(server.route, SshRoute::Proxy { proxy: node.id });
    let refused = client
        .call::<method::ProxyDelete>(ProxyTarget { id: node.id })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProxyInUse);
    daemon.stop().await;
}

#[tokio::test]
async fn access_follows_the_list_and_deleted_accounts() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let work = create_instance(&client, "Work", None).await.instance.id;
    let spare = create_instance(&client, "Spare", None).await.instance.id;
    let server = client
        .call::<method::SshServerAdd>(new_server("prod", password("pw")))
        .await
        .unwrap();
    assert!(server.accounts.is_empty(), "new servers have no accounts");
    let granted = client
        .call::<method::SshServerSetAccess>(SetSshServerAccess {
            server: server.id,
            accounts: vec![spare, work],
        })
        .await
        .unwrap();
    assert_eq!(granted.accounts, [work, spare], "in account order");
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: spare,
            confirm: "claude2".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let listed = client.call::<method::SshServerList>(()).await.unwrap();
    assert_eq!(listed[0].accounts, [work]);
    let activity = client
        .call::<method::SshServerActivityList>(())
        .await
        .unwrap();
    assert_eq!(activity.len(), 1);
    assert_eq!(
        (
            activity[0].connections,
            activity[0].jobs,
            activity[0].forwards.len()
        ),
        (0, 0, 0)
    );
    let unknown = client
        .call::<method::SshServerCloseForward>(SshForwardTarget {
            id: "ssh-forward:1".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    daemon.stop().await;
}

#[tokio::test]
async fn tests_report_failures_without_saving_anything() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let server = client
        .call::<method::SshServerAdd>(new_server("prod", password("pw")))
        .await
        .unwrap();
    // Nothing listens on port 1 of this computer.
    let tested = client
        .call::<method::SshServerTest>(TestSshServer {
            server: Some(server.id),
            draft: None,
            accept_host_key: None,
        })
        .await
        .unwrap();
    assert!(!tested.is_ok);
    assert_eq!(
        tested.error.as_ref().map(|error| error.code),
        Some(ErrorCode::SshConnectFailed)
    );
    let draft = client
        .call::<method::SshServerTest>(TestSshServer {
            server: None,
            draft: Some(Box::new(DraftSshServer {
                base: Some(server.id),
                host: "127.0.0.1".into(),
                port: 1,
                user: "deploy".into(),
                auth: SshAuthInput::Keep,
                route: SshRoute::Direct,
            })),
            accept_host_key: None,
        })
        .await
        .unwrap();
    assert!(!draft.is_ok);
    let both = client
        .call::<method::SshServerTest>(TestSshServer {
            server: None,
            draft: None,
            accept_host_key: None,
        })
        .await
        .unwrap_err();
    assert_eq!(both.code, ErrorCode::InvalidRequest);
    let listed = client.call::<method::SshServerList>(()).await.unwrap();
    assert_eq!(listed, [server]);
    daemon.stop().await;
}

#[tokio::test]
async fn a_reset_removes_every_server_and_its_secret() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let work = create_instance(&client, "Work", None).await.instance.id;
    let mut new = new_server("prod", password("pw"));
    new.accounts = vec![work];
    let server = client.call::<method::SshServerAdd>(new).await.unwrap();
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::SshServerList>(())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(stored(&daemon, &server), None);
    daemon.stop().await;
}

#[tokio::test]
async fn hosts_of_the_ssh_settings_are_found_and_imported_jump_hosts_first() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let work = create_instance(&client, "Work", None).await.instance.id;
    let ssh = daemon.home().join(".ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    let key = cm_ssh::generate_ed25519();
    std::fs::write(
        ssh.join("id_bastion"),
        cm_ssh::encode_private_key(&key).unwrap().as_bytes(),
    )
    .unwrap();
    std::fs::write(
        ssh.join("config"),
        "Host bastion\n  HostName 10.0.0.1\n  User ops\n  IdentityFile ~/.ssh/id_bastion\n\
         Host web\n  HostName web.internal\n  Port 2222\n  User deploy\n  ProxyJump bastion\n\
         Host *\n  ServerAliveInterval 30\n",
    )
    .unwrap();
    let known = host_key();
    std::fs::write(ssh.join("known_hosts"), format!("10.0.0.1 {known}\n")).unwrap();

    let found = client
        .call::<method::SshServerScanConfig>(())
        .await
        .unwrap();
    let aliases: Vec<&str> = found.iter().map(|host| host.alias.as_str()).collect();
    assert_eq!(aliases, ["bastion", "web"]);
    assert_eq!(found[0].key, cm_proto::SshConfigKeyState::Ready);
    assert!(found[0].known_host_key.is_some());
    assert_eq!(found[1].key, cm_proto::SshConfigKeyState::None);
    assert_eq!(found[1].jump.as_deref(), Some("bastion"));
    assert_eq!((found[1].port, found[1].user.as_str()), (2222, "deploy"));

    let imported = client
        .call::<method::SshServerImport>(cm_proto::ImportSshServers {
            hosts: vec![
                cm_proto::ImportSshHost {
                    alias: "web".into(),
                    name: None,
                    passphrase: None,
                    password: Some(SshSecret::new("web-password")),
                },
                cm_proto::ImportSshHost {
                    alias: "bastion".into(),
                    name: Some("edge".into()),
                    passphrase: None,
                    password: None,
                },
                cm_proto::ImportSshHost {
                    alias: "missing".into(),
                    name: None,
                    passphrase: None,
                    password: None,
                },
            ],
            accounts: vec![work],
        })
        .await
        .unwrap();
    let results: Vec<(&str, bool)> = imported
        .iter()
        .map(|result| (result.alias.as_str(), result.server.is_some()))
        .collect();
    assert_eq!(
        results,
        [("web", true), ("bastion", true), ("missing", false)]
    );
    let web = imported[0].server.as_ref().unwrap();
    let edge = imported[1].server.as_ref().unwrap();
    assert_eq!(edge.name, "edge");
    assert_eq!(web.route, SshRoute::Jump { via: edge.id });
    assert!(edge.host_key.is_some(), "the known_hosts key is trusted");
    assert_eq!(web.host_key, None);
    assert_eq!(web.accounts, [work]);
    assert!(matches!(edge.auth, SshAuth::Key(_)));
    assert_eq!(stored(&daemon, web).unwrap()["password"], "web-password");
    let found = client
        .call::<method::SshServerScanConfig>(())
        .await
        .unwrap();
    assert_eq!(found[0].existing, Some(edge.id));
    daemon.stop().await;
}
