//! Who operates this computer, as the daemon's events and answers tell it; and the same against
//! a scripted daemon that has to drop events.

use std::cell::Cell;

use cm_client::ConnectOptions;
use cm_model::{Language, Profile};
use cm_platform::ipc::Listener;
use cm_proto::{
    ClientHello, ClientKind, Frame, FrameCodec, PROTOCOL_VERSION, PluginGrants,
    PluginGrantsChanged, Request, Response, ServerHello, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_util::codec::Framed;

use super::*;

pub(crate) fn grant(id: &str, state: PluginGrantState) -> PluginGrant {
    PluginGrant {
        id: id.to_owned(),
        plugin: "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10".to_owned(),
        slug: "side-by-side".to_owned(),
        name: "Side by Side".to_owned(),
        peer_label: "Mia Chen".to_owned(),
        peer_detail: None,
        state,
        connected: state == PluginGrantState::Active,
        requested_at: "2026-12-20T06:00:00Z".parse().unwrap(),
        allowed_at: Some("2026-12-20T06:00:08Z".parse().unwrap()),
        started_at: Some("2026-12-20T06:00:21Z".parse().unwrap()),
        until: "2026-12-20T14:00:08Z".parse().unwrap(),
    }
}

/// What the daemon's event does.
pub(crate) fn tell(operated: &Operated, grants: &[PluginGrant]) {
    operated.changed(grants);
}

fn id(operated: &Operated) -> Option<String> {
    operated.operator().map(|grant| grant.id.clone())
}

#[test]
fn only_a_session_in_use_shows_outside_the_main_window() {
    let operated = Operated::default();
    let mut watched = operated.watch();
    for state in [PluginGrantState::Asking, PluginGrantState::Waiting] {
        operated.changed(&[grant("a", state)]);
        assert_eq!(id(&operated), None, "{state:?}");
    }
    assert!(!watched.has_changed().unwrap());

    operated.changed(&[grant("a", PluginGrantState::Active)]);
    assert!(watched.has_changed().unwrap());
    assert_eq!(watched.borrow_and_update().as_ref().unwrap().id, "a");
    // The same again changes nothing on screen.
    operated.changed(&[grant("a", PluginGrantState::Active)]);
    assert!(!watched.has_changed().unwrap());

    operated.changed(&[]);
    assert_eq!(id(&operated), None);
}

#[test]
fn asks_the_person_only_until_they_answer_or_time_runs_out() {
    let operated = Operated::default();
    let mut watched = operated.watch_asking();
    assert!(!operated.is_asking());

    // Let in: the plugin has yet to say that the other side is there.
    operated.changed(&[grant("a", PluginGrantState::Asking)]);
    assert!(operated.is_asking());
    assert!(*watched.borrow_and_update());
    operated.changed(&[grant("a", PluginGrantState::Waiting)]);
    assert!(!operated.is_asking());
    operated.changed(&[grant("a", PluginGrantState::Active)]);
    assert!(!operated.is_asking());

    // Declined, or not answered in time: it is gone from the list.
    operated.changed(&[grant("b", PluginGrantState::Asking)]);
    assert!(operated.is_asking());
    watched.borrow_and_update();
    operated.changed(&[grant("b", PluginGrantState::Asking)]);
    assert!(!watched.has_changed().unwrap());
    operated.changed(&[]);
    assert!(watched.has_changed().unwrap());
    assert!(!operated.is_asking());
}

#[test]
fn an_answer_older_than_the_last_change_is_left_out() {
    let operated = Operated::default();
    let asked_after = operated.changes();
    operated.changed(&[grant("a", PluginGrantState::Active)]);
    operated.answered(&[], asked_after);
    assert_eq!(id(&operated).as_deref(), Some("a"));
    operated.answered(&[], operated.changes());
    assert_eq!(id(&operated), None);
}

fn welcome() -> Welcome {
    Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: cm_proto::VERSION.into(),
        pid: 4242,
        profile: Profile::Dev,
        language: Language::En,
        outdated: false,
        busy: false,
        login: None,
    }
}

fn snapshot() -> Event {
    Event::Snapshot(Box::new(crate::test_fixtures::snapshot(Vec::new())))
}

#[test]
fn asks_again_whenever_a_change_may_have_gone_unheard() {
    assert!(asks_again(LinkEvent::Connected(&welcome())));
    assert!(asks_again(LinkEvent::Daemon(&snapshot())));

    let changed = PluginGrantsChanged {
        grants: Vec::new(),
        ended: None,
    };
    for event in [
        Event::PluginGrantsChanged(Box::new(changed)),
        Event::SharePagesChanged,
        Event::DaemonStopping,
    ] {
        assert!(!asks_again(LinkEvent::Daemon(&event)), "{event:?}");
    }
    assert!(!asks_again(LinkEvent::Disconnected));
}

#[tokio::test(start_paused = true)]
async fn keeps_asking_for_a_while_as_long_as_the_link_is_up() {
    /// How often it was asked when only the try after `failures` is answered, and what it says
    /// in the end.
    async fn ask(failures: usize, is_connected: bool) -> (usize, Option<ApiError>) {
        let tries = Cell::new(0);
        let question = || async {
            tries.set(tries.get() + 1);
            if tries.get() > failures {
                Ok(())
            } else {
                Err(ApiError::internal("busy"))
            }
        };
        let gave_up = until_answered(question, || is_connected).await;
        (tries.get(), gave_up)
    }
    assert_eq!(ask(0, true).await, (1, None));
    assert_eq!(ask(3, true).await, (4, None));
    let gave_up = Some(ApiError::internal("busy"));
    assert_eq!(ask(usize::MAX, true).await, (PAUSES.len() + 1, gave_up));
    assert_eq!(
        ask(usize::MAX, false).await,
        (1, None),
        "connecting again asks anew"
    );
}

#[tokio::test(start_paused = true)]
async fn a_question_nobody_answers_is_given_up() {
    let asked = until_answered(std::future::pending::<Result<(), ApiError>>, || true);
    let gave_up = tokio::time::timeout(Duration::from_secs(600), asked).await;
    assert!(matches!(gave_up, Ok(Some(_))));

    // One that went under as the link broke keeps none of those after it from being asked.
    let tries = Cell::new(0);
    let question = || async {
        tries.set(tries.get() + 1);
        if tries.get() == 1 {
            std::future::pending::<()>().await;
        }
        Ok(())
    };
    let started = tokio::time::Instant::now();
    assert_eq!(until_answered(question, || true).await, None);
    assert_eq!(tries.get(), 2);
    assert_eq!(started.elapsed(), ANSWERED_WITHIN + PAUSES[0]);
}

/// Greets the app and answers it until it says goodbye. It can't tell about sessions at first;
/// then there is none. One that starts after that it only tells of when asked: the event was
/// among those it had to drop, which the snapshot stands for.
async fn serve(listener: &Listener) {
    let stream = listener.accept().await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = connection.next().await.unwrap().unwrap();
    let ClientHello::Hello(_) = hello.decode_control::<ClientHello>().unwrap().unwrap();
    let greeting = Frame::control(&ServerHello::Welcome(welcome())).unwrap();
    connection.send(greeting).await.unwrap();
    let mut asked = 0;
    while let Some(Ok(frame)) = connection.next().await {
        let Some(Ok(request)) = frame.decode_control::<Request>() else {
            continue;
        };
        let is_about_sessions = request.method == PluginGrantsGet::NAME;
        asked += u32::from(is_about_sessions);
        let body = match (is_about_sessions, asked) {
            (false, _) => Ok(Value::Null),
            (true, 1) => Err(ApiError::internal("busy")),
            (true, 2) => Ok(json!(PluginGrants::default())),
            (true, _) => Ok(json!(PluginGrants {
                grants: vec![grant("a", PluginGrantState::Active)],
            })),
        };
        let answer = Frame::control(&Response::new(request.id, body)).unwrap();
        connection.send(answer).await.unwrap();
        if is_about_sessions && asked == 2 {
            let event = Frame::control(&snapshot()).unwrap();
            connection.send(event).await.unwrap();
        }
        if request.method == "system.shutdown" {
            return;
        }
    }
}

#[tokio::test]
async fn a_start_that_went_unheard_shows_once_the_daemon_sends_a_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = Listener::bind(&socket).unwrap();
    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let link = DaemonLink::new(options, None, false);
    let app = tauri::test::mock_app();
    app.manage(Operated::default());
    follow(app.handle(), &link);
    let mut operator = app.state::<Operated>().watch();
    link.start();

    let seen = async {
        let someone = operator.wait_for(Option::is_some);
        let someone = tokio::time::timeout(Duration::from_secs(10), someone)
            .await
            .expect("the session shows")
            .unwrap()
            .clone();
        assert_eq!(someone.unwrap().id, "a");
        link.stop_daemon().await.unwrap();
    };
    tokio::join!(serve(&listener), seen);
}
