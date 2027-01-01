//! Connections whose `cm-mcp attach` does not start, as while Linux's sshd starts again: each is
//! tried again for as long as Linux waits for it, and then Claude Code is told why.
#![cfg(unix)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::future::BoxFuture;

use super::hub_limits_tests::{Hub, all_given_back, bind_feedback, capture, session};
use super::tests::{FakeLinux, fixture};
use super::*;

const UNREACHABLE: &str = "Claude Manager could not reach this account's Linux; try again";

/// A Linux that starts no `attach` until it has refused `refusals` of them.
struct Refusing {
    linux: FakeLinux,
    refusals: AtomicUsize,
    asked: Arc<AtomicUsize>,
}

impl Launcher for Refusing {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        if argv.get(1).is_some_and(|argument| argument == "attach") {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let left = |left: usize| left.checked_sub(1);
            let refusals = &self.refusals;
            if refusals
                .try_update(Ordering::SeqCst, Ordering::SeqCst, left)
                .is_ok()
            {
                return Box::pin(async { Err("its SSH connection broke".to_owned()) });
            }
        }
        self.linux.launch(argv)
    }

    fn spawn(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestProcess, String>> {
        self.linux.spawn(argv)
    }
}

/// The hub of an account whose Linux refuses so many, and how often it was asked.
async fn hub(host: &Arc<McpHost>, account: InstanceId, refusals: usize) -> (Hub, Arc<AtomicUsize>) {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let hub = Hub::start_on(host, account, Path::new("/"), move |linux| {
        Arc::new(Refusing {
            linux,
            refusals: AtomicUsize::new(refusals),
            asked: count,
        })
    });
    (hub.await, asked)
}

#[tokio::test]
async fn one_that_does_not_start_is_tried_again() {
    let fixture = fixture().await;
    let reports = tempfile::tempdir().unwrap();
    bind_feedback(&fixture.host, reports.path());
    let (mut hub, asked) = hub(&fixture.host, fixture.sharing, 2).await;
    hub.ask_feedback(&session(1)).await;
    let attached = hub.attached().await;
    assert_eq!(asked.load(Ordering::SeqCst), 3);
    drop(attached);
    all_given_back(&hub.bridge).await;
    hub.stop().await;
}

#[tokio::test]
async fn one_that_never_starts_is_refused_before_linux_gives_up() {
    let (captured, _guard) = capture();
    let fixture = fixture().await;
    let reports = tempfile::tempdir().unwrap();
    bind_feedback(&fixture.host, reports.path());
    let (mut hub, asked) = hub(&fixture.host, fixture.sharing, usize::MAX).await;
    let conn = hub.ask_feedback(&session(1)).await;
    while asked.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // From here on nothing but the clock moves it.
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    assert_eq!(hub.refused(conn).await, UNREACHABLE);
    let waited = started.elapsed();
    assert!(waited > Duration::from_secs(25), "after {waited:?}");
    assert!(waited < Duration::from_secs(30), "after {waited:?}");
    let asked = asked.load(Ordering::SeqCst);
    assert!((25..=30).contains(&asked), "asked {asked} times");
    tokio::time::resume();
    all_given_back(&hub.bridge).await;

    let log = captured.text();
    let warnings: Vec<&str> = log.lines().filter(|line| line.contains("WARN")).collect();
    assert_eq!(warnings.len(), 1, "{log}");
    assert!(warnings[0].contains("its SSH connection broke"), "{log}");
    hub.stop().await;
}

#[tokio::test]
async fn nothing_is_tried_again_once_linux_stops() {
    let fixture = fixture().await;
    let reports = tempfile::tempdir().unwrap();
    bind_feedback(&fixture.host, reports.path());
    let (mut hub, asked) = hub(&fixture.host, fixture.sharing, usize::MAX).await;
    hub.ask_feedback(&session(1)).await;
    while asked.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    hub.connections.cancel();
    all_given_back(&hub.bridge).await;
    let tries = asked.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(asked.load(Ordering::SeqCst), tries);
    hub.stop().await;
}
