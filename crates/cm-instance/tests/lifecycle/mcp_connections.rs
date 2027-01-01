//! Hundreds of MCP connections at once, each a program in Linux, on SSH connections apart from
//! the one the terminals share.

use std::io::Write;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_instance::testing::FakeVm;
use cm_instance::{
    InstanceError, InstanceState, MCP_BRIDGE, SessionEvent, SessionHandle, StopMode,
};

use crate::fixture::{Fixture, WAIT};

/// What one SSH connection carries, and all of an account's together.
const PROGRAMS: usize = 192;
const ALL: usize = 3 * PROGRAMS;

fn attach(conn: usize) -> Vec<String> {
    [MCP_BRIDGE, "attach", &conn.to_string(), "nonce"]
        .map(str::to_owned)
        .to_vec()
}

/// `count` MCP connections, all asked for at the same moment.
async fn open(fixture: &Arc<Fixture>, count: usize) -> Vec<Result<SessionHandle, InstanceError>> {
    let asked = (0..count).map(|conn| {
        let fixture = Arc::clone(fixture);
        tokio::spawn(async move { fixture.runtime.open_mcp_connection(attach(conn)).await })
    });
    let mut opened = Vec::new();
    for asked in asked.collect::<Vec<_>>() {
        opened.push(asked.await.unwrap());
    }
    opened
}

async fn carried(fixture: &Arc<Fixture>, count: usize) -> Vec<SessionHandle> {
    let opened = open(fixture, count).await;
    opened.into_iter().collect::<Result<_, _>>().unwrap()
}

/// Waits until Linux carries MCP connections like this, one number for each SSH connection.
async fn settles(vm: &FakeVm, expected: &[usize]) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while vm.attached() != expected {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{:?}, not {expected:?}",
            vm.attached()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// What a test's thread, where its tasks run, warns about.
#[derive(Clone, Default)]
struct Warnings(Arc<Mutex<Vec<u8>>>);

impl Write for Warnings {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Warnings {
    /// Those from now on, until what comes with them drops. The subscriber is registered twice:
    /// with one alone, the first thread to reach a log line decides for all of them whether
    /// anyone wants it, and other tests' threads have none.
    fn kept() -> (Self, impl Sized) {
        let warnings = Self::default();
        let writer = warnings.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let subscriber = Arc::new(subscriber);
        let second = tracing::Dispatch::new(Arc::clone(&subscriber));
        let first = tracing::subscriber::set_default(subscriber);
        (warnings, (first, second))
    }

    fn of_connections(&self) -> Vec<String> {
        let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
        text.lines()
            .filter(|line| line.contains("could not open another SSH connection for MCP"))
            .map(str::to_owned)
            .collect()
    }
}

/// Asks for some that give up one after another, as those do that were asked for in turn.
async fn give_up(fixture: &Arc<Fixture>) {
    let asked = (1..=8).map(|turn| {
        let fixture = Arc::clone(fixture);
        tokio::spawn(async move {
            let opened = fixture.runtime.open_mcp_connection(attach(0));
            let limit = Duration::from_millis(50) * turn;
            tokio::time::timeout(limit, opened).await.is_err()
        })
    });
    for gave_up in asked.collect::<Vec<_>>() {
        assert!(gave_up.await.unwrap());
    }
}

async fn ends(mut handle: SessionHandle) {
    let ended = async {
        while let Some(event) = handle.recv().await {
            if matches!(event, SessionEvent::Exit(_)) {
                return;
            }
        }
    };
    tokio::time::timeout(WAIT, ended)
        .await
        .expect("it lives on");
}

#[tokio::test]
async fn all_that_an_account_may_hold_are_carried_at_once() {
    let fixture = Arc::new(Fixture::new().ready().await);
    let vm = fixture.hypervisor.last_vm();
    // 64 conversations with six servers each, then up to the most an account may hold: more
    // than one SSH connection takes. The terminals' own carries none of them.
    let mut carried_now = carried(&fixture, 64 * 6).await;
    assert_eq!(vm.attached(), [0, PROGRAMS, PROGRAMS]);
    carried_now.extend(carried(&fixture, 512 - 64 * 6).await);
    assert_eq!(vm.attached(), [0, PROGRAMS, PROGRAMS, 128]);

    // They stop at a number, and one that ends makes room for one more.
    carried_now.extend(carried(&fixture, ALL - 512).await);
    let refused = open(&fixture, 1).await.remove(0);
    assert!(
        matches!(refused, Err(InstanceError::Busy(_))),
        "{refused:?}"
    );
    drop(carried_now.remove(0));
    settles(&vm, &[0, PROGRAMS - 1, PROGRAMS, PROGRAMS]).await;
    carried_now.extend(carried(&fixture, 1).await);
    assert_eq!(vm.attached(), [0, PROGRAMS, PROGRAMS, PROGRAMS]);
}

#[tokio::test]
async fn a_connection_with_nothing_left_to_carry_goes() {
    let fixture = Arc::new(Fixture::new().ready().await);
    let vm = fixture.hypervisor.last_vm();
    let mut first = carried(&fixture, PROGRAMS).await;
    let more = carried(&fixture, 8).await;
    settles(&vm, &[0, PROGRAMS, 8]).await;
    drop(more);
    first.truncate(5);
    settles(&vm, &[0, 5, 0]).await;
    first.extend(carried(&fixture, 1).await);
    settles(&vm, &[0, 6]).await;
}

#[tokio::test]
async fn one_that_breaks_takes_only_its_own_with_it() {
    let fixture = Arc::new(Fixture::new().ready().await);
    let vm = fixture.hypervisor.last_vm();
    let full = carried(&fixture, PROGRAMS).await;
    let with_room = carried(&fixture, 8).await;

    // The next ones ask it before this end has noticed that it is gone, and get another.
    vm.drop_connection(2);
    let mut others = carried(&fixture, 16).await;
    for handle in with_room {
        ends(handle).await;
    }
    settles(&vm, &[0, PROGRAMS, 16]).await;

    vm.drop_connection(1);
    for handle in full {
        ends(handle).await;
    }
    settles(&vm, &[0, 16]).await;
    others.extend(carried(&fixture, 1).await);
    assert_eq!(vm.attached(), [0, 17]);
}

#[tokio::test]
async fn while_none_can_be_added_those_there_live_on() {
    let (warnings, _kept) = Warnings::kept();
    let fixture = Arc::new(Fixture::new().ready().await);
    let vm = fixture.hypervisor.last_vm();
    let mut there = carried(&fixture, PROGRAMS).await;
    vm.refuses_ssh.store(true, Ordering::SeqCst);
    for refused in open(&fixture, 64).await {
        assert!(refused.is_err());
    }
    // Those that waited together for a new one do not all try the same again.
    let tries = vm.refused_ssh.load(Ordering::SeqCst);
    assert!((1..8).contains(&tries), "{tries} tries");
    assert_eq!(vm.attached(), [0, PROGRAMS]);
    // The log has the cause, once until one could be made again, however often it is tried.
    assert!(open(&fixture, 1).await.remove(0).is_err());
    let warned = warnings.of_connections();
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("Connection reset by peer"), "{warned:?}");
    // One of them ending is room enough.
    drop(there.remove(0));
    settles(&vm, &[0, PROGRAMS - 1]).await;
    there.extend(carried(&fixture, 1).await);

    vm.refuses_ssh.store(false, Ordering::SeqCst);
    there.extend(carried(&fixture, 8).await);
    assert_eq!(vm.attached(), [0, PROGRAMS, 8]);
    there.extend(carried(&fixture, PROGRAMS - 8).await);
    vm.refuses_ssh.store(true, Ordering::SeqCst);
    assert!(open(&fixture, 1).await.remove(0).is_err());
    assert_eq!(warnings.of_connections().len(), 2);
}

#[tokio::test]
async fn one_that_was_begun_carries_those_in_line_though_who_began_it_gave_up() {
    let fixture = Arc::new(Fixture::new().ready().await);
    let vm = fixture.hypervisor.last_vm();
    let before = vm.asked_ssh.load(Ordering::SeqCst);
    vm.stands_still.store(true, Ordering::SeqCst);
    let goes_on = async {
        give_up(&fixture).await;
        vm.stands_still.store(false, Ordering::SeqCst);
    };
    let ((), there) = tokio::join!(goes_on, carried(&fixture, PROGRAMS));
    assert_eq!(vm.attached(), [0, PROGRAMS]);
    // None of those that gave up let go of one: sshd turns away who does that often.
    assert_eq!(vm.asked_ssh.load(Ordering::SeqCst) - before, 1);
    drop(there);
}

#[tokio::test]
async fn those_in_line_hear_that_it_failed_though_who_began_it_gave_up() {
    let (warnings, _kept) = Warnings::kept();
    let fixture = Arc::new(Fixture::new().ready().await);
    let vm = fixture.hypervisor.last_vm();
    vm.stands_still.store(true, Ordering::SeqCst);
    vm.refuses_ssh.store(true, Ordering::SeqCst);
    let goes_on = async {
        give_up(&fixture).await;
        vm.stands_still.store(false, Ordering::SeqCst);
    };
    let ((), heard) = tokio::join!(goes_on, open(&fixture, 8));
    for refused in heard {
        assert!(
            matches!(refused, Err(InstanceError::Busy(_))),
            "{refused:?}"
        );
    }
    // None of them tried the same again, and the log has the cause.
    assert_eq!(vm.refused_ssh.load(Ordering::SeqCst), 1);
    assert_eq!(warnings.of_connections().len(), 1);
}

#[tokio::test]
async fn one_nobody_waits_for_any_more_is_not_left_in_linux() {
    let fixture = Arc::new(Fixture::new().ready().await);
    let vm = fixture.hypervisor.last_vm();
    let there = carried(&fixture, 1).await;
    vm.os.lock().unwrap().mcp_attach_delay = Duration::from_millis(300);
    let limit = Duration::from_millis(100);
    let asked = tokio::time::timeout(limit, fixture.runtime.open_mcp_connection(attach(1)));
    assert!(asked.await.is_err());
    settles(&vm, &[0, 2]).await;
    settles(&vm, &[0, 1]).await;
    drop(there);
}

#[tokio::test]
async fn a_stop_or_a_crash_leaves_nothing_of_them() {
    let fixture = Arc::new(Fixture::new().ready().await);
    for stop in [Some(StopMode::Graceful), Some(StopMode::Force), None] {
        let vm = fixture.hypervisor.last_vm();
        let there = carried(&fixture, PROGRAMS + 8).await;
        assert_eq!(vm.attached(), [0, PROGRAMS, 8]);
        if let Some(mode) = stop {
            fixture.runtime.stop(mode).await.unwrap();
        } else {
            vm.crash("QEMU error");
            fixture
                .wait_for(|state| matches!(state, InstanceState::Failed(_)))
                .await;
        }
        for handle in there {
            ends(handle).await;
        }
        assert!(matches!(
            open(&fixture, 1).await.remove(0),
            Err(InstanceError::NotRunning)
        ));

        // The next boot has connections of its own.
        fixture.runtime.ensure_ready().await.unwrap();
        let next = fixture.hypervisor.last_vm();
        let again = carried(&fixture, 8).await;
        assert_eq!(next.attached(), [0, 8]);
        drop(again);
        settles(&next, &[0, 0]).await;
    }
}
