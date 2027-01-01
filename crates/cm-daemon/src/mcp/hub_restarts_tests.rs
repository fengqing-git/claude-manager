//! How soon an account's hub is started again: less and less often while nobody needs it, and
//! within seconds for a session that waits for its tools. Conversations with Codex wait for them
//! alike (`codex/tests.rs`).
#![cfg(unix)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::task::{AbortHandle, JoinHandle};
use tokio::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use super::pipe::testing;
use super::session::NoTools;
use super::session_tests::{Account, Linux, all, seconds};
use super::tests::listening;
use super::*;

/// An account's hub and every start of it. None stays up before the account's Linux is better.
pub(super) struct Hubs {
    began: Instant,
    starts: Mutex<Vec<Duration>>,
    is_better: AtomicBool,
    up: Mutex<Option<AbortHandle>>,
    /// As Linux does, or the account that goes away.
    stops: CancellationToken,
    keeping: Mutex<Option<JoinHandle<()>>>,
}

impl Hubs {
    pub(super) fn keep(
        bridge: &Arc<AccountBridge>,
        host: &Arc<McpHost>,
        launcher: Arc<dyn Launcher>,
    ) -> Arc<Self> {
        let hubs = Arc::new(Self {
            began: Instant::now(),
            starts: Mutex::default(),
            is_better: AtomicBool::default(),
            up: Mutex::default(),
            stops: CancellationToken::new(),
            keeping: Mutex::default(),
        });
        let (bridge, host, own) = (Arc::clone(bridge), Arc::clone(host), Arc::clone(&hubs));
        let keeping = tokio::spawn(async move {
            let connections = own.stops.child_token();
            let open = || std::future::ready(Some(own.start()));
            tokio::select! {
                () = keep_hub(&bridge, &host, &launcher, &connections, open) => {}
                () = own.stops.cancelled() => {}
            }
        });
        *hubs.keeping.lock().unwrap() = Some(keeping);
        hubs
    }

    /// Until its Linux is better, every other one cannot be opened and the rest end at once.
    fn start(&self) -> Result<GuestPipe, String> {
        let mut starts = self.starts.lock().unwrap();
        starts.push(self.began.elapsed());
        let (pipe, hub) = testing::pipe();
        if self.is_better.load(Ordering::Relaxed) {
            *self.up.lock().unwrap() = Some(tokio::spawn(listening(hub)).abort_handle());
        } else if starts.len() % 2 == 1 {
            return Err("no channel".to_owned());
        }
        Ok(pipe)
    }

    pub(super) fn stay_up(&self) {
        self.is_better.store(true, Ordering::Relaxed);
    }

    /// The one that is up ends.
    fn end(&self) {
        self.up.lock().unwrap().take().unwrap().abort();
    }

    /// When each start was, in whole seconds.
    pub(super) fn starts(&self) -> Vec<u64> {
        let starts = self.starts.lock().unwrap();
        starts.iter().map(Duration::as_secs).collect()
    }

    async fn stop(&self) {
        self.stops.cancel();
        let keeping = self.keeping.lock().unwrap().take().unwrap();
        let ended = tokio::time::timeout(Duration::from_millis(1), keeping);
        ended.await.expect("it goes on").unwrap();
    }
}

async fn account() -> (Account, Arc<Hubs>) {
    let account = Account::on(Linux::new(100, &[])).await;
    let linux = Arc::clone(&account.linux) as Arc<dyn Launcher>;
    let hubs = Hubs::keep(&account.bridge, &account.fixture.host, linux);
    (account, hubs)
}

#[tokio::test(start_paused = true)]
async fn one_nobody_waits_for_is_started_less_and_less_often() {
    let (_account, hubs) = account().await;
    tokio::time::sleep(seconds(1500)).await;
    let starts = [0, 2, 6, 14, 30, 62, 126, 254, 510, 810, 1110, 1410];
    assert_eq!(hubs.starts(), starts);
}

#[tokio::test(start_paused = true)]
async fn one_that_ran_for_two_minutes_is_started_again_soon() {
    let (_account, hubs) = account().await;
    tokio::time::sleep(seconds(100)).await;
    hubs.stay_up();
    tokio::time::sleep(seconds(160)).await;
    hubs.end();
    // Up for less than that, it counts as one that ended early.
    tokio::time::sleep(seconds(70)).await;
    hubs.end();
    tokio::time::sleep(seconds(20)).await;
    assert_eq!(hubs.starts()[5..], [62, 126, 262, 334]);
}

/// It ended so often that the next start is minutes away.
#[tokio::test(start_paused = true)]
async fn a_session_that_waits_has_it_started_again_at_once() {
    for is_crews in [true, false] {
        let (account, hubs) = account().await;
        tokio::time::sleep(seconds(300)).await;
        assert_eq!(hubs.starts().last(), Some(&254));
        hubs.stay_up();
        let (servers, took) = account.open(is_crews).await;
        assert_eq!(servers, Ok(all(is_crews)));
        assert!(took <= 1, "after {took} s");
        assert_eq!(hubs.starts().last(), Some(&300));
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_that_waits_has_its_tools_once_its_linux_is_better() {
    for (is_crews, late) in [(true, 20), (false, 20), (true, 70)] {
        let (account, hubs) = account().await;
        tokio::time::sleep(seconds(300)).await;
        let better = async {
            tokio::time::sleep(seconds(late)).await;
            hubs.stay_up();
        };
        let ((servers, took), ()) = tokio::join!(account.open(is_crews), better);
        assert_eq!(servers, Ok(all(is_crews)));
        assert!((late..=late + 3).contains(&took), "after {took} s");
    }
}

#[tokio::test(start_paused = true)]
async fn it_is_never_started_again_sooner_than_after_two_seconds() {
    let (account, hubs) = account().await;
    tokio::time::sleep(seconds(300)).await;
    let before = hubs.starts().len();
    let opening = (0..5).map(|_| account.open(true));
    for (servers, _) in futures::future::join_all(opening).await {
        assert_eq!(servers, Err(NoTools));
    }
    let starts = hubs.starts.lock().unwrap()[before..].to_vec();
    assert!(starts.len() > 40, "{starts:?}");
    for pair in starts.windows(2) {
        let pause = pair[1] - pair[0];
        assert!(pause >= seconds(2) && pause < seconds(3), "{pause:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn once_nobody_waits_any_more_it_is_started_less_and_less_often_again() {
    let (account, hubs) = account().await;
    tokio::time::sleep(seconds(300)).await;
    // Closed before it had its tools.
    let opening = tokio::time::timeout(seconds(5), account.open(true));
    assert!(opening.await.is_err());
    assert!(!account.bridge.is_waited_for());
    tokio::time::sleep(seconds(100)).await;
    let starts = hubs.starts();
    let since = starts.iter().position(|start| *start == 300).unwrap();
    assert_eq!(starts[since..], [300, 302, 304, 306, 310, 318, 334, 366]);
}

#[tokio::test(start_paused = true)]
async fn it_ends_at_once_with_its_linux_though_a_session_waits() {
    let (account, hubs) = account().await;
    tokio::time::sleep(seconds(300)).await;
    let mut opening = Box::pin(account.open(true));
    let waited = tokio::time::timeout(seconds(5), &mut opening).await;
    assert!(waited.is_err() && account.bridge.is_waited_for());
    hubs.stop().await;
    let starts = hubs.starts();
    // The session ends with its Linux too; were it to go on, nothing would come up for it.
    assert_eq!(opening.await.0, Err(NoTools));
    assert!(!account.bridge.is_waited_for());
    assert_eq!(hubs.starts(), starts);
}
