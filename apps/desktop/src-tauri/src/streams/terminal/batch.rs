//! Gathers a burst of terminal output into one message for the window.

use std::future::Future;
use std::time::Duration;

use cm_client::HeldEvent;
use futures::FutureExt;
use tokio::time::{Instant, timeout_at};

/// Most output in one message.
pub(super) const BATCH_LIMIT: usize = 256 * 1024;
/// How long a burst of output is gathered before it goes out.
pub(super) const BATCH_WINDOW: Duration = Duration::from_millis(4);

/// Where a terminal session's events come from.
pub(super) trait EventSource {
    /// The next event; `None` after the last one. Cancel-safe.
    fn next_event(&mut self) -> impl Future<Output = Option<HeldEvent>> + Send;
}

/// Output gathered into one message.
#[derive(Debug, PartialEq)]
pub(super) struct Batch {
    pub(super) output: Vec<u8>,
    /// The event that ended the batch: `Some(None)` when the stream ended.
    pub(super) then: Option<Option<HeldEvent>>,
}

/// Gathers the output after `first`. A lone chunk, like a keystroke's echo, goes out at once;
/// in a burst (more output already waiting, or right behind the previous message), output
/// is gathered for up to `BATCH_WINDOW` or `BATCH_LIMIT` bytes. Any other event ends the
/// batch, so it goes out after the output that came before it.
pub(super) async fn gather(source: &mut impl EventSource, first: &[u8], is_burst: bool) -> Batch {
    let mut output = first.to_vec();
    let mut deadline = is_burst.then(|| Instant::now() + BATCH_WINDOW);
    while output.len() < BATCH_LIMIT {
        let event = match deadline {
            None => match source.next_event().now_or_never() {
                Some(event) => event,
                None => break,
            },
            Some(deadline) => match timeout_at(deadline, source.next_event()).await {
                Ok(event) => event,
                Err(_elapsed) => break,
            },
        };
        match event {
            Some(HeldEvent::Stdout(bytes) | HeldEvent::Stderr(bytes)) => {
                output.extend_from_slice(&bytes);
                deadline.get_or_insert_with(|| Instant::now() + BATCH_WINDOW);
            }
            other => {
                return Batch {
                    output,
                    then: Some(other),
                };
            }
        }
    }
    Batch { output, then: None }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use cm_proto::TtySize;
    use tokio::sync::mpsc;

    use super::*;

    impl EventSource for mpsc::Receiver<HeldEvent> {
        fn next_event(&mut self) -> impl Future<Output = Option<HeldEvent>> + Send {
            self.recv()
        }
    }

    fn output(text: &str) -> HeldEvent {
        HeldEvent::Stdout(Bytes::copy_from_slice(text.as_bytes()))
    }

    #[tokio::test(start_paused = true)]
    async fn sends_a_lone_chunk_at_once() {
        let (_events, mut source) = mpsc::channel::<HeldEvent>(8);
        let started = Instant::now();
        let batch = gather(&mut source, b"echo", false).await;
        assert_eq!(batch.output, b"echo");
        assert_eq!(batch.then, None);
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn gathers_a_burst_for_the_window_then_sends_it() {
        let (events, mut source) = mpsc::channel(8);
        events.send(output("b")).await.unwrap();
        let late = events.clone();
        tokio::spawn(async move {
            tokio::time::sleep(BATCH_WINDOW / 2).await;
            late.send(output("c")).await.unwrap();
            tokio::time::sleep(BATCH_WINDOW).await;
            late.send(output("too late")).await.unwrap();
        });
        let started = Instant::now();
        let batch = gather(&mut source, b"a", false).await;
        assert_eq!(batch.output, b"abc");
        assert_eq!(batch.then, None);
        assert_eq!(started.elapsed(), BATCH_WINDOW);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_more_output_right_behind_the_previous_message() {
        let (events, mut source) = mpsc::channel(8);
        tokio::spawn(async move {
            tokio::time::sleep(BATCH_WINDOW / 4).await;
            events.send(output("b")).await.unwrap();
        });
        let batch = gather(&mut source, b"a", true).await;
        assert_eq!(batch.output, b"ab");
    }

    #[tokio::test(start_paused = true)]
    async fn sends_output_before_the_event_that_follows_it() {
        let (events, mut source) = mpsc::channel(8);
        events.send(output("b")).await.unwrap();
        events
            .send(HeldEvent::Exit(cm_proto::ExitStatus::Code(0)))
            .await
            .unwrap();
        let batch = gather(&mut source, b"a", false).await;
        assert_eq!(batch.output, b"ab");
        assert_eq!(
            batch.then,
            Some(Some(HeldEvent::Exit(cm_proto::ExitStatus::Code(0))))
        );

        drop(events);
        let batch = gather(&mut source, b"z", true).await;
        assert_eq!(batch.then, Some(None));
    }

    #[tokio::test(start_paused = true)]
    async fn a_copy_from_linux_follows_the_output_before_it() {
        let (events, mut source) = mpsc::channel(8);
        events.send(output("b")).await.unwrap();
        let copy = HeldEvent::Clipboard("npm test".into());
        events.send(copy.clone()).await.unwrap();
        events.send(output("c")).await.unwrap();
        let batch = gather(&mut source, b"a", false).await;
        assert_eq!(batch.output, b"ab");
        assert_eq!(batch.then, Some(Some(copy)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_replayed_size_change_waits_for_the_output_before_it() {
        let (events, mut source) = mpsc::channel(8);
        events.send(output("old screen")).await.unwrap();
        let resize = HeldEvent::Resize(TtySize { cols: 80, rows: 24 });
        events.send(resize.clone()).await.unwrap();
        events.send(output("new screen")).await.unwrap();
        let batch = gather(&mut source, b"> ", true).await;
        assert_eq!(batch.output, b"> old screen");
        assert_eq!(batch.then, Some(Some(resize)));
    }

    #[tokio::test(start_paused = true)]
    async fn stops_gathering_at_the_limit() {
        let (events, mut source) = mpsc::channel(8);
        let chunk = "x".repeat(BATCH_LIMIT / 2);
        for _ in 0..3 {
            events.send(output(&chunk)).await.unwrap();
        }
        let started = Instant::now();
        let batch = gather(&mut source, chunk.as_bytes(), false).await;
        assert_eq!(batch.output.len(), BATCH_LIMIT);
        assert_eq!(started.elapsed(), Duration::ZERO);
        assert!(source.try_recv().is_ok());
    }
}
