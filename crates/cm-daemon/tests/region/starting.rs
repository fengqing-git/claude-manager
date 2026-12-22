//! What a start waits for: nothing opens in an account before its time zone is settled.

use std::time::Duration;

use cm_client::{DesktopEvent, SessionEvent, open_desktop_app};
use cm_daemon::{RegionTiming, Timing};
use cm_instance::testing::MockSocks;
use cm_model::ProxyCredentials;
use cm_proto::{
    BootPhase, DesktopApp, ErrorCode, InstancePatch, InstanceState, NewInstance, NewProxy,
    StartInstance, method,
};
use tokio::time::{Instant, timeout};

use crate::common::real::CLAUDE_HOST;
use crate::common::{WAIT, eventually, fast_timing, project_dir, share};
use crate::exits::{
    BERLIN, CHICAGO, TOKYO, checks, environment, exits_at, exits_at_an_unknown_place,
    exits_in_the_country_of, exits_without_an_address,
};
use crate::support::{
    NEVER, Story, begin, choose_timezone, follower, held_back, is_let_up, launch, launch_at,
    launch_with, new_account, output, patient, proxy, restless, running_follower, shell, start,
    stop, until_running, until_saved, update, view,
};
use crate::switch::{Line, Switch};

#[tokio::test]
async fn a_new_account_has_its_exits_time_zone_before_anything_of_it_starts() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let line = Switch::before(&socks, Line::Silent).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let account = follower(&client, "Work", proxy).await;
    assert!(!account.is_timezone_settled);
    assert_eq!(
        account.environment.timezone.as_str(),
        "UTC",
        "never this computer's"
    );

    let mut story = Story::of(&client, &account).await;
    begin(&client, account.id).await;
    line.set(Line::Up);
    let scenes = story.of_the_start().await;
    let up: Vec<_> = scenes.iter().filter(|scene| is_let_up(scene)).collect();
    assert!(up.len() > 1, "{scenes:?}");
    for (state, environment) in up {
        assert_eq!(*environment, TOKYO.environment(), "{state:?}");
    }
    let account = view(&client, account.id).await.instance;
    assert!(account.is_timezone_settled);
    assert_eq!(account.follow_proxy_region, Some(true));
    assert!(
        socks
            .connects()
            .iter()
            .all(|connect| connect.is_domain || connect.host == CLAUDE_HOST)
    );
    daemon.stop().await;
}

#[tokio::test]
async fn the_first_shell_of_a_new_account_is_in_its_exits_time_zone() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let proxy = proxy(&client, "Tokyo", socks.address()).await;
    let id = follower(&client, "Work", proxy).await.id;
    let project = project_dir();
    share(&client, project.path(), id).await;

    let mut session = shell(&daemon, id, project.path()).await;
    assert_eq!(output(&mut session).await, "Asia/Tokyo ja_JP.UTF-8\n");
    daemon.stop().await;
}

#[tokio::test]
async fn nothing_opens_until_the_proxy_works() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let line = Switch::before(&socks, Line::Down).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let id = follower(&client, "Work", proxy).await.id;
    let project = project_dir();
    share(&client, project.path(), id).await;

    begin(&client, id).await;
    let mut shell = shell(&daemon, id, project.path()).await;
    let mut chrome = open_desktop_app(&daemon.options(), &id.to_string(), DesktopApp::Chrome)
        .await
        .unwrap();
    let checking = BootPhase::CheckingProxy;
    let first = timeout(WAIT, shell.next_event()).await.unwrap();
    assert_eq!(first, Some(SessionEvent::Progress(checking)));
    let first = timeout(WAIT, chrome.next_event()).await.unwrap();
    assert_eq!(first, Some(DesktopEvent::Progress(checking)));
    let met = line.met();
    eventually(|| async { line.met() >= met + 3 }).await;
    assert_eq!(view(&client, id).await.status.state, held_back());
    // Neither was told anything else in the meantime.
    let early = timeout(Duration::ZERO, shell.next_event()).await;
    assert!(early.is_err(), "{early:?}");
    let early = timeout(Duration::ZERO, chrome.next_event()).await;
    assert!(early.is_err(), "{early:?}");

    line.set(Line::Up);
    assert_eq!(output(&mut shell).await, "Asia/Tokyo ja_JP.UTF-8\n");
    timeout(WAIT, async {
        loop {
            match chrome.next_event().await.unwrap() {
                DesktopEvent::Ready => return,
                DesktopEvent::Progress(_) | DesktopEvent::Installing(_) => {}
                DesktopEvent::Bytes(bytes) if bytes.is_empty() => {}
                other => panic!("Google Chrome did not open: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    drop(chrome);
    daemon.stop().await;
}

#[tokio::test]
async fn an_unknown_place_fails_the_start_until_somebody_names_a_time_zone() {
    let daemon = launch(RegionTiming {
        start_limit: Duration::from_millis(500),
        // The location service is asked once a second at most, longer than this start lasts.
        fresh: NEVER,
        ..patient()
    })
    .await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at_an_unknown_place(&socks);
    let proxy = proxy(&client, "Somewhere", socks.address()).await;
    let account = follower(&client, "Work", proxy).await;

    let mut story = Story::of(&client, &account).await;
    let error = start(&client, account.id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyLocationUnknown);
    assert_eq!(error.param("proxy"), Some("Somewhere"));
    assert_eq!(error.params.len(), 1, "nothing of its address: {error:?}");
    let scenes = story.of_the_start().await;
    assert!(!scenes.iter().any(is_let_up), "{scenes:?}");
    let failed = view(&client, account.id).await;
    assert_eq!(failed.status.state, InstanceState::Failed { error });
    assert!(!failed.instance.is_timezone_settled);

    let chosen = choose_timezone(&client, account.id, "Asia/Taipei").await;
    assert!(chosen.is_timezone_settled);
    assert_eq!(chosen.follow_proxy_region, Some(false));
    start(&client, account.id).await.unwrap();
    let account = view(&client, account.id).await.instance;
    assert_eq!(account.environment.timezone.as_str(), "Asia/Taipei");
    daemon.stop().await;
}

#[tokio::test]
async fn a_proxy_that_is_down_fails_the_start_only_after_several_tries() {
    let daemon = launch(RegionTiming {
        start_limit: Duration::from_millis(500),
        ..patient()
    })
    .await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    let line = Switch::before(&socks, Line::Down).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let account = follower(&client, "Work", proxy).await;

    let mut story = Story::of(&client, &account).await;
    let error = start(&client, account.id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyUnreachable);
    assert_eq!(error.param("proxy"), Some("Tokyo"));
    assert!(
        line.met() > 2,
        "asked when it was made, then again and again"
    );
    let scenes = story.of_the_start().await;
    assert!(!scenes.iter().any(is_let_up), "{scenes:?}");
    daemon.stop().await;
}

/// What waiting can't mend is said at once, however long a start may try.
#[tokio::test]
async fn a_wrong_password_and_a_missing_proxy_fail_the_start_at_once() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::with_credentials("user", "right").await;
    exits_at(&socks, &TOKYO);
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "Tokyo".into(),
            host: "127.0.0.1".into(),
            port: socks.address().port(),
            credentials: Some(ProxyCredentials {
                username: "user".into(),
                password: "wrong".into(),
            }),
            link: None,
            front: None,
        })
        .await
        .unwrap();
    let id = follower(&client, "Work", proxy.id).await.id;
    let error = start(&client, id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyAuthFailed);

    let without = client
        .call::<method::InstanceCreate>(new_account("Nowhere yet", None))
        .await
        .unwrap()
        .instance;
    let error = start(&client, without.id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyNotSet);
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_that_does_not_follow_needs_a_time_zone() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let refused = client
        .call::<method::InstanceCreate>(NewInstance {
            follow_proxy_region: Some(false),
            ..new_account("Work", None)
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    let accounts = client.call::<method::InstanceList>(()).await.unwrap();
    assert!(accounts.is_empty());
    daemon.stop().await;
}

/// What was confirmed holds after the daemon starts again, until something else is known.
#[tokio::test]
async fn a_confirmed_account_starts_without_an_answer_and_is_corrected_by_a_later_one() {
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let proxy = proxy(&client, "Travelling", socks.address()).await;
    let id = running_follower(&client, "Work", proxy).await.id;
    drop(client);
    let dir = daemon.stop().await;

    exits_without_an_address(&socks);
    let daemon = launch_with(dir, restless(), |_| {}).await;
    let client = daemon.client().await;
    start(&client, id).await.unwrap();
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment, TOKYO.environment());
    assert!(account.is_timezone_settled);
    drop(client);

    exits_at(&socks, &BERLIN);
    until_saved(&daemon, id, BERLIN.environment()).await;
    daemon.stop().await;
}

#[tokio::test]
async fn an_exit_that_moved_changes_a_confirmed_account_before_it_is_up() {
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let proxy = proxy(&client, "Travelling", socks.address()).await;
    let account = running_follower(&client, "Work", proxy).await;
    assert_eq!(account.environment, TOKYO.environment());
    drop(client);
    let dir = daemon.stop().await;

    exits_at(&socks, &BERLIN);
    // A start that takes far longer than an answer.
    let slowly = Timing {
        fake_step: Duration::from_millis(200),
        region: patient(),
        ..fast_timing()
    };
    let daemon = launch_at(dir, slowly, |_| {}).await;
    let client = daemon.client().await;
    let mut story = Story::of(&client, &account).await;
    start(&client, account.id).await.unwrap();
    let scenes = story.of_the_start().await;
    assert_eq!(
        scenes.last(),
        Some(&(InstanceState::Running, BERLIN.environment()))
    );
    daemon.stop().await;
}

#[tokio::test]
async fn accounts_that_start_together_on_one_proxy_ask_it_once() {
    let daemon = launch(RegionTiming {
        fresh: NEVER,
        ..patient()
    })
    .await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let line = Switch::before(&socks, Line::Silent).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let work = follower(&client, "Work", proxy).await.id;
    let home = follower(&client, "Home", proxy).await.id;

    begin(&client, work).await;
    begin(&client, home).await;
    line.set(Line::Up);
    for id in [work, home] {
        let account = until_running(&client, id).await;
        assert_eq!(account.environment, TOKYO.environment());
    }
    assert_eq!(checks(&socks), 1);
    daemon.stop().await;
}

/// The proxy took the connection and never answers, so only the cancelling can end the wait.
#[tokio::test]
async fn a_start_that_waits_for_its_proxy_can_be_cancelled_at_once() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let line = Switch::before(&socks, Line::Silent).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let id = follower(&client, "Work", proxy).await.id;

    let stopping = async {
        eventually(|| async { view(&client, id).await.status.state == held_back() }).await;
        eventually(|| async { line.met() > 0 }).await;
        let asked = Instant::now();
        (stop(&client, id).await.state, asked.elapsed())
    };
    let (started, (state, took)) = tokio::join!(start(&client, id), stopping);
    assert_eq!(started.unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(state, InstanceState::Stopped);
    assert!(took < Duration::from_secs(2), "{took:?}");
    daemon.stop().await;
}

/// A restart lets go of the account while it waits, or the time zone could not be written.
#[tokio::test]
async fn a_restart_waits_for_the_time_zone_of_another_proxy() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let (here, there) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&here, &TOKYO);
    exits_at(&there, &BERLIN);
    let line = Switch::before(&there, Line::Silent).await;
    let tokyo = proxy(&client, "Tokyo", here.address()).await;
    let berlin = proxy(&client, "Berlin", line.address()).await;
    let id = running_follower(&client, "Work", tokyo).await.id;
    let patch = InstancePatch {
        proxy_id: Some(berlin),
        ..InstancePatch::default()
    };
    assert!(!update(&client, id, patch).await.is_timezone_settled);

    let restarting = client.call::<method::InstanceRestart>(StartInstance {
        instance: id.to_string(),
        wait: true,
    });
    let answering = async {
        eventually(|| async { view(&client, id).await.status.state == held_back() }).await;
        line.set(Line::Up);
    };
    let both = async { tokio::join!(restarting, answering) };
    let (restarted, ()) = timeout(WAIT, both).await.expect("the restart ends in time");
    assert_eq!(restarted.unwrap().state, InstanceState::Running);
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment, BERLIN.environment());
    assert!(account.is_timezone_settled);
    daemon.stop().await;
}

/// The country is enough to start with, and which of its time zones it is is still looked for.
#[tokio::test]
async fn an_exit_known_by_its_country_alone_starts_and_is_made_exact_later() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_in_the_country_of(&socks, &CHICAGO);
    let line = Switch::before(&socks, Line::Silent).await;
    let proxy = proxy(&client, "America", line.address()).await;
    let id = follower(&client, "Work", proxy).await.id;
    begin(&client, id).await;
    line.set(Line::Up);
    let account = until_running(&client, id).await;
    assert_eq!(
        account.environment,
        environment("America/New_York", "en_US.UTF-8")
    );
    assert!(account.is_timezone_settled);
    drop(client);

    exits_at(&socks, &CHICAGO);
    until_saved(&daemon, id, CHICAGO.environment()).await;
    daemon.stop().await;
}
