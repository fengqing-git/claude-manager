//! A program the bridge runs in Linux, as two byte queues: its stdin and its stdout. Its
//! stderr is drained, but only its bounded size reaches the debug log.

use bytes::Bytes;
use cm_instance::{SessionEvent, SessionHandle};
use futures::future::BoxFuture;
use futures::{Stream, StreamExt};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Chunks queued each way; a full queue holds the other side back.
const DEPTH: usize = 16;
/// Largest stderr size reported in the log per program.
const MAX_STDERR: usize = 2048;
/// The connection gives the final host response the same grace period.
const END_GRACE: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Debug)]
pub(crate) enum ToGuest {
    Data(Bytes),
    /// No more input; the program reads end of file.
    Eof,
}

#[derive(Debug)]
pub(crate) struct GuestPipe {
    pub(crate) input: mpsc::Sender<ToGuest>,
    /// Ends when the program's output ends or it exits. Dropping both ends closes the
    /// program's channel.
    pub(crate) output: mpsc::Receiver<Bytes>,
}

/// Starts programs in one account's Linux for the bridge.
pub(crate) trait Launcher: Send + Sync + 'static {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>>;

    /// A program whose stderr and exit status matter too, such as the `tar` of a transfer.
    fn spawn(&self, _argv: Vec<String>) -> BoxFuture<'static, Result<GuestProcess, String>> {
        Box::pin(async { Err("this Linux cannot run programs for transfers".to_owned()) })
    }
}

/// A program in Linux with everything it reports. Dropping `output`, or cancelling `close`,
/// ends it.
#[derive(Debug)]
pub(crate) struct GuestProcess {
    pub(crate) input: mpsc::Sender<ToGuest>,
    pub(crate) output: mpsc::Receiver<cm_ssh::ProcessEvent>,
    pub(crate) close: CancellationToken,
}

/// Carries `handle`'s input, output, stderr and exit through queues.
pub(crate) fn process_from_session(mut handle: SessionHandle) -> GuestProcess {
    let (input, mut inputs) = mpsc::channel::<ToGuest>(DEPTH);
    let (outputs, output) = mpsc::channel(DEPTH);
    let writer = handle.input().clone();
    let ended = CancellationToken::new();
    let writer_ended = ended.clone();
    let close = CancellationToken::new();
    let closing = close.clone();
    tokio::spawn(async move {
        loop {
            let message = tokio::select! {
                () = writer_ended.cancelled() => return,
                message = inputs.recv() => message,
            };
            let Some(ToGuest::Data(bytes)) = message else {
                let _ = writer.eof().await;
                return;
            };
            if tokio::select! {
                () = writer_ended.cancelled() => return,
                result = writer.write(bytes) => result.is_err(),
            } {
                return;
            }
        }
    });
    tokio::spawn(async move {
        let _ended = ended.drop_guard();
        loop {
            // Returning drops the session, which closes its channel in Linux.
            let event = tokio::select! {
                event = handle.recv() => event,
                () = outputs.closed() => return,
                () = closing.cancelled() => return,
            };
            let event = match event {
                Some(SessionEvent::Stdout(bytes)) => cm_ssh::ProcessEvent::Stdout(bytes),
                Some(SessionEvent::Stderr(bytes)) => cm_ssh::ProcessEvent::Stderr(bytes),
                Some(SessionEvent::Exit(status)) => cm_ssh::ProcessEvent::Exit(match status {
                    cm_instance::ExitStatus::Code(code) => cm_ssh::Exit::Code(code),
                    cm_instance::ExitStatus::Signal { name, .. } => cm_ssh::Exit::Signal(name),
                    cm_instance::ExitStatus::Lost => cm_ssh::Exit::Unknown,
                }),
                None => cm_ssh::ProcessEvent::Exit(cm_ssh::Exit::Unknown),
                Some(_) => continue,
            };
            let is_exit = matches!(event, cm_ssh::ProcessEvent::Exit(_));
            if outputs.send(event).await.is_err() || is_exit {
                return;
            }
        }
    });
    GuestProcess {
        input,
        output,
        close,
    }
}

/// Carries `handle`'s input and output through queues, each way on its own task.
pub(crate) fn from_session(handle: SessionHandle, label: &'static str) -> GuestPipe {
    let (input, mut inputs) = mpsc::channel(DEPTH);
    let (outputs, output) = mpsc::channel(DEPTH);
    let writer = handle.input().clone();
    let ended = CancellationToken::new();
    let writer_ended = ended.clone();
    tokio::spawn(async move {
        loop {
            let message = tokio::select! {
                () = writer_ended.cancelled() => return,
                message = inputs.recv() => message,
            };
            let Some(ToGuest::Data(bytes)) = message else {
                let _ = writer.eof().await;
                return;
            };
            if tokio::select! {
                () = writer_ended.cancelled() => return,
                result = writer.write(bytes) => result.is_err(),
            } {
                return;
            }
        }
    });
    let events = futures::stream::unfold(handle, |mut handle| async move {
        handle.recv().await.map(|event| (event, handle))
    });
    tokio::spawn(forward_output(events, outputs, ended, label));
    GuestPipe { input, output }
}

async fn forward_output(
    events: impl Stream<Item = SessionEvent>,
    outputs: mpsc::Sender<Bytes>,
    ended: CancellationToken,
    label: &'static str,
) {
    let _ended = ended.drop_guard();
    let mut events = std::pin::pin!(events);
    let mut outputs = Some(outputs);
    let mut deadline = None;
    let mut stderr = StderrSummary::default();
    loop {
        let closed = async {
            match outputs.as_ref() {
                Some(outputs) => outputs.closed().await,
                None => std::future::pending().await,
            }
        };
        let ending = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        let event = tokio::select! {
            event = events.next() => event,
            // Nobody reads the output any more: end the program now.
            () = closed => break,
            () = ending => break,
        };
        match event {
            Some(SessionEvent::Stdout(bytes)) => {
                let Some(outputs) = outputs.as_ref() else {
                    break;
                };
                if outputs.send(bytes).await.is_err() {
                    break;
                }
            }
            Some(SessionEvent::Eof) => {
                // End host stdin without closing SSH input before its final response.
                outputs = None;
                deadline.get_or_insert(tokio::time::Instant::now() + END_GRACE);
            }
            Some(SessionEvent::Stderr(bytes)) => {
                stderr.record(bytes.len(), MAX_STDERR);
            }
            Some(SessionEvent::Exit(status)) => {
                tracing::debug!(program = label, ?status, "MCP bridge program ended");
                break;
            }
            None => break,
            Some(_) => {}
        }
    }
    if stderr.bytes > 0 {
        tracing::debug!(
            program = label,
            stderr_bytes = stderr.bytes,
            truncated = stderr.truncated,
            "MCP bridge program wrote to stderr"
        );
    }
    // Dropping the stream closes the channel if the program still runs.
}

/// Stderr may contain tokens, arguments or an entire environment. Keep no content.
#[derive(Debug, Default)]
pub(crate) struct StderrSummary {
    pub(crate) bytes: usize,
    pub(crate) truncated: bool,
}

impl StderrSummary {
    pub(crate) fn record(&mut self, count: usize, limit: usize) {
        self.truncated |= count > limit.saturating_sub(self.bytes);
        self.bytes = self.bytes.saturating_add(count).min(limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stderr_statistics_are_bounded_without_keeping_any_contents() {
        let mut summary = StderrSummary::default();
        summary.record(100, 2048);
        assert_eq!(summary.bytes, 100);
        assert!(!summary.truncated);
        summary.record(usize::MAX, 2048);
        assert_eq!(summary.bytes, 2048);
        assert!(summary.truncated);
        summary.record(1, 2048);
        assert_eq!(summary.bytes, 2048);
    }

    fn events(receiver: mpsc::Receiver<SessionEvent>) -> impl Stream<Item = SessionEvent> {
        futures::stream::unfold(receiver, |mut receiver| async move {
            receiver.recv().await.map(|event| (event, receiver))
        })
    }

    #[tokio::test]
    async fn dropping_the_output_reader_closes_the_guest_channel() {
        let (sender, receiver) = mpsc::channel(DEPTH);
        let (outputs, output) = mpsc::channel(DEPTH);
        let ended = CancellationToken::new();
        let task = tokio::spawn(forward_output(
            events(receiver),
            outputs,
            ended.clone(),
            "test",
        ));
        drop(output);
        tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert!(ended.is_cancelled());
        assert!(sender.is_closed());
    }

    #[tokio::test]
    async fn output_eof_ends_host_input_before_exit_without_ending_guest_input() {
        let (sender, receiver) = mpsc::channel(DEPTH);
        let (outputs, mut output) = mpsc::channel(DEPTH);
        let ended = CancellationToken::new();
        let task = tokio::spawn(forward_output(
            events(receiver),
            outputs,
            ended.clone(),
            "test",
        ));
        sender
            .send(SessionEvent::Stdout(Bytes::from_static(b"request")))
            .await
            .unwrap();
        sender.send(SessionEvent::Eof).await.unwrap();
        assert_eq!(output.recv().await.unwrap(), b"request"[..]);
        assert_eq!(output.recv().await, None);
        assert!(
            !ended.is_cancelled(),
            "the guest must still receive the final host response"
        );
        sender
            .send(SessionEvent::Exit(cm_instance::ExitStatus::Code(0)))
            .await
            .unwrap();
        task.await.unwrap();
        assert!(ended.is_cancelled());
    }

    #[tokio::test(start_paused = true)]
    async fn output_eof_bounds_the_lifetime_of_a_guest_that_never_exits() {
        let (sender, receiver) = mpsc::channel(DEPTH);
        let (outputs, mut output) = mpsc::channel(DEPTH);
        let ended = CancellationToken::new();
        let task = tokio::spawn(forward_output(
            events(receiver),
            outputs,
            ended.clone(),
            "test",
        ));
        sender.send(SessionEvent::Eof).await.unwrap();
        assert_eq!(output.recv().await, None);
        assert!(!ended.is_cancelled());
        tokio::time::advance(END_GRACE).await;
        task.await.unwrap();
        assert!(ended.is_cancelled());
        assert!(sender.is_closed());
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// The far ends of a [`GuestPipe`]: what the program reads, and how it writes.
    pub(crate) struct Program {
        pub(crate) reads: mpsc::Receiver<ToGuest>,
        pub(crate) writes: mpsc::Sender<Bytes>,
    }

    pub(crate) fn pipe() -> (GuestPipe, Program) {
        let (input, reads) = mpsc::channel(DEPTH);
        let (writes, output) = mpsc::channel(DEPTH);
        (GuestPipe { input, output }, Program { reads, writes })
    }
}
