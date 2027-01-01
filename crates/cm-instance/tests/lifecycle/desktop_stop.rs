//! Stopping while Claude Desktop is open: its sessions end the way closing their windows does
//! before Linux is asked to power off, within a limit, and a forced stop does not wait.

use std::time::Duration;

use cm_instance::{DesktopButtons, ExitStatus, InstanceError, InstanceState, StopCause, StopMode};
use tokio::time::Instant;

use crate::fixture::{Fixture, collect};

/// How long a stop waits for Claude Desktop, as `InstanceRuntime::extra_stop_time` says.
const DESKTOP_LIMIT: Duration = Duration::from_secs(15);

async fn with_desktop(configure: impl FnOnce(&mut cm_instance::testing::GuestOs)) -> Fixture {
    let fixture = Fixture::new().ready().await;
    configure(&mut fixture.hypervisor.os.lock().unwrap());
    fixture
}

/// Opens Claude Desktop's session and reads it as the daemon does, until it exits.
async fn open_desktop(fixture: &Fixture) -> tokio::task::JoinHandle<ExitStatus> {
    let session = fixture
        .runtime
        .open_desktop_session(DesktopButtons::Hidden)
        .await
        .unwrap();
    tokio::spawn(async move { collect(session).await.2 })
}

#[tokio::test]
async fn a_graceful_stop_ends_claude_desktop_before_linux_powers_off() {
    let fixture = with_desktop(|os| os.desktop_end_delay = Duration::from_millis(300)).await;
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(fixture.runtime.extra_stop_time(), Duration::ZERO);
    let desktop = open_desktop(&fixture).await;
    assert_eq!(fixture.runtime.extra_stop_time(), DESKTOP_LIMIT);
    assert_eq!(vm.os.lock().unwrap().desktops_running, 1);

    tokio::time::pause();
    let started = Instant::now();
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(2),
        "no wait beyond the app's own: {took:?}"
    );
    assert_eq!(
        vm.os.lock().unwrap().desktops_at_poweroff,
        [0],
        "Claude Desktop had ended when Linux was asked to power off"
    );
    assert_eq!(desktop.await.unwrap(), ExitStatus::Code(0));
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::Requested)
    );
}

#[tokio::test]
async fn a_claude_desktop_that_does_not_end_holds_the_poweroff_back_only_for_the_limit() {
    let fixture = with_desktop(|os| os.desktops_ignore_eof = true).await;
    let vm = fixture.hypervisor.last_vm();
    let desktop = open_desktop(&fixture).await;
    tokio::time::pause();
    let started = Instant::now();
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    let waited = started.elapsed();
    assert!(
        (DESKTOP_LIMIT..DESKTOP_LIMIT + Duration::from_secs(5)).contains(&waited),
        "{waited:?}"
    );
    assert_eq!(vm.os.lock().unwrap().desktops_at_poweroff, [1]);
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::Requested)
    );
    desktop.abort();
}

#[tokio::test]
async fn a_forced_stop_does_not_wait_for_claude_desktop() {
    let fixture = with_desktop(|os| os.desktops_ignore_eof = true).await;
    let vm = fixture.hypervisor.last_vm();
    let desktop = open_desktop(&fixture).await;
    tokio::time::pause();
    let started = Instant::now();
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(vm.os.lock().unwrap().desktops_at_poweroff.is_empty());
    desktop.abort();
}

#[tokio::test]
async fn a_forced_stop_cuts_the_wait_for_claude_desktop_short() {
    let fixture = with_desktop(|os| os.desktops_ignore_eof = true).await;
    let vm = fixture.hypervisor.last_vm();
    let desktop = open_desktop(&fixture).await;
    tokio::time::pause();
    let started = Instant::now();
    let graceful = fixture.runtime.stop(StopMode::Graceful);
    let forced = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        fixture.runtime.stop(StopMode::Force).await
    };
    let (graceful, forced) = tokio::join!(graceful, forced);
    graceful.unwrap();
    forced.unwrap();
    let waited = started.elapsed();
    assert!(waited < DESKTOP_LIMIT, "{waited:?}");
    assert!(vm.os.lock().unwrap().desktops_at_poweroff.is_empty());
    desktop.abort();
}

#[tokio::test]
async fn sessions_that_ended_before_the_stop_are_not_waited_for() {
    let fixture = with_desktop(|_| {}).await;
    let vm = fixture.hypervisor.last_vm();
    let session = fixture
        .runtime
        .open_desktop_session(DesktopButtons::Hidden)
        .await
        .unwrap();
    session.input().eof().await.unwrap();
    assert_eq!(collect(session).await.2, ExitStatus::Code(0));
    assert_eq!(fixture.runtime.extra_stop_time(), Duration::ZERO);
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    assert_eq!(vm.os.lock().unwrap().desktops_at_poweroff, [0]);
}

#[tokio::test]
async fn a_session_that_finishes_opening_after_a_stop_began_is_refused() {
    let fixture = Fixture::new();
    // Linux takes its time, so the stop is still under way when the session has opened.
    fixture.hypervisor.behavior.lock().unwrap().is_stuck = true;
    let fixture = fixture.ready().await;
    let delay = Duration::from_secs(2);
    fixture.hypervisor.os.lock().unwrap().desktop_open_delay = delay;
    tokio::time::pause();
    let opening = fixture.runtime.open_desktop_session(DesktopButtons::Hidden);
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        fixture.runtime.stop(StopMode::Graceful).await
    };
    let (opened, stopped) = tokio::join!(opening, stopping);
    stopped.unwrap();
    assert!(
        matches!(opened, Err(InstanceError::NotRunning)),
        "{opened:?}"
    );
}

#[tokio::test]
async fn linux_ending_while_claude_desktop_ends_cuts_the_wait_short() {
    let fixture = with_desktop(|os| os.desktops_ignore_eof = true).await;
    let vm = fixture.hypervisor.last_vm();
    let desktop = open_desktop(&fixture).await;
    tokio::time::pause();
    let started = Instant::now();
    let stopping = fixture.runtime.stop(StopMode::Graceful);
    let powering_off = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        vm.power_off();
    };
    let (stopped, ()) = tokio::join!(stopping, powering_off);
    stopped.unwrap();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert!(
        vm.os.lock().unwrap().desktops_at_poweroff.is_empty(),
        "nothing left to ask"
    );
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::Requested)
    );
    desktop.abort();
}
