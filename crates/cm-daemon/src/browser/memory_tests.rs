use std::time::Duration;

use cm_proto::{ErrorCode, NoticeCode};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::browser::memory_guard::{Role, Sample};
use crate::browser::memory_watch::{self, Processes, Reports};

const GIB: u64 = 1 << 30;

/// A browser whose processes always measure the same.
struct Steady(Vec<Sample>);

impl Processes for Steady {
    fn sample(&mut self) -> std::io::Result<Vec<Sample>> {
        Ok(self.0.clone())
    }

    fn kill_renderer(&mut self, _pid: u32) -> std::io::Result<bool> {
        Ok(true)
    }
}

struct WatchedRuntime(Vec<Sample>);

struct WatchedSession {
    stop: CancellationToken,
    memory: Reports,
}

#[async_trait::async_trait]
impl Runtime for WatchedRuntime {
    async fn availability(&self) -> Result<(), BrowserUnavailableReason> {
        Ok(())
    }

    async fn launch(&self, launch: Launch) -> Result<Box<dyn Session>, runtime::LaunchFailure> {
        let stop = CancellationToken::new();
        let (reporter, memory) = memory_watch::reports();
        tokio::spawn(memory_watch::watch(
            launch.instance.id,
            10 * GIB,
            Steady(self.0.clone()),
            stop.clone(),
            reporter,
        ));
        Ok(Box::new(WatchedSession { stop, memory }))
    }
}

#[async_trait::async_trait]
impl Session for WatchedSession {
    async fn open(&mut self, _url: Url) -> Result<(), ApiError> {
        Ok(())
    }

    async fn close(&mut self) -> Result<(), ApiError> {
        self.stop.cancel();
        Ok(())
    }

    fn alive(&self) -> bool {
        !self.stop.is_cancelled()
    }

    fn closed_reason(&self) -> Option<ApiError> {
        self.memory.closed_reason()
    }

    fn take_memory_notices(&mut self) -> Option<tokio::sync::mpsc::Receiver<NoticeCode>> {
        self.memory.take_notices()
    }
}

fn fixture(samples: Vec<Sample>) -> Fixture {
    let mut fixture = Fixture::new();
    fixture.browsers.runtime = Arc::new(WatchedRuntime(samples));
    fixture
}

async fn next_notice(events: &mut tokio::sync::broadcast::Receiver<Event>) -> cm_proto::Notice {
    timeout(Duration::from_secs(5), async {
        loop {
            if let Event::Notice(notice) = events.recv().await.unwrap() {
                return notice;
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_browser_closed_for_memory_says_so_and_stops_being_busy() {
    let fixture = fixture(vec![
        Sample {
            pid: 1,
            role: Role::Main,
            bytes: GIB,
        },
        Sample {
            pid: 2,
            role: Role::Gpu,
            bytes: 10 * GIB,
        },
    ]);
    let id = fixture.instances[0].id;
    let mut events = fixture.browsers.events.subscribe();
    assert_eq!(fixture.open(0).await.state, BrowserState::Running);
    let notice = next_notice(&mut events).await;
    assert_eq!(notice.code, NoticeCode::BrowserMemoryClosed);
    assert_eq!(notice.instance, Some(id));

    fixture.browsers.refresh().await;
    let status = fixture.browsers.status(id).await;
    assert_eq!(status.state, BrowserState::Stopped);
    let error = status.error.unwrap();
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert_eq!(error.param("reason"), Some(memory_watch::CLOSED_REASON));
    assert!(!fixture.browsers.is_busy());

    // Opening it again starts afresh, and the reason goes away.
    let reopened = fixture.open(0).await;
    assert_eq!(reopened.state, BrowserState::Running);
    assert_eq!(reopened.error, None);
}

#[tokio::test]
async fn a_browser_near_its_limit_warns_and_keeps_running() {
    let fixture = fixture(vec![Sample {
        pid: 1,
        role: Role::Renderer,
        bytes: 9 * GIB,
    }]);
    let id = fixture.instances[0].id;
    let mut events = fixture.browsers.events.subscribe();
    fixture.open(0).await;
    let notice = next_notice(&mut events).await;
    assert_eq!(notice.code, NoticeCode::BrowserMemoryWarning);
    assert_eq!(notice.instance, Some(id));
    fixture.browsers.refresh().await;
    assert_eq!(
        fixture.browsers.status(id).await.state,
        BrowserState::Running
    );
    let status = fixture
        .browsers
        .close(id, super::CloseCause::Requested)
        .await
        .unwrap();
    assert_eq!((status.state, status.error), (BrowserState::Stopped, None));
}
