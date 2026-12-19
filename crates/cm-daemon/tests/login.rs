//! Signing in on another device: while Linux has no Google Chrome, sign-in links from Claude
//! Code become requests whose link carries Claude Code's manual redirect, and requests end with
//! their session or when a client dismisses them.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::{Client, ConnectOptions};
use cm_model::LoginRequestId;
use cm_proto::method;
use cm_proto::{ClientKind, ErrorCode, Event, LoginOutcome, LoginTarget};
use common::login::{SIGN_IN, SIGN_IN_ELSEWHERE, ask_to_sign_in, running};
use common::next_event;
use common::real::RealDaemon;
use url::Url;

/// A daemon whose accounts' Linux cannot install Google Chrome, which would take their
/// sign-ins over at once.
async fn without_chrome() -> RealDaemon {
    let daemon = RealDaemon::start().await;
    daemon.hypervisor.os.lock().unwrap().chrome_failures = u32::MAX;
    daemon
}

#[tokio::test]
async fn sign_in_links_become_requests_with_the_manual_redirect() {
    let daemon = without_chrome().await;
    let (client, id, project) = running(&daemon).await;
    let mut events = client.subscribe(None).await.unwrap();
    let session = ask_to_sign_in(&daemon, project.path(), SIGN_IN).await;
    let Event::LoginRequested(request) = next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(request.instance, id);
    assert_eq!(request.url, SIGN_IN_ELSEWHERE);
    let redirect = Url::parse(&request.url)
        .unwrap()
        .query_pairs()
        .find(|(name, _)| name == "redirect_uri")
        .map(|(_, value)| value.into_owned());
    assert_eq!(
        redirect.as_deref(),
        Some("https://platform.claude.com/oauth/code/callback")
    );
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    assert_eq!(snapshot.logins, std::slice::from_ref(&request));
    drop(session);
    daemon.stop().await;
}

#[tokio::test]
async fn the_app_is_opened_only_while_no_app_window_listens() {
    let daemon = without_chrome().await;
    let (client, _, project) = running(&daemon).await;
    let mut events = client.subscribe(None).await.unwrap();
    let session = ask_to_sign_in(&daemon, project.path(), SIGN_IN).await;
    next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await;
    common::eventually(|| async {
        daemon.daemon.apps.requested() == ["dev.zoe.claude-manager.dev"]
    })
    .await;
    drop(session);

    // An app window listening for events shows the request itself.
    let options = ConnectOptions::existing(ClientKind::Gui, daemon.daemon.paths.socket());
    let window = Client::connect(&options).await.unwrap();
    let window_events = window.subscribe(None).await.unwrap();
    let session = ask_to_sign_in(&daemon, project.path(), SIGN_IN).await;
    next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await;
    assert_eq!(daemon.daemon.apps.requested().len(), 1);
    drop((session, window_events, window));
    daemon.stop().await;
}

#[tokio::test]
async fn other_pages_and_ended_sessions_leave_nothing_pending() {
    let daemon = without_chrome().await;
    let (client, _, project) = running(&daemon).await;
    let mut events = client.subscribe(None).await.unwrap();
    let session = ask_to_sign_in(&daemon, project.path(), "https://evil.example/oauth").await;
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    assert!(snapshot.logins.is_empty());
    drop(session);

    let session = ask_to_sign_in(&daemon, project.path(), SIGN_IN).await;
    let Event::LoginRequested(request) = next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await
    else {
        unreachable!()
    };
    // Closing the terminal ends Claude Code, and with it the sign-in.
    session.control().close().await.unwrap();
    let Event::LoginFinished(finished) = next_event(&mut events, |event| {
        matches!(event, Event::LoginFinished(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(finished.request_id, request.request_id);
    assert_eq!(finished.outcome, LoginOutcome::Expired);

    let session = ask_to_sign_in(&daemon, project.path(), SIGN_IN).await;
    let Event::LoginRequested(request) = next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await
    else {
        unreachable!()
    };
    let target = LoginTarget {
        request_id: request.request_id,
    };
    client.call::<method::LoginDismiss>(target).await.unwrap();
    let Event::LoginFinished(finished) = next_event(&mut events, |event| {
        matches!(event, Event::LoginFinished(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(finished.outcome, LoginOutcome::Dismissed);
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    assert!(snapshot.logins.is_empty());

    // Dismissing it again changes nothing; a request never seen is unknown.
    client.call::<method::LoginDismiss>(target).await.unwrap();
    let unknown = client
        .call::<method::LoginDismiss>(LoginTarget {
            request_id: LoginRequestId::generate(),
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    drop(session);
    daemon.stop().await;
}
