//! Signing in while Linux has no Google Chrome: sign-in links from Claude Code become requests
//! that wait for it, as Claude Code asked for them, and requests end with their session or when
//! a client dismisses them.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::{Client, ConnectOptions, EventStream};
use cm_model::LoginRequestId;
use cm_proto::method;
use cm_proto::{
    ClientKind, ErrorCode, Event, LoginBrowser, LoginOutcome, LoginRequest, LoginTarget,
};
use common::login::{SIGN_IN, ask_to_sign_in, running};
use common::next_event;
use common::real::RealDaemon;

/// A daemon whose accounts' Linux cannot install Google Chrome, which would take their
/// sign-ins over at once.
async fn without_chrome() -> RealDaemon {
    let daemon = RealDaemon::start().await;
    daemon.hypervisor.os.lock().unwrap().chrome_failures = u32::MAX;
    daemon
}

/// The next sign-in asked for that is not `known`, as it is first told.
async fn asked(events: &mut EventStream, known: Option<LoginRequestId>) -> LoginRequest {
    let event = next_event(
        events,
        |event| matches!(event, Event::LoginRequested(asked) if Some(asked.request_id) != known),
    )
    .await;
    match event {
        Event::LoginRequested(request) => request,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn sign_in_links_become_requests_that_say_what_they_wait_for() {
    let daemon = without_chrome().await;
    let (client, id, project) = running(&daemon).await;
    let mut events = client.subscribe(None).await.unwrap();
    let session = ask_to_sign_in(&daemon, project.path(), SIGN_IN).await;
    let request = asked(&mut events, None).await;
    assert_eq!(request.instance, id);
    assert_eq!(request.url, SIGN_IN, "as Claude Code asked for it");
    assert_eq!(request.browser, Some(LoginBrowser::Preparing));
    let told = asked(&mut events, None).await;
    assert_eq!(told.request_id, request.request_id);
    assert!(
        matches!(told.browser, Some(LoginBrowser::Failed { .. })),
        "{told:?}"
    );
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    assert_eq!(snapshot.logins, [told]);
    assert!(snapshot.desktop_wanted.is_empty(), "nothing to open it in");
    drop(session);
    daemon.stop().await;
}

#[tokio::test]
async fn the_app_is_opened_only_while_no_app_window_listens() {
    let daemon = without_chrome().await;
    let (client, _, project) = running(&daemon).await;
    let mut events = client.subscribe(None).await.unwrap();
    let session = ask_to_sign_in(&daemon, project.path(), SIGN_IN).await;
    let first = asked(&mut events, None).await.request_id;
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
    asked(&mut events, Some(first)).await;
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
    let request = asked(&mut events, None).await;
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
    let request = asked(&mut events, Some(request.request_id)).await;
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
