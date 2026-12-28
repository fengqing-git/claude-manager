//! Connecting the local terminal or pipes to a session.

use std::io::{self, Read, Write};

use crate::signals::{SignalKind, signal};
use bytes::Bytes;
use cm_client::{Session, SessionControl, SessionEvent};
use cm_proto::{ApiError, Notice, Signal};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

use crate::app::Failure;
use crate::clipboard::ClipboardWriter;
use crate::i18n::Texts;
use crate::labels;
use crate::terminal::{BootSpinner, RawMode};

mod image;
mod input;
mod screen;
pub(crate) mod tunnel;

const READ_CHUNK: usize = 16 * 1024;
const INTERRUPTED: i32 = 130;

/// Waits for the session to be ready (showing boot progress), then relays until it ends.
/// Returns the program's exit status in the shell convention.
pub(crate) async fn run(
    texts: Texts,
    mut session: Session,
    name: &str,
    use_tty: bool,
    paste_images: bool,
) -> Result<i32, Failure> {
    let mut interrupt = signal(SignalKind::Interrupt).map_err(io_failure)?;
    let spinner = BootSpinner::new(texts, name);
    loop {
        tokio::select! {
            event = session.next_event() => match event {
                Some(SessionEvent::Progress(phase)) => spinner.phase(phase),
                Some(SessionEvent::Ready) => break,
                Some(SessionEvent::Notice(notice)) => print_notice(texts, &notice, false),
                Some(SessionEvent::Exit(status)) => return Ok(status.shell_code()),
                Some(SessionEvent::Failed(error)) => return Err(error.into()),
                Some(
                    SessionEvent::Stdout(_) | SessionEvent::Stderr(_) | SessionEvent::Clipboard(_) | SessionEvent::ImagePasted { .. },
                ) => {}
                None => return Err(ApiError::disconnected().into()),
            },
            _ = interrupt.recv() => {
                spinner.finish();
                let _ = session.control().close().await;
                eprintln!("{}", texts.format("attach.detached", &[("name", &name)]));
                return Err(Failure::Exit(INTERRUPTED));
            }
        }
    }
    spinner.finish();
    if use_tty {
        with_terminal(texts, session, paste_images).await
    } else {
        with_pipes(texts, session, interrupt).await
    }
}

/// Raw mode: every key, including Ctrl-C and Ctrl-Z, goes to the session as input.
async fn with_terminal(
    texts: Texts,
    mut session: Session,
    paste_images: bool,
) -> Result<i32, Failure> {
    let control = session.control();
    let raw = RawMode::enable().map_err(io_failure)?;
    let mut resized = signal(SignalKind::Resize).map_err(io_failure)?;
    let mut continued = signal(SignalKind::Continue).map_err(io_failure)?;
    let mut terminated = signal(SignalKind::Terminate).map_err(io_failure)?;
    let mut hung_up = signal(SignalKind::Hangup).map_err(io_failure)?;
    let mut outgoing = Outgoing::start(
        control.clone(),
        read_raw_stdin(),
        false,
        paste_images,
        texts,
    );
    outgoing.resize();
    let mut stdout = tokio::io::stdout();
    let mut clipboard = ClipboardWriter::new();
    let mut modes = screen::ScreenModes::default();
    let outcome = loop {
        tokio::select! {
            event = session.next_event() => match event {
                Some(SessionEvent::Stdout(bytes)) => {
                    modes.observe(&bytes);
                    if stdout.write_all(&bytes).await.is_err() || stdout.flush().await.is_err() {
                        let _ = control.close().await;
                        break Err(Failure::Exit(crate::app::MANAGER_ERROR));
                    }
                }
                Some(SessionEvent::Stderr(bytes)) => write_stderr(&bytes),
                Some(SessionEvent::Clipboard(text)) => clipboard.write(text),
                Some(SessionEvent::Notice(notice)) => print_notice(texts, &notice, true),
                Some(SessionEvent::Exit(status)) => break Ok(status.shell_code()),
                Some(SessionEvent::Failed(error)) => break Err(error.into()),
                Some(SessionEvent::ImagePasted { id, error }) => {
                    outgoing.image_replies.finish(id, error);
                }
                Some(SessionEvent::Progress(_) | SessionEvent::Ready) => {}
                None => break Err(ApiError::disconnected().into()),
            },
            error = &mut outgoing.failed => {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(5), control.close()).await;
                break Err(Failure::Message(texts.get(error.unwrap_or(image::Error::Connection).key()).to_owned()));
            },
            _ = resized.recv() => outgoing.resize(),
            _ = continued.recv() => {
                let _ = raw.reapply();
                outgoing.resize();
            }
            _ = terminated.recv() => {
                let _ = control.close().await;
                break Err(Failure::Exit(128 + 15));
            }
            _ = hung_up.recv() => {
                let _ = control.close().await;
                break Err(Failure::Exit(128 + 1));
            }
        }
    };
    let restore = modes.restore();
    if !restore.is_empty() {
        let _ = stdout.write_all(restore.as_bytes()).await;
        let _ = stdout.flush().await;
    }
    drop(raw);
    outcome
}

/// Without a terminal: input until end of file, separate output streams, and Ctrl-C and
/// friends forwarded as signals.
async fn with_pipes(
    texts: Texts,
    mut session: Session,
    mut interrupt: crate::signals::SignalStream,
) -> Result<i32, Failure> {
    let control = session.control();
    let mut terminated = signal(SignalKind::Terminate).map_err(io_failure)?;
    let mut hung_up = signal(SignalKind::Hangup).map_err(io_failure)?;
    let outgoing = Outgoing::start(control.clone(), read_stdin(), true, false, texts);
    let mut stdout = tokio::io::stdout();
    loop {
        tokio::select! {
            event = session.next_event() => match event {
                Some(SessionEvent::Stdout(bytes)) => {
                    if stdout.write_all(&bytes).await.is_err() || stdout.flush().await.is_err() {
                        // Whoever read our output has gone away, as with a broken pipe.
                        let _ = control.close().await;
                        return Err(Failure::Exit(128 + 13));
                    }
                }
                Some(SessionEvent::Stderr(bytes)) => write_stderr(&bytes),
                Some(SessionEvent::Notice(notice)) => print_notice(texts, &notice, false),
                Some(SessionEvent::Exit(status)) => return Ok(status.shell_code()),
                Some(SessionEvent::Failed(error)) => return Err(error.into()),
                // Copies come only with a terminal.
                Some(
                    SessionEvent::Progress(_) | SessionEvent::Ready | SessionEvent::Clipboard(_) | SessionEvent::ImagePasted { .. },
                ) => {}
                None => return Err(ApiError::disconnected().into()),
            },
            _ = interrupt.recv() => outgoing.signal(Signal::Int),
            _ = terminated.recv() => outgoing.signal(Signal::Term),
            _ = hung_up.recv() => outgoing.signal(Signal::Hup),
        }
    }
}

enum Request {
    Resize,
    Signal(Signal),
}

/// Sends stdin, resizes and signals in order on a task of its own. The relay loop only queues
/// them, so it keeps taking output however slowly the session accepts input; otherwise a
/// program echoing a large input back could leave both directions waiting on each other.
struct Outgoing {
    requests: mpsc::UnboundedSender<Request>,
    task: tokio::task::JoinHandle<()>,
    image_replies: image::Replies,
    failed: tokio::sync::oneshot::Receiver<image::Error>,
}

impl Outgoing {
    fn start(
        control: SessionControl,
        input: mpsc::Receiver<Bytes>,
        send_eof: bool,
        paste_images: bool,
        texts: Texts,
    ) -> Self {
        let (requests, queued) = mpsc::unbounded_channel();
        let images = paste_images.then(image::Images::default);
        let image_replies = images
            .as_ref()
            .map(|images| images.replies.clone())
            .unwrap_or_default();
        let (failure, failed) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            if let Err(error) = send_outgoing(control, input, queued, send_eof, images, texts).await
            {
                let _ = failure.send(error);
            }
        });
        Self {
            requests,
            task,
            image_replies,
            failed,
        }
    }

    fn resize(&self) {
        let _ = self.requests.send(Request::Resize);
    }

    fn signal(&self, signal: Signal) {
        let _ = self.requests.send(Request::Signal(signal));
    }
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn send_outgoing(
    control: SessionControl,
    mut input: mpsc::Receiver<Bytes>,
    mut requests: mpsc::UnboundedReceiver<Request>,
    send_eof: bool,
    mut images: Option<image::Images>,
    texts: Texts,
) -> Result<(), image::Error> {
    let mut is_input_open = true;
    loop {
        let escape_deadline = images.as_ref().and_then(image::Images::escape_deadline);
        tokio::select! {
            () = wait_for_escape(escape_deadline), if escape_deadline.is_some() => {
                if let Some(images) = &mut images {
                    images.flush(&control).await?;
                }
            },
            chunk = input.recv(), if is_input_open => match chunk {
                Some(bytes) => {
                    if let Some(images) = &mut images {
                        images.send(bytes, &control, image::capture, |warning| {
                            write_stderr(format!("\r\n{}\r\n", texts.get(warning.key())).as_bytes());
                        }).await?;
                    } else {
                        let _ = control.send_input(bytes).await;
                    }
                }
                None => {
                    is_input_open = false;
                    if let Some(images) = &mut images {
                        images.flush(&control).await?;
                    }
                    if send_eof {
                        let _ = control.eof().await;
                    }
                }
            },
            request = requests.recv() => match request {
                Some(Request::Resize) => sync_size(&control).await,
                Some(Request::Signal(signal)) => {
                    let _ = control.signal(signal).await;
                }
                None => return Ok(()),
            },
        }
    }
}

async fn wait_for_escape(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

async fn sync_size(control: &SessionControl) {
    let size = crossterm::terminal::size().ok();
    if let Some((cols, rows)) = size.filter(|&(cols, rows)| cols > 0 && rows > 0) {
        let _ = control.resize(cols, rows).await;
    }
}

/// Keys for a raw terminal; only a console needs a reader of its own.
fn read_raw_stdin() -> mpsc::Receiver<Bytes> {
    #[cfg(windows)]
    if let Some(mut console) = crate::terminal::ConsoleInput::open() {
        let (sender, receiver) = mpsc::channel(16);
        let spawned = std::thread::Builder::new()
            .name("cm-stdin".to_owned())
            .spawn(move || {
                while let Ok(bytes) = console.read() {
                    if sender.blocking_send(Bytes::from(bytes)).is_err() {
                        break;
                    }
                }
            });
        return if spawned.is_ok() {
            receiver
        } else {
            mpsc::channel(1).1
        };
    }
    read_stdin()
}

/// Reads stdin on its own thread; the channel closes at end of input.
fn read_stdin() -> mpsc::Receiver<Bytes> {
    let (sender, receiver) = mpsc::channel(16);
    let spawned = std::thread::Builder::new()
        .name("cm-stdin".to_owned())
        .spawn(move || {
            let mut stdin = io::stdin();
            let mut buffer = vec![0; READ_CHUNK];
            loop {
                match stdin.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(len) => {
                        if sender
                            .blocking_send(Bytes::copy_from_slice(&buffer[..len]))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        });
    if spawned.is_err() {
        // Without a reader the session simply sees no input.
        return mpsc::channel(1).1;
    }
    receiver
}

fn write_stderr(bytes: &[u8]) {
    let mut stderr = io::stderr();
    let _ = stderr.write_all(bytes).and_then(|()| stderr.flush());
}

/// In raw mode the terminal does not turn `\n` into a new line by itself.
fn print_notice(texts: Texts, notice: &Notice, is_raw: bool) {
    let Some(text) = labels::notice(texts, notice) else {
        return;
    };
    if is_raw {
        write_stderr(format!("\r\n{text}\r\n").as_bytes());
    } else {
        eprintln!("{text}");
    }
}

fn io_failure(error: io::Error) -> Failure {
    Failure::Api(ApiError::internal(error.to_string()))
}
