//! `desktop.open`: Claude Desktop in an account's Linux (docs/claude-desktop.md). Starts the
//! account and installs Claude Desktop when needed, reporting both, then carries the display
//! program's bytes both ways without reading them. One per account at a time: the app shows
//! the windows of the one that is open instead.

mod keyring;
mod relay;
mod sign_in;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use cm_instance::DesktopButtons;
use cm_model::{Instance, InstanceId};
use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{
    ApiError, DesktopAppOpened, DesktopInstallProgress, ErrorCode, Frame, FrameCodec,
    InstanceState, OpenDesktopApp, Response, StreamCommand, StreamEvent,
};
use futures::StreamExt;
use futures::stream::{SplitSink, SplitStream};
use tokio::sync::{mpsc, watch};
use tokio_util::codec::Framed;

pub(crate) use self::keyring::forget as forget_keyring;
pub(crate) use self::keyring::is_well_formed as is_keyring_password;
use self::relay::{Diagnostics, Ended, Pending, WRITE_LIMIT};
use self::sign_in::LinkGate;
use super::send;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::instance::InstanceHandle;
use crate::resolve;
use crate::runtime::{Account, SessionInput, SessionIo};

type Sink = SplitSink<Framed<IpcStream, FrameCodec>, Frame>;
type Frames = SplitStream<Framed<IpcStream, FrameCodec>>;

/// How long a client that stopped reading gets to take the stream's last message.
const LAST_WORD_LIMIT: Duration = Duration::from_secs(5);
/// What the client may send before Claude Desktop runs, passed on once it does.
const MAX_EARLY_BYTES: usize = 1024 * 1024;

/// `claude://` links waiting for one stream.
const LINK_QUEUE: usize = 8;

/// Where an open stream's links go, and what lets them through.
struct LinkSink {
    sender: mpsc::Sender<String>,
    gate: LinkGate,
}

type Links = Arc<Mutex<HashMap<InstanceId, LinkSink>>>;

/// The accounts whose Claude Desktop is open or opening, and where each one's links go.
#[derive(Default)]
pub(crate) struct DesktopSessions {
    open: Links,
}

impl DesktopSessions {
    fn claim(&self, instance: InstanceId) -> Option<(Claim, mpsc::Receiver<String>)> {
        let mut open = lock(&self.open);
        if open.contains_key(&instance) {
            return None;
        }
        let (sender, receiver) = mpsc::channel(LINK_QUEUE);
        let gate = LinkGate::default();
        open.insert(instance, LinkSink { sender, gate });
        let claim = Claim {
            open: Arc::clone(&self.open),
            instance,
        };
        Some((claim, receiver))
    }

    /// Whether `instance`'s Claude Desktop is open or opening: its Code tab may write any of
    /// its conversations at any moment.
    pub(crate) fn is_open(&self, instance: InstanceId) -> bool {
        lock(&self.open).contains_key(&instance)
    }

    /// Hands a sign-in's `claude://` link to the open desktop stream of `instance` alone: a
    /// few a minute, no repeats. False when it has none, is behind, or does not let it through.
    pub(crate) fn hand_link(&self, instance: InstanceId, link: String) -> bool {
        let mut open = lock(&self.open);
        let Some(sink) = open.get_mut(&instance) else {
            return false;
        };
        if sink.sender.capacity() == 0 || !sink.gate.admits(&link, tokio::time::Instant::now()) {
            return false;
        }
        sink.sender.try_send(link).is_ok()
    }
}

/// An account's one Claude Desktop, until dropped.
struct Claim {
    open: Links,
    instance: InstanceId,
}

impl Drop for Claim {
    fn drop(&mut self) {
        lock(&self.open).remove(&self.instance);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // A set of ids stays consistent even if a holder panicked.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The Mac hides Claude Desktop's own window buttons behind its traffic lights; Windows'
/// frameless windows show them.
fn buttons() -> DesktopButtons {
    if cfg!(windows) {
        DesktopButtons::Default
    } else {
        DesktopButtons::Hidden
    }
}

struct Admitted {
    instance: Instance,
    handle: InstanceHandle,
    _claim: Claim,
    /// The sign-in links for this stream, taken when Claude Desktop runs.
    links: Option<mpsc::Receiver<String>>,
}

/// A running Claude Desktop, and what keeps its account up meanwhile.
struct Opened {
    io: SessionIo,
    /// The account's activity guard, so the simulated runtime counts the session too.
    _hold: Option<Box<dyn Send>>,
}

/// What the client sent before Claude Desktop ran.
#[derive(Default)]
struct Early {
    data: Vec<Bytes>,
    size: usize,
    is_eof: bool,
}

enum Interrupted {
    ClientLeft,
    TooMuch,
}

pub(super) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: OpenDesktopApp,
) {
    let (mut sink, frames) = framed.split();
    let admitted = match admit(&daemon, &params.instance).await {
        Ok(admitted) => admitted,
        Err(error) => {
            tracing::debug!(code = %error.code, "Claude Desktop was refused");
            let _ = send(&mut sink, &Response::new(id, Err(error))).await;
            return;
        }
    };
    let accepted = serde_json::to_value(DesktopAppOpened {}).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        return;
    }
    run(&daemon, sink, frames, admitted).await;
}

/// Refused before anything starts: an unknown account, one whose Claude Desktop is open, or one
/// that may not start.
async fn admit(daemon: &Daemon, reference: &str) -> Result<Admitted, ApiError> {
    let (instance, handle) = resolve::handle(daemon, reference).await?;
    let (claim, links) = daemon.desktop.claim(instance.id).ok_or_else(|| {
        ApiError::new(
            ErrorCode::Busy,
            "Claude Desktop is already open for this account",
        )
        .with_param("account", instance.slot.command())
    })?;
    // A background review of a conversation in Claude Desktop gives way before it opens.
    daemon.team.desktop_opening(instance.id);
    if handle.status().state != InstanceState::Running {
        // Starting it needs the sign-in; say so before the stream is accepted.
        daemon.auth.permit(&instance)?;
    }
    Ok(Admitted {
        instance,
        handle,
        _claim: claim,
        links: Some(links),
    })
}

async fn run(daemon: &Daemon, mut sink: Sink, mut frames: Frames, mut admitted: Admitted) {
    let mut early = Early::default();
    // Leaving meanwhile drops the opening; an installation goes on by itself.
    let opened = tokio::select! {
        opened = open(daemon, &admitted, &mut sink) => opened,
        interrupted = keep_early(&mut frames, &mut early) => match interrupted {
            Interrupted::ClientLeft => return,
            Interrupted::TooMuch => Err(ApiError::invalid_request(
                "too much input before Claude Desktop was ready",
            )),
        },
        () = daemon.closing.cancelled() => Err(not_running(&admitted.instance)),
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(error) => {
            tracing::info!(instance = %admitted.instance.id, code = %error.code, "Claude Desktop did not open");
            last_word(&mut sink, &StreamEvent::Error(error)).await;
            return;
        }
    };
    let links = admitted.links.take();
    relay_session(daemon, &admitted, sink, frames, opened, early, links).await;
}

/// Starts the account, installs Claude Desktop when needed and opens its session with the
/// keyring password as the first line.
async fn open(daemon: &Daemon, admitted: &Admitted, sink: &mut Sink) -> Result<Opened, ApiError> {
    let instance = &admitted.instance;
    // Before anything starts: a locked keychain is better found now than after a download.
    let password = keyring::password_line(&daemon.secrets, instance.id).await?;
    bring_up(&admitted.handle, sink).await?;
    let hold = admitted
        .handle
        .hold()
        .await
        .ok()
        .map(|guard| Box::new(guard) as Box<dyn Send>);
    let account = admitted
        .handle
        .account()
        .cloned()
        .ok_or_else(|| not_running(instance))?;
    install(&account, sink).await?;
    let io = account.open_desktop(buttons()).await?;
    io.input
        .send(SessionInput::Data(Bytes::copy_from_slice(&password)))
        .await
        .map_err(|_| {
            ApiError::new(
                ErrorCode::GuestUnreachable,
                "Claude Desktop ended before it started",
            )
            .with_param("account", instance.slot.command())
        })?;
    Ok(Opened { io, _hold: hold })
}

/// Starts the account if needed and waits for it to run, reporting phases as they change.
async fn bring_up(handle: &InstanceHandle, sink: &mut Sink) -> Result<(), ApiError> {
    let mut status = handle.watch_status();
    if status.borrow().state != InstanceState::Running {
        handle.start(false).await?;
    }
    let mut reported = None;
    loop {
        let state = status.borrow_and_update().state.clone();
        match state {
            InstanceState::Running => return Ok(()),
            InstanceState::Starting { phase } => {
                if reported != Some(phase) {
                    reported = Some(phase);
                    send(sink, &StreamEvent::Progress { phase })
                        .await
                        .map_err(|_| left())?;
                }
            }
            InstanceState::Failed { error } => return Err(error),
            InstanceState::Stopped | InstanceState::Stopping | InstanceState::Deleting => {
                return Err(ApiError::new(
                    ErrorCode::Cancelled,
                    "the account stopped before Claude Desktop could open",
                ));
            }
        }
        if status.changed().await.is_err() {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                "the account no longer exists",
            ));
        }
    }
}

/// Installs Claude Desktop when needed, passing on how far the download is.
async fn install(account: &Account, sink: &mut Sink) -> Result<(), ApiError> {
    let (progress, mut changes) = watch::channel(None::<DesktopInstallProgress>);
    let mut report = |found| {
        progress.send_replace(Some(found));
    };
    let preparing = account.prepare_desktop(&mut report);
    tokio::pin!(preparing);
    loop {
        tokio::select! {
            result = &mut preparing => return result,
            Ok(()) = changes.changed() => {
                let found = *changes.borrow_and_update();
                if let Some(found) = found {
                    send(sink, &StreamEvent::DesktopInstalling(found))
                        .await
                        .map_err(|_| left())?;
                }
            }
        }
    }
}

/// Keeps what the client sends before Claude Desktop runs; resolves when it leaves.
async fn keep_early(frames: &mut Frames, early: &mut Early) -> Interrupted {
    loop {
        match frames.next().await {
            Some(Ok(Frame::Data(bytes))) => {
                early.size += bytes.len();
                if early.size > MAX_EARLY_BYTES {
                    return Interrupted::TooMuch;
                }
                early.data.push(bytes);
            }
            Some(Ok(Frame::Control(json))) => {
                match serde_json::from_slice::<StreamCommand>(&json) {
                    Ok(StreamCommand::Eof {}) => early.is_eof = true,
                    Ok(StreamCommand::Close {} | StreamCommand::Detach {}) => {
                        return Interrupted::ClientLeft;
                    }
                    Ok(_) | Err(_) => {}
                }
            }
            Some(Ok(Frame::Stderr(_)) | Err(_)) | None => return Interrupted::ClientLeft,
        }
    }
}

async fn relay_session(
    daemon: &Daemon,
    admitted: &Admitted,
    mut sink: Sink,
    mut frames: Frames,
    opened: Opened,
    early: Early,
    links: Option<mpsc::Receiver<String>>,
) {
    let Opened { io, _hold } = opened;
    let SessionIo {
        input,
        mut output,
        terminate,
        ..
    } = io;
    // However the relay ends, the session ends with it; Claude Desktop stops in Linux.
    let _end = terminate.drop_guard();
    let instance = &admitted.instance;
    tracing::info!(instance = %instance.id, "Claude Desktop opened");
    if send(&mut sink, &StreamEvent::Ready {}).await.is_err() {
        return;
    }
    let (sent, received) = (AtomicU64::new(0), AtomicU64::new(0));
    let pending = Pending::new(early.data, early.is_eof);
    let mut diagnostics = Diagnostics::new(instance.id);
    let mut links = relay::Links { receiver: links };
    let hand = |link: String| daemon.desktop.hand_link(instance.id, link);
    // The account browser is watched for sign-in links only while this stream lasts.
    let ended = tokio::select! {
        biased;
        () = daemon.closing.cancelled() => None,
        ended = relay::to_linux(&mut frames, &input, pending, &sent, WRITE_LIMIT) => Some(ended),
        ended = relay::from_linux(&mut output, &mut sink, &mut diagnostics, &received, &mut links) => Some(ended),
        () = sign_in::watch(&daemon.browsers, instance.id, &hand) => None,
    };
    let is_running = admitted.handle.status().state == InstanceState::Running;
    let last = match ended {
        Some(Ended::ClientLeft) => None,
        Some(Ended::GuestStuck) => {
            tracing::warn!(instance = %instance.id, "Claude Desktop's display program stopped taking input");
            Some(StreamEvent::Error(
                ApiError::new(
                    ErrorCode::GuestUnreachable,
                    "Claude Desktop stopped taking input",
                )
                .with_param("account", instance.slot.command()),
            ))
        }
        Some(Ended::Exited(status)) if is_running => Some(StreamEvent::Exit(status)),
        // Linux going away ends the session too, sometimes before the account says so.
        Some(Ended::Exited(_)) | None => Some(StreamEvent::Error(not_running(instance))),
    };
    if let Some(last) = last {
        last_word(&mut sink, &last).await;
    }
    tracing::info!(
        instance = %instance.id,
        sent = sent.load(Ordering::Relaxed),
        received = received.load(Ordering::Relaxed),
        "Claude Desktop closed"
    );
}

/// Never waited for longer: the stream's place has to come back.
async fn last_word(sink: &mut Sink, event: &StreamEvent) {
    let _ = tokio::time::timeout(LAST_WORD_LIMIT, send(sink, event)).await;
}

fn not_running(instance: &Instance) -> ApiError {
    ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
        .with_param("account", instance.slot.command())
}

fn left() -> ApiError {
    ApiError::new(ErrorCode::Cancelled, "the client left")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_has_one_claude_desktop_at_a_time() {
        let sessions = DesktopSessions::default();
        let (first, second) = (InstanceId::generate(), InstanceId::generate());
        let claim = sessions.claim(first).unwrap();
        assert!(sessions.claim(first).is_none());
        let other = sessions.claim(second).unwrap();
        drop(claim);
        assert!(sessions.claim(first).is_some(), "free again once it closed");
        drop(other);
    }
}
