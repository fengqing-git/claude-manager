//! The way the pool takes to a server each time it connects, also when a change let go of the
//! connection while it was being made.

use std::path::PathBuf;
use std::sync::Arc;

use cm_model::SshServerId;
use cm_platform::MemoryStore;
use cm_proto::{ErrorCode, NewSshServer, SshAuthInput, SshRoute, SshSecret, UpdateSshServer};

use super::{Failure, SshServers, pool_key};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

fn nothing_saved() -> Arc<SshServers> {
    SshServers::new(
        StoreHandle::new(cm_store::Store::open_in_memory().unwrap()),
        Arc::new(MemoryStore::new()),
        EventBus::new(),
        PathBuf::new(),
        PathBuf::new(),
    )
}

/// A port nothing listens on.
async fn closed_port() -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

async fn add(servers: &SshServers, name: &str, port: u16, route: SshRoute) -> SshServerId {
    let host_key = cm_ssh::public_key_line(&cm_ssh::generate_ed25519(), "");
    let added = servers
        .add(NewSshServer {
            name: name.to_owned(),
            host: "127.0.0.1".to_owned(),
            port,
            user: "deploy".to_owned(),
            auth: SshAuthInput::Password {
                password: SshSecret::new("hunter2"),
            },
            route,
            host_key: Some(host_key),
            note: String::new(),
            accounts: Vec::new(),
        })
        .await;
    added.unwrap().id
}

/// Gives a server that is reached directly another name.
async fn rename(servers: &SshServers, server: SshServerId, name: &str, port: u16) {
    servers
        .update(UpdateSshServer {
            server,
            name: name.to_owned(),
            host: "127.0.0.1".to_owned(),
            port,
            user: "deploy".to_owned(),
            auth: SshAuthInput::Keep,
            route: SshRoute::Direct,
            host_key: None,
            note: String::new(),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_server_is_connected_to_again_only_as_it_still_is() {
    let (servers, port) = (nothing_saved(), closed_port().await);
    let jump = add(&servers, "jump", port, SshRoute::Direct).await;
    let other = add(&servers, "other", port, SshRoute::Direct).await;
    let behind = add(&servers, "behind", port, SshRoute::Jump { via: jump }).await;
    let taken = servers.load().await.unwrap();
    let server = taken.server(behind).unwrap();

    // As a changed proxy does: its connections go, and their key with them.
    servers.forget(&[behind]);
    let way = servers.route_now(server, &taken.servers, true).await;
    assert_eq!(way.ok().map(|way| way.hops.len()), Some(2));
    let known = servers.keys.lock().unwrap().get(&behind).cloned();
    assert_eq!(
        known,
        Some(vec![pool_key(server)]),
        "the next change finds it"
    );

    rename(&servers, other, "another", port).await;
    let way = servers.route_now(server, &taken.servers, true).await;
    assert!(way.is_ok(), "it is not on the way");

    rename(&servers, jump, "bastion", port).await;
    let refused = servers.route_now(server, &taken.servers, true).await.err();
    let code = refused.map(|refused| refused.api.code);
    assert_eq!(code, Some(ErrorCode::Busy));
}

/// A job that runs there is ended with what it was started with.
#[tokio::test]
async fn a_server_that_changed_is_still_reached_as_it_was() {
    let (servers, port) = (nothing_saved(), closed_port().await);
    let build = add(&servers, "build", port, SshRoute::Direct).await;
    let taken = servers.load().await.unwrap();
    rename(&servers, build, "builder", port).await;
    let server = taken.server(build).unwrap();
    let failure = servers.connection(server, &taken.servers).await.err();
    // Tried, not refused: nothing listens there.
    assert!(matches!(failure, Some(Failure::Ssh(_))), "{failure:?}");
}
