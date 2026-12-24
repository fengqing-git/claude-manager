//! How a session ends: its windows close at once, the stream says goodbye, and the account's
//! status says how it went. An app that is over in Linux is waited for there; what was asked of
//! it too late for Linux is for the next session, which opens as soon as this one is over.

use std::time::Duration;

use cm_proto::{ApiError, ErrorCode};
use tokio::sync::mpsc;

use super::{CLOSE_WAIT, Command, End, QUIT_WAIT, SHUTDOWN_WAIT, Session};
use crate::desktop::engine::Wanted;
use crate::desktop::native;
use crate::desktop::status::{DesktopStatus, Phase};
use crate::desktop::transport::{Arrival, Reader};

/// How long Linux may take to end what an app that is over left running, the app itself
/// included when it only had no window any more.
const LEAVE_WAIT: Duration = Duration::from_secs(12);

impl Session {
    pub(super) async fn finish(
        mut self,
        end: End,
        reader: &mut Reader,
        commands: &mut mpsc::Receiver<Command>,
    ) {
        self.cancel_uploads(None);
        let outbox = self.outbox.take();
        if matches!(end, End::Shutdown) {
            // The app is on its way out: its windows and statuses go with it.
            self.engine.report();
            if let Some(outbox) = outbox {
                outbox.close(SHUTDOWN_WAIT).await;
            }
            return;
        }
        // From here on the account opens a new session only once this one is over.
        self.sessions().ending(self.key(), self.number);
        for (_, shown) in std::mem::take(&mut self.windows) {
            native::destroy(&shown.window);
        }
        self.channels.clear();
        let mut wanted = Wanted::default();
        if matches!(end, End::Leaving) {
            // The stream stays open meanwhile: closing it would cut Linux short.
            wanted = leave(reader, self.engine.take_wanted()).await;
        }
        if let Some(outbox) = outbox {
            outbox.close(CLOSE_WAIT).await;
        }
        if matches!(end, End::Quit) {
            let ended = async {
                loop {
                    if matches!(reader.next().await, Arrival::Exit(_) | Arrival::Failed(_)) {
                        break;
                    }
                }
            };
            if tokio::time::timeout(QUIT_WAIT, ended).await.is_err() {
                tracing::info!(instance = %self.instance, "Linux did not end the desktop session in time");
            }
        }
        self.engine.report();
        // Asked for just before the session took no more commands.
        while let Ok(command) = commands.try_recv() {
            wanted.is_asked |= matches!(command, Command::Open);
        }
        let status = match end {
            End::Failed(error) => DesktopStatus::failed(self.key(), error),
            _ => DesktopStatus::new(self.key(), Phase::Closed),
        };
        let session = (self.key(), self.number);
        self.sessions()
            .over(&self.app, &self.link, session, status, wanted);
    }
}

/// Where a session's arrivals come from.
trait Arrivals {
    fn next(&mut self) -> impl Future<Output = Arrival> + Send;
}

impl Arrivals for Reader {
    fn next(&mut self) -> impl Future<Output = Arrival> + Send {
        Reader::next(self)
    }
}

/// Waits up to [`LEAVE_WAIT`] for Linux to end what the app left, and says what the next session
/// is for: `wanted`, and what still came for the app; nothing once the stream failed.
async fn leave(reader: &mut impl Arrivals, mut wanted: Wanted) -> Wanted {
    let left = tokio::time::timeout(LEAVE_WAIT, wait_to_leave(reader, &mut wanted)).await;
    if matches!(left, Ok(false)) {
        wanted = Wanted::default();
    }
    wanted
}

/// Waits for Linux to end the session; `wanted` takes what still comes for the app. False when
/// the stream failed, as when the account stops: nothing opens it again then.
async fn wait_to_leave(reader: &mut impl Arrivals, wanted: &mut Wanted) -> bool {
    loop {
        if let Some(has_left) = heard_while_leaving(reader.next().await, wanted) {
            return has_left;
        }
    }
}

fn heard_while_leaving(arrival: Arrival, wanted: &mut Wanted) -> Option<bool> {
    match arrival {
        Arrival::OpenUri(url) => wanted.add(url, false),
        Arrival::GuestUri(url) => wanted.add(url, true),
        Arrival::Exit(_) => return Some(true),
        Arrival::Failed(_) => return Some(false),
        Arrival::Progress(_) | Arrival::Installing(_) | Arrival::Ready | Arrival::Bytes(_) => {}
    }
    None
}

/// Linux stopped reading what the session sends.
pub(super) fn stalled() -> End {
    End::Failed(ApiError::new(
        ErrorCode::Disconnected,
        "Claude Desktop's display in Linux stopped reading",
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use bytes::Bytes;
    use tokio::time::{Instant, timeout};

    use super::*;
    use crate::desktop::sessions::CLOSE_LIMIT;

    /// What Linux says once the app is over, each so many seconds after the last, and then
    /// nothing more.
    struct Linux(VecDeque<(u64, Arrival)>);

    impl Linux {
        fn says(arrivals: impl IntoIterator<Item = (u64, Arrival)>) -> Self {
            Self(arrivals.into_iter().collect())
        }
    }

    impl Arrivals for Linux {
        async fn next(&mut self) -> Arrival {
            let Some((seconds, arrival)) = self.0.pop_front() else {
                return std::future::pending().await;
            };
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            arrival
        }
    }

    fn link() -> Arrival {
        Arrival::OpenUri("https://example.com/a".to_owned())
    }

    fn frame() -> Arrival {
        Arrival::Bytes(Bytes::from_static(b"a frame"))
    }

    #[tokio::test(start_paused = true)]
    async fn what_an_app_left_is_waited_for_until_linux_ended_it() {
        let mut linux = Linux::says([(3, frame()), (3, link()), (3, Arrival::Exit(None))]);
        let started = Instant::now();
        let wanted = leave(&mut linux, Wanted::default()).await;
        assert_eq!(started.elapsed(), Duration::from_secs(9));
        assert_eq!(wanted.links.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn linux_that_never_ends_the_app_is_not_waited_for_for_ever() {
        let silent = Linux::says([]);
        let busy = Linux::says((0..600).map(|_| (1, frame())));
        // Whoever closes the app meanwhile waits for this, and for the stream to close.
        let limit = CLOSE_LIMIT - CLOSE_WAIT;
        for mut linux in [silent, busy] {
            let wanted = timeout(limit, leave(&mut linux, Wanted::asked())).await;
            assert!(wanted.expect("in time").is_asked, "it opens again");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_account_that_stops_opens_nothing_again() {
        let stopped = ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running");
        let mut linux = Linux::says([(1, link()), (1, Arrival::Failed(stopped))]);
        assert!(leave(&mut linux, Wanted::asked()).await.is_nothing());
    }

    #[test]
    fn links_that_come_as_the_app_leaves_are_for_the_next_session() {
        let mut wanted = Wanted::default();
        let page = "https://example.com/a".to_owned();
        for arrival in [
            Arrival::OpenUri(page.clone()),
            Arrival::Bytes(Bytes::from_static(b"the last frame")),
        ] {
            assert_eq!(heard_while_leaving(arrival, &mut wanted), None);
        }
        assert_eq!(
            heard_while_leaving(Arrival::Exit(None), &mut wanted),
            Some(true)
        );
        assert!(wanted.is_persons());
        assert_eq!(wanted.links.len(), 1);
        assert_eq!(wanted.links[0].url, page);

        // What a program in Linux asked for does not count as the person's.
        let mut wanted = Wanted::default();
        heard_while_leaving(Arrival::GuestUri(page), &mut wanted);
        assert!(!wanted.is_persons() && !wanted.is_nothing());
    }
}
