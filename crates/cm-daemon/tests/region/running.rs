//! Accounts that run go on having the time zone of their exit, whether or not a client is
//! connected. Each test lets go of its client before anything moves, or right after what moves
//! it.

use cm_client::Client;
use cm_daemon::RegionTiming;
use cm_instance::testing::MockSocks;
use cm_model::ProxyId;
use cm_proto::{
    CredentialsChange, FrontChange, InstancePatch, ProxyPatch, ProxyTarget, UpdateProxy, method,
};

use crate::common::eventually;
use crate::exits::{BERLIN, TOKYO, checks, exits_at};
use crate::support::{
    NEVER, launch, patient, proxy, restless, running_follower, until_saved, update,
};
use crate::switch::{Line, Switch};

/// The proxy's port becomes that of `socks`.
async fn move_proxy(client: &Client, id: ProxyId, port: u16) {
    client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch: ProxyPatch {
                port: Some(port),
                ..ProxyPatch::default()
            },
            credentials: CredentialsChange::Keep,
            front: FrontChange::Keep,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn another_proxy_brings_its_own_time_zone() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let (here, there) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&here, &TOKYO);
    exits_at(&there, &BERLIN);
    let tokyo = proxy(&client, "Tokyo", here.address()).await;
    let berlin = proxy(&client, "Berlin", there.address()).await;
    let account = running_follower(&client, "Work", tokyo).await;
    assert_eq!(account.environment, TOKYO.environment());

    let patch = InstancePatch {
        proxy_id: Some(berlin),
        ..InstancePatch::default()
    };
    update(&client, account.id, patch).await;
    drop(client);
    until_saved(&daemon, account.id, BERLIN.environment()).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_proxy_whose_address_changes_is_asked_again() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let (here, there) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&here, &TOKYO);
    exits_at(&there, &BERLIN);
    let proxy = proxy(&client, "Travelling", here.address()).await;
    let account = running_follower(&client, "Work", proxy).await;
    assert_eq!(account.environment, TOKYO.environment());

    move_proxy(&client, proxy, there.address().port()).await;
    drop(client);
    until_saved(&daemon, account.id, BERLIN.environment()).await;
    daemon.stop().await;
}

#[tokio::test]
async fn an_exit_that_moves_by_itself_is_noticed_at_the_next_look() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let proxy = proxy(&client, "Travelling", socks.address()).await;
    let account = running_follower(&client, "Work", proxy).await;
    assert_eq!(account.environment, TOKYO.environment());
    drop(client);

    exits_at(&socks, &BERLIN);
    until_saved(&daemon, account.id, BERLIN.environment()).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_proxy_that_does_not_answer_is_asked_until_it_does() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let (here, there) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&here, &TOKYO);
    exits_at(&there, &BERLIN);
    let line = Switch::before(&there, Line::Down).await;
    let proxy = proxy(&client, "Travelling", here.address()).await;
    let account = running_follower(&client, "Work", proxy).await;

    move_proxy(&client, proxy, line.address().port()).await;
    drop(client);
    eventually(|| async { line.met() >= 2 }).await;
    line.set(Line::Up);
    until_saved(&daemon, account.id, BERLIN.environment()).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_test_of_the_proxy_counts_for_every_account_on_it() {
    let daemon = launch(RegionTiming {
        fresh: NEVER,
        ..patient()
    })
    .await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let proxy = proxy(&client, "Travelling", socks.address()).await;
    let work = running_follower(&client, "Work", proxy).await;
    let home = running_follower(&client, "Home", proxy).await;
    assert_eq!(home.environment, TOKYO.environment());
    let before = checks(&socks);

    exits_at(&socks, &BERLIN);
    client
        .call::<method::ProxyTest>(ProxyTarget { id: proxy })
        .await
        .unwrap();
    drop(client);
    for account in [work, home] {
        until_saved(&daemon, account.id, BERLIN.environment()).await;
    }
    assert_eq!(checks(&socks), before + 1, "the test's own answer was used");
    daemon.stop().await;
}
