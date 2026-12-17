//! Granted sessions against a pretend daemon: their states and times, what everyone is told,
//! and what is written of them. Who gets in through the endpoint is in `endpoint_tests.rs`.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use cm_platform::ipc::Stream;
use cm_plugin_channel::ErrorCode;
use cm_proto::ErrorCode as DaemonCode;
use jiff::SignedDuration;
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::io::AsyncReadExt;
use tokio::sync::Semaphore;
use tokio::time::sleep;

use super::state::{ASKING, LONGEST, UNSHOWN, WAITING};
use super::testing::Desk;
use super::*;
use crate::connection::room;
use crate::origin::Origin;

pub(super) const PLUGIN: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";
const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);

pub(super) struct Setup {
    pub(super) grants: Arc<Grants>,
    pub(super) desk: Arc<Desk>,
    news: Arc<News>,
    /// The plugin's program, as the daemon started it.
    pub(super) program: Option<ProcessIdentity>,
    stop: CancellationToken,
    ended: CancellationToken,
}

pub(super) fn setup() -> Setup {
    let news = Arc::<News>::default();
    let grants = Arc::new(Grants::new(Arc::clone(&news)));
    let desk = Desk::of(&grants);
    Setup {
        grants,
        desk,
        news,
        // This test plays the plugin's program itself.
        program: ProcessIdentity::of(std::process::id()).unwrap(),
        stop: CancellationToken::new(),
        ended: CancellationToken::new(),
    }
}

fn person(label: &str, detail: Option<&str>) -> RequestSession {
    RequestSession {
        peer_label: label.to_owned(),
        peer_detail: detail.map(str::to_owned),
    }
}

impl Setup {
    fn ask_for(&self, person: RequestSession) -> Result<SessionRequested, ApiError> {
        let asker = Asker {
            plugin: Plugin {
                id: PLUGIN.to_owned(),
                slug: "sample-plugin".to_owned(),
                name: "Sample".to_owned(),
                names: BTreeMap::from([("zh-TW".to_owned(), "範例".to_owned())]),
            },
            program: self.program.clone(),
            stop: self.stop.clone(),
            ended: self.ended.clone(),
        };
        self.grants.request(asker, person)
    }

    fn ask(&self) -> Result<SessionRequested, ApiError> {
        self.ask_for(person("Chen", None))
    }

    /// A session the person allowed, by its id.
    pub(super) fn allowed(&self) -> String {
        let grant = self.ask().unwrap().grant;
        self.grants.answer(&grant, true).unwrap();
        grant
    }

    /// One more connection that the daemon welcomed, and its other end.
    fn connected(&self) -> (Session, Stream) {
        let id = self.grants.lock().open.as_ref().unwrap().id;
        let (here, there) = Stream::pair().unwrap();
        let session = self.grants.connect(id, &here).unwrap();
        session.greeted();
        (session, there)
    }

    /// How the only session ended, as its record says.
    fn reason(&self) -> Option<String> {
        self.desk.row().ended.map(|(_, reason)| reason)
    }
}

/// What becomes of a request without parameters.
fn passage(session: &Session, method: &str) -> Passage {
    session.passage(method, &Value::Null)
}

#[tokio::test(start_paused = true)]
async fn one_nobody_decides_on_ends_after_ninety_seconds() {
    let setup = setup();
    let requested = setup.ask().unwrap();
    assert_eq!(requested.protocol, cm_proto::PROTOCOL_VERSION);
    sleep(ASKING - SECOND).await;
    assert_eq!(setup.desk.told(), ["asking"]);
    assert_eq!(setup.reason(), None);
    sleep(2 * SECOND).await;
    assert_eq!(setup.desk.told(), ["asking", "Unanswered"]);
    assert_eq!(setup.reason().as_deref(), Some("unanswered"));
    assert_eq!(setup.desk.row().allowed_at, None);
    let late = setup.grants.answer(&requested.grant, true).unwrap_err();
    assert_eq!(
        (late.code, late.param("what")),
        (DaemonCode::NotFound, Some("grant"))
    );
}

#[tokio::test(start_paused = true)]
async fn one_nobody_connects_to_ends_half_an_hour_after_it_was_allowed() {
    let setup = setup();
    let grant = setup.ask().unwrap().grant;
    sleep(MINUTE).await;
    setup.grants.answer(&grant, true).unwrap();
    sleep(WAITING - SECOND).await;
    assert_eq!(setup.desk.told(), ["asking", "waiting"]);
    sleep(2 * SECOND).await;
    assert_eq!(setup.desk.told(), ["asking", "waiting", "Unused"]);
    assert_eq!(setup.reason().as_deref(), Some("unused"));
}

#[tokio::test(start_paused = true)]
async fn one_in_use_ends_eight_hours_after_it_was_allowed() {
    let setup = setup();
    setup.allowed();
    sleep(20 * MINUTE).await;
    let (session, mut there) = setup.connected();
    sleep(LONGEST - 20 * MINUTE - SECOND).await;
    assert_eq!(setup.desk.told(), ["asking", "waiting", "active+"]);
    assert_eq!(passage(&session, "system.status"), Passage::Open);
    sleep(2 * SECOND).await;
    assert_eq!(setup.desk.told().last().unwrap(), "TimeLimit");
    assert_eq!(setup.reason().as_deref(), Some("timeLimit"));
    assert_eq!(passage(&session, "system.status"), Passage::Over);
    assert_eq!(there.read(&mut [0; 1]).await.unwrap(), 0, "it is cut off");
}

/// The computer slept: the clock the timers go by stood still meanwhile.
#[tokio::test(start_paused = true)]
async fn one_whose_time_passed_unseen_is_over_for_the_first_who_asks() {
    let setup = setup();
    setup.ask().unwrap();
    let now = Now::read();
    let later = |seconds| Now {
        wall: now.wall + SignedDuration::from_secs(seconds),
        ..now
    };
    assert!(setup.grants.at(later(89)).open.is_some());
    assert!(setup.grants.at(later(90)).open.is_none());
    assert_eq!(setup.desk.told(), ["asking", "Unanswered"]);
}

#[tokio::test(start_paused = true)]
async fn refusing_always_counts_and_allowing_twice_changes_nothing() {
    let refused = setup();
    let grant = refused.ask().unwrap().grant;
    refused.grants.answer(&grant, false).unwrap();
    assert_eq!(refused.desk.told(), ["asking", "Refused"]);

    let setup = setup();
    let grant = setup.allowed();
    setup.grants.answer(&grant, true).unwrap();
    let (_session, mut there) = setup.connected();
    setup.grants.answer(&grant, true).unwrap();
    assert_eq!(setup.desk.told(), ["asking", "waiting", "active+"]);
    // Another window's dialog was still open.
    setup.grants.answer(&grant, false).unwrap();
    assert_eq!(setup.desk.told().last().unwrap(), "ByPerson");
    assert_eq!(there.read(&mut [0; 1]).await.unwrap(), 0);
    let again = setup.grants.answer(&grant, false).unwrap_err();
    assert_eq!(again.code, DaemonCode::NotFound);
}

#[tokio::test(start_paused = true)]
async fn there_is_one_at_a_time_and_only_its_own_plugin_ends_it() {
    let setup = setup();
    let grant = setup.ask().unwrap().grant;
    let busy = setup.ask().unwrap_err();
    assert_eq!(
        (busy.code, busy.app_code.as_deref()),
        (ErrorCode::Unavailable, Some("busy"))
    );
    let others = setup.grants.end_for("another", &grant).await.unwrap_err();
    assert_eq!(others.code, ErrorCode::NotFound);
    setup.grants.end_for(PLUGIN, "unknown").await.unwrap();
    assert_eq!(setup.desk.told(), ["asking"]);
    setup.grants.end_for(PLUGIN, &grant).await.unwrap();
    assert_eq!(setup.desk.told(), ["asking", "ByPlugin"]);
    // Ended already, whoever asks.
    setup.grants.end_for(PLUGIN, &grant).await.unwrap();
    setup.grants.end_for("another", &grant).await.unwrap();
    setup.grants.end(&grant).await;

    let second = setup.allowed();
    setup.grants.end(&grant).await;
    assert_eq!(setup.desk.told().last().unwrap(), "waiting");
    setup.grants.end(&second).await;
    assert_eq!(setup.desk.told().last().unwrap(), "ByPerson");
}

#[tokio::test(start_paused = true)]
async fn the_person_is_asked_at_most_ten_times_in_ten_minutes() {
    let setup = setup();
    for _ in 0..10 {
        let grant = setup.ask().unwrap().grant;
        setup.grants.answer(&grant, false).unwrap();
        sleep(SECOND).await;
    }
    let error = setup.ask().unwrap_err();
    assert_eq!(
        (error.code, error.retry_after_ms),
        (ErrorCode::RateLimited, Some(590_000))
    );
    sleep(590 * SECOND).await;
    let grant = setup.ask().unwrap().grant;
    setup.grants.answer(&grant, false).unwrap();
    assert_eq!(setup.ask().unwrap_err().retry_after_ms, Some(1000));
}

#[tokio::test(start_paused = true)]
async fn none_starts_without_a_member_or_for_a_run_that_stops() {
    let code = |error: ApiError| (error.code, error.app_code);
    let unavailable =
        |app_code: Option<&str>| (ErrorCode::Unavailable, app_code.map(str::to_owned));
    let mut setup = setup();
    setup.desk.is_signed_in.store(false, Ordering::SeqCst);
    let nobody = setup.ask().unwrap_err();
    assert_eq!(code(nobody), unavailable(Some("auth_required")));
    setup.desk.is_signed_in.store(true, Ordering::SeqCst);

    let program = setup.program.take();
    assert_eq!(code(setup.ask().unwrap_err()), unavailable(None));
    setup.program = program;

    setup.stop.cancel();
    assert_eq!(code(setup.ask().unwrap_err()), unavailable(None));
    setup.stop = CancellationToken::new();
    setup.grants.close().await;
    assert_eq!(code(setup.ask().unwrap_err()), unavailable(None));
    assert!(setup.desk.published.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn who_it_is_for_is_plain_text() {
    let setup = setup();
    let long = "陳".repeat(81);
    for (label, detail) in [
        ("", None),
        (" \u{200b}\n", None),
        ("“\u{200b}」 \"", None),
        (long.as_str(), None),
        ("Chen", Some("x".repeat(161).as_str())),
    ] {
        let error = setup.ask_for(person(label, detail)).unwrap_err();
        assert_eq!(error.code, ErrorCode::Invalid, "{label:?}");
    }
    let odd = person(" Chen\u{202e}\n\tLi ", Some("One\nline"));
    let grant = setup.ask_for(odd).unwrap().grant;
    let shown = setup.desk.last().grants[0].clone();
    assert_eq!(shown.peer_label, "Chen Li");
    assert_eq!(shown.peer_detail.as_deref(), Some("One line"));
    assert_eq!((shown.name.as_str(), shown.id), ("範例", grant.clone()));
    setup.grants.answer(&grant, false).unwrap();

    setup.ask_for(person("“Chen”", Some(" \n "))).unwrap();
    let shown = setup.desk.last().grants[0].clone();
    assert_eq!(shown.peer_label, "“Chen”", "the app takes the marks out");
    assert_eq!(shown.peer_detail, None);
    sleep(SECOND).await;
    // The line about them is for deciding alone.
    let rows = setup.desk.rows.lock().unwrap().clone();
    assert!(!format!("{rows:?}").contains("One line"));
    assert_eq!(rows[1].peer_label, "Chen Li");
}

#[tokio::test(start_paused = true)]
async fn the_plugin_hears_each_state_once() {
    let setup = setup();
    let grant = setup.allowed();
    let first = setup.connected();
    drop(first);
    let (session, _there) = setup.connected();
    let open = setup.desk.last().grants[0].clone();
    setup.grants.end_for(PLUGIN, &grant).await.unwrap();
    drop(session);
    // The app sees the connection come and go; to the plugin it is its own.
    assert_eq!(
        setup.desk.told(),
        [
            "asking", "waiting", "active+", "active", "active+", "ByPlugin"
        ]
    );

    let mut following = setup.news.follow(PLUGIN, vec![SESSIONS_CHANGED]);
    let ended: Value = serde_json::from_str(&following.next().await.unwrap().json).unwrap();
    assert_eq!(
        ended,
        json!({"grant": grant, "state": "ended", "reason": "byPlugin"})
    );
    let second = setup.allowed();
    let mut heard = Vec::new();
    for _ in 0..2 {
        let item = following.next().await.unwrap();
        heard.push(serde_json::from_str::<Value>(&item.json).unwrap());
    }
    let (_session, _there) = setup.connected();
    let active: Value = serde_json::from_str(&following.next().await.unwrap().json).unwrap();
    assert_eq!(
        (
            &heard[0]["grant"],
            &heard[0]["state"],
            &heard[0]["endpoint"]
        ),
        (&json!(second), &json!("asking"), &Value::Null)
    );
    assert_eq!(heard[1]["state"], "waiting");
    let endpoint = heard[1]["endpoint"].as_str().unwrap();
    assert!(std::path::Path::new(endpoint).exists());
    assert_eq!(active["state"], "active");
    assert_eq!(active["endpoint"], endpoint);
    let longest = open.allowed_at.unwrap() + SignedDuration::from_hours(8);
    assert_eq!(open.until, longest);
}

#[tokio::test(start_paused = true)]
async fn what_it_is_refused_is_counted_by_name_alone() {
    let setup = setup();
    let grant = setup.allowed();
    let (session, _there) = setup.connected();
    sleep(SECOND).await;
    for method in [
        "system.shutdown",
        "plugin.grantAnswer",
        "system.shutdown",
        "plugin.\u{202e}something",
    ] {
        match passage(&session, method) {
            Passage::Refused(error) => assert_eq!(error.param("reason"), Some("remote_daemon")),
            other => panic!("{method}: {other:?}"),
        }
    }
    let voice = session.passage("prefs.update", &json!({"voice": {}}));
    assert!(matches!(voice, Passage::Refused(_)), "{voice:?}");
    for method in [
        "system.status",
        "terminal.attach",
        "prefs.update",
        "no.such",
    ] {
        assert_eq!(passage(&session, method), Passage::Open, "{method}");
    }
    let refused = [
        ("system.shutdown", 2),
        ("plugin.*", 1),
        ("plugin.grantAnswer", 1),
        ("prefs.update", 1),
    ]
    .map(|(method, count)| (method.to_owned(), count));
    // The log says it at once, the record by and by.
    let logged = setup.grants.log(None).await.unwrap();
    assert_eq!(logged.len(), 1);
    assert_eq!((logged[0].connections, logged[0].ended_at), (1, None));
    let logged = logged[0].refused.iter();
    let logged: Vec<_> = logged.map(|one| (one.method.clone(), one.count)).collect();
    assert_eq!(logged, refused);
    assert!(setup.desk.row().refused.is_empty());
    sleep(20 * SECOND).await;
    assert_eq!(setup.desk.row().refused, refused);

    setup.grants.end(&grant).await;
    let log = setup.grants.log(Some(1)).await.unwrap();
    assert_eq!(log[0].reason, Some(PluginGrantEnd::ByPerson));
    for limit in [0, 201] {
        let error = setup.grants.log(Some(limit)).await.unwrap_err();
        assert_eq!(error.code, DaemonCode::InvalidRequest);
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_that_waited_for_room_is_not_carried_out_once_it_is_over() {
    for ends_by_itself in [false, true] {
        let setup = setup();
        let grant = setup.allowed();
        let (session, _there) = setup.connected();
        let origin = Origin::Granted(session);
        let in_flight = Arc::new(Semaphore::new(1));
        let busy = room(&in_flight, &origin).await.expect("there is room");
        let mut waiting = std::pin::pin!(room(&in_flight, &origin));
        assert!(futures::poll!(&mut waiting).is_pending());
        if ends_by_itself {
            sleep(LONGEST).await;
        } else {
            setup.grants.end(&grant).await;
        }
        drop(busy);
        assert!(waiting.await.is_none());
        // Its place is free, for whoever is still served.
        assert!(room(&in_flight, &Origin::Local).await.is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn it_ends_with_the_run_of_the_plugin_that_asked() {
    let setup = setup();
    setup.allowed();
    let (session, mut there) = setup.connected();
    setup
        .grants
        .plugin_stops("another", PluginGrantEnd::PluginRemoved);
    assert_eq!(passage(&session, "system.status"), Passage::Open);
    setup.ended.cancel();
    assert_eq!(there.read(&mut [0; 1]).await.unwrap(), 0);
    sleep(SECOND).await;
    assert_eq!(setup.desk.told().last().unwrap(), "PluginStopped");
    assert_eq!(setup.reason().as_deref(), Some("pluginStopped"));
}

#[tokio::test(start_paused = true)]
async fn whoever_stops_the_plugin_says_why_it_ended() {
    for (why, reason) in [
        (PluginGrantEnd::PluginUpdated, "pluginUpdated"),
        (PluginGrantEnd::PluginDisabled, "pluginDisabled"),
        (PluginGrantEnd::PluginRemoved, "pluginRemoved"),
        (PluginGrantEnd::PluginBlocked, "pluginBlocked"),
    ] {
        let setup = setup();
        setup.allowed();
        let (_session, mut there) = setup.connected();
        // As `Plugins::stop` does: nothing the run still asks for opens another.
        setup.stop.cancel();
        setup.grants.plugin_stops(PLUGIN, why);
        assert!(setup.ask().is_err());
        assert_eq!(there.read(&mut [0; 1]).await.unwrap(), 0, "{reason}");
        sleep(SECOND).await;
        assert_eq!(setup.reason().as_deref(), Some(reason));
    }
    let setup = setup();
    setup.allowed();
    setup.grants.sign_out();
    sleep(SECOND).await;
    assert_eq!(setup.reason().as_deref(), Some("signedOut"));
}

#[tokio::test(start_paused = true)]
async fn a_stopping_daemon_waits_for_the_last_record() {
    let setup = setup();
    setup.allowed();
    let (_session, mut there) = setup.connected();
    setup.grants.close().await;
    assert_eq!(setup.reason().as_deref(), Some("daemonStopped"));
    assert_eq!(setup.desk.row().connections, 1);
    assert_eq!(there.read(&mut [0; 1]).await.unwrap(), 0);
}

#[tokio::test(start_paused = true)]
async fn one_that_no_window_shows_ends_after_ten_seconds() {
    for is_used in [false, true] {
        let setup = setup();
        setup.allowed();
        let connected = is_used.then(|| setup.connected());
        let state = if is_used { "active+" } else { "waiting" };
        // The app started again, or another window of it closed.
        for windows in [0, 1, 2, 1, 0, 1] {
            setup.desk.windows.send_replace(windows);
            sleep(UNSHOWN - SECOND).await;
        }
        sleep(MINUTE).await;
        assert_eq!(setup.desk.told().last().unwrap(), state);

        setup.desk.windows.send_replace(0);
        sleep(UNSHOWN - SECOND).await;
        assert_eq!(setup.desk.told().last().unwrap(), state);
        sleep(2 * SECOND).await;
        assert_eq!(setup.desk.told().last().unwrap(), "AppClosed");
        assert_eq!(setup.reason().as_deref(), Some("appClosed"));
        if let Some((session, mut there)) = connected {
            assert_eq!(passage(&session, "system.status"), Passage::Over);
            assert_eq!(there.read(&mut [0; 1]).await.unwrap(), 0);
        }
        assert_eq!(
            setup.desk.shown.load(Ordering::SeqCst),
            1,
            "the app is opened to ask alone"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn one_the_person_decides_on_waits_for_the_app_to_open() {
    let setup = setup();
    setup.desk.windows.send_replace(0);
    let grant = setup.ask().unwrap().grant;
    assert_eq!(setup.desk.shown.load(Ordering::SeqCst), 1);
    sleep(ASKING - SECOND).await;
    assert_eq!(setup.desk.told(), ["asking"]);
    // Allowed, and the window that did so is gone before it heard anything.
    setup.grants.answer(&grant, true).unwrap();
    sleep(UNSHOWN - SECOND).await;
    assert_eq!(setup.desk.told(), ["asking", "waiting"]);
    sleep(2 * SECOND).await;
    assert_eq!(setup.desk.told(), ["asking", "waiting", "AppClosed"]);
}

#[tokio::test(start_paused = true)]
async fn one_whose_endpoint_cannot_open_fails() {
    let setup = setup();
    let grant = setup.ask().unwrap().grant;
    setup.desk.lose_folder();
    setup.grants.answer(&grant, true).unwrap();
    assert_eq!(setup.desk.told(), ["asking", "Failed"]);
    sleep(SECOND).await;
    let row = setup.desk.row();
    assert_eq!((row.allowed_at, row.connections), (None, 0));
    assert_eq!(setup.reason().as_deref(), Some("failed"));
}
