//! Once Claude Desktop runs: its bytes both ways, unread and unchanged. Linux's output goes at
//! the client's pace. The client's frames are always read, so `close` ends the session at once
//! even when Linux takes no input; what Linux has not taken yet waits in a bounded queue, and
//! Linux taking none of it for [`WRITE_LIMIT`] ends the stream. What the display program
//! writes on stderr is its own diagnostics: a little of it goes to the log, never its stdout.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use cm_proto::{ExitStatus, Frame, FrameError, StreamCommand, StreamEvent};
use futures::{SinkExt, Stream, StreamExt};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::Sink;
use super::sessions::Link;
use crate::runtime::{SessionInput, SessionOutput};
use crate::streams::send;

/// The most bytes of Linux's output in one frame.
const CHUNK: usize = 32 * 1024;
/// Client input Linux has not taken yet; more means Linux stopped reading. The largest message
/// the client sends, a clipboard text, is 2 MiB.
const MAX_PENDING_BYTES: usize = 8 * 1024 * 1024;
/// How long Linux may take none of the input waiting for it.
pub(super) const WRITE_LIMIT: Duration = Duration::from_secs(30);
/// Diagnostics logged per session, and the most characters of each.
const MAX_LOGGED_LINES: u32 = 200;
const MAX_LOGGED_CHARS: usize = 200;

/// Why the relay ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Ended {
    ClientLeft,
    /// Claude Desktop's session ended by itself.
    Exited(ExitStatus),
    /// Linux stopped taking the client's input.
    GuestStuck,
}

/// Client input on its way to Linux, in order; end of input comes after the data before it.
pub(super) struct Pending {
    queue: VecDeque<SessionInput>,
    bytes: usize,
    /// Until the client says its input ended.
    is_accepting: bool,
    /// Since when Linux has taken nothing of what waits.
    waiting_since: Instant,
}

impl Pending {
    /// What the client sent before Claude Desktop ran goes first.
    pub(super) fn new(early: Vec<Bytes>, is_eof: bool) -> Self {
        let mut pending = Self {
            queue: VecDeque::new(),
            bytes: 0,
            is_accepting: true,
            waiting_since: Instant::now(),
        };
        for bytes in early {
            pending.push_data(bytes);
        }
        if is_eof {
            pending.end();
        }
        pending
    }

    fn push(&mut self, input: SessionInput) {
        if self.queue.is_empty() {
            self.waiting_since = Instant::now();
        }
        self.queue.push_back(input);
    }

    /// False once more waits than Linux would plausibly take.
    fn push_data(&mut self, bytes: Bytes) -> bool {
        if !self.is_accepting {
            return true;
        }
        self.bytes += bytes.len();
        self.push(SessionInput::Data(bytes));
        self.bytes <= MAX_PENDING_BYTES
    }

    fn end(&mut self) {
        if self.is_accepting {
            self.is_accepting = false;
            self.push(SessionInput::Eof);
        }
    }

    fn pop(&mut self) -> Option<SessionInput> {
        let input = self.queue.pop_front()?;
        if let SessionInput::Data(bytes) = &input {
            self.bytes -= bytes.len();
        }
        self.waiting_since = Instant::now();
        Some(input)
    }
}

/// The client's frames, read all the time, and their bytes to Linux as it takes them. After
/// `eof` Linux sees the end of input; `close`, `detach` or a lost connection is leaving.
pub(super) async fn to_linux<S>(
    frames: &mut S,
    input: &mpsc::Sender<SessionInput>,
    mut pending: Pending,
    sent: &AtomicU64,
    limit: Duration,
) -> Ended
where
    S: Stream<Item = Result<Frame, FrameError>> + Unpin,
{
    // Until Linux's end of the session is gone; the output side reports how it ended.
    let mut is_taking = true;
    loop {
        let is_waiting = is_taking && !pending.queue.is_empty();
        let deadline = pending.waiting_since + limit;
        tokio::select! {
            biased;
            permit = input.reserve(), if is_waiting => match permit {
                Ok(permit) => {
                    if let Some(next) = pending.pop() {
                        if let SessionInput::Data(bytes) = &next {
                            sent.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                        }
                        permit.send(next);
                    }
                }
                Err(_) => {
                    is_taking = false;
                    pending.queue.clear();
                    pending.bytes = 0;
                }
            },
            frame = frames.next() => match frame {
                Some(Ok(Frame::Data(bytes))) => {
                    if is_taking && !pending.push_data(bytes) {
                        return Ended::GuestStuck;
                    }
                }
                Some(Ok(Frame::Control(json))) => {
                    match serde_json::from_slice::<StreamCommand>(&json) {
                        Ok(StreamCommand::Eof {}) => pending.end(),
                        Ok(StreamCommand::Close {} | StreamCommand::Detach {}) => {
                            return Ended::ClientLeft;
                        }
                        // Terminal commands mean nothing to Claude Desktop.
                        Ok(_) | Err(_) => {}
                    }
                }
                Some(Ok(Frame::Stderr(_)) | Err(_)) | None => return Ended::ClientLeft,
            },
            () = tokio::time::sleep_until(deadline), if is_waiting => return Ended::GuestStuck,
        }
    }
}

/// The links for the client: sign-in returns the stream's gate let through, or web pages for
/// Google Chrome.
pub(super) struct Links {
    pub(super) receiver: Option<mpsc::Receiver<Link>>,
}

impl Links {
    async fn next(&mut self) -> Option<Link> {
        match &mut self.receiver {
            Some(receiver) => receiver.recv().await,
            None => std::future::pending().await,
        }
    }
}

/// Linux's bytes, to the client, in frames of at most [`CHUNK`], and the links between them.
/// Links are few and go first, so a window that keeps drawing never holds one back.
pub(super) async fn from_linux(
    output: &mut tokio::sync::mpsc::Receiver<SessionOutput>,
    sink: &mut Sink,
    diagnostics: &mut Diagnostics,
    received: &AtomicU64,
    links: &mut Links,
) -> Ended {
    loop {
        let next = tokio::select! {
            biased;
            link = links.next() => {
                match link {
                    Some(link) => {
                        let event = StreamEvent::DesktopOpenUri {
                            url: link.url,
                            from_guest: link.from_guest,
                        };
                        if send(sink, &event).await.is_err() {
                            return Ended::ClientLeft;
                        }
                    }
                    None => links.receiver = None,
                }
                continue;
            }
            next = output.recv() => next,
        };
        match next {
            Some(SessionOutput::Stdout(mut bytes)) => {
                received.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                while !bytes.is_empty() {
                    let chunk = bytes.split_to(bytes.len().min(CHUNK));
                    if sink.send(Frame::Data(chunk)).await.is_err() {
                        return Ended::ClientLeft;
                    }
                }
            }
            Some(SessionOutput::Stderr(bytes)) => diagnostics.push(&bytes),
            // Without a terminal there is nothing to copy from.
            Some(SessionOutput::Clipboard(_)) => {}
            Some(SessionOutput::Exit(status)) => {
                diagnostics.finish();
                return Ended::Exited(status);
            }
            None => return Ended::Exited(ExitStatus::Code(255)),
        }
    }
}

/// The display program's stderr as a bounded number of short, clean log lines.
pub(super) struct Diagnostics {
    instance: cm_model::InstanceId,
    partial: Vec<u8>,
    logged: u32,
    dropped: u64,
}

impl Diagnostics {
    pub(super) fn new(instance: cm_model::InstanceId) -> Self {
        Self {
            instance,
            partial: Vec::new(),
            logged: 0,
            dropped: 0,
        }
    }

    fn push(&mut self, bytes: &Bytes) {
        for byte in bytes.iter() {
            if *byte == b'\n' {
                let line = std::mem::take(&mut self.partial);
                self.line(&line);
            } else if self.partial.len() < MAX_LOGGED_CHARS * 4 {
                self.partial.push(*byte);
            }
        }
    }

    fn finish(&mut self) {
        let line = std::mem::take(&mut self.partial);
        if !line.is_empty() {
            self.line(&line);
        }
        if self.dropped > 0 {
            tracing::debug!(instance = %self.instance, lines = self.dropped, "more lines from Claude Desktop's display program were not logged");
        }
    }

    fn line(&mut self, bytes: &[u8]) {
        if self.logged >= MAX_LOGGED_LINES {
            self.dropped += 1;
            return;
        }
        let text: String = String::from_utf8_lossy(bytes)
            .chars()
            .map(|character| {
                if character.is_control() {
                    ' '
                } else {
                    character
                }
            })
            .take(MAX_LOGGED_CHARS)
            .collect();
        if text.trim().is_empty() {
            return;
        }
        self.logged += 1;
        tracing::debug!(instance = %self.instance, line = %text, "Claude Desktop's display program");
    }
}

#[cfg(test)]
mod tests {
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

    use super::*;

    type ClientFrame = Result<Frame, FrameError>;

    fn control(command: &StreamCommand) -> ClientFrame {
        Ok(Frame::control(command).unwrap())
    }

    fn data(bytes: &'static [u8]) -> ClientFrame {
        Ok(Frame::Data(Bytes::from_static(bytes)))
    }

    /// The client's frames so far, and its end of them.
    fn client(
        frames: Vec<ClientFrame>,
    ) -> (UnboundedSender<ClientFrame>, UnboundedReceiver<ClientFrame>) {
        let (sender, receiver) = unbounded();
        for frame in frames {
            sender.unbounded_send(frame).unwrap();
        }
        (sender, receiver)
    }

    #[tokio::test(start_paused = true)]
    async fn close_ends_the_session_at_once_while_linux_takes_no_input() {
        // Linux holds its end and never reads.
        let (input, _linux) = mpsc::channel(1);
        let (_client, mut frames) = client(vec![
            data(b"one"),
            data(b"two"),
            data(b"three"),
            control(&StreamCommand::Close {}),
        ]);
        let started = Instant::now();
        let ended = to_linux(
            &mut frames,
            &input,
            Pending::new(Vec::new(), false),
            &AtomicU64::new(0),
            WRITE_LIMIT,
        )
        .await;
        assert_eq!(ended, Ended::ClientLeft);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn linux_taking_nothing_for_the_limit_ends_the_stream() {
        let (input, _linux) = mpsc::channel(1);
        // The client stays connected and sends nothing more.
        let (_client, mut frames) = client(vec![data(b"one"), data(b"two")]);
        let started = Instant::now();
        let ended = to_linux(
            &mut frames,
            &input,
            Pending::new(vec![Bytes::from_static(b"early")], false),
            &AtomicU64::new(0),
            WRITE_LIMIT,
        )
        .await;
        assert_eq!(ended, Ended::GuestStuck);
        let waited = started.elapsed();
        assert!(
            waited >= WRITE_LIMIT && waited < WRITE_LIMIT * 2,
            "{waited:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn more_waiting_input_than_linux_would_take_ends_the_stream() {
        static MIB: [u8; 1024 * 1024] = [7; 1024 * 1024];
        let (input, _linux) = mpsc::channel(1);
        let frames = (0..10).map(|_| data(&MIB)).collect();
        let (_client, mut frames) = client(frames);
        let ended = to_linux(
            &mut frames,
            &input,
            Pending::new(Vec::new(), false),
            &AtomicU64::new(0),
            WRITE_LIMIT,
        )
        .await;
        assert_eq!(ended, Ended::GuestStuck);
    }

    #[tokio::test(start_paused = true)]
    async fn input_reaches_linux_in_order_with_its_end_last() {
        let (input, mut linux) = mpsc::channel(1);
        let (client_end, mut frames) = client(vec![
            data(b"two"),
            control(&StreamCommand::Eof {}),
            data(b"after the end"),
        ]);
        let sent = AtomicU64::new(0);
        let relay = to_linux(
            &mut frames,
            &input,
            Pending::new(vec![Bytes::from_static(b"one")], false),
            &sent,
            WRITE_LIMIT,
        );
        let reader = async {
            let mut seen = Vec::new();
            while let Some(next) = linux.recv().await {
                let is_end = matches!(next, SessionInput::Eof);
                seen.push(match next {
                    SessionInput::Data(bytes) => String::from_utf8(bytes.to_vec()).unwrap(),
                    SessionInput::Eof => "eof".to_owned(),
                    _ => "other".to_owned(),
                });
                if is_end {
                    break;
                }
            }
            // Linux's end of the session goes away.
            drop(linux);
            seen
        };
        let closing = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            client_end
                .unbounded_send(control(&StreamCommand::Close {}))
                .unwrap();
        };
        let (ended, seen, ()) = tokio::join!(relay, reader, closing);
        assert_eq!(seen, ["one", "two", "eof"]);
        assert_eq!(ended, Ended::ClientLeft);
        assert_eq!(sent.load(Ordering::Relaxed), 6);
    }
}
