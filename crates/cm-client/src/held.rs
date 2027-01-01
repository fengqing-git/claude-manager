//! Sessions the daemon holds for a chat host (`docs/daemon-chat/hosting.md`): started by
//! `terminal.attach` with `host`, watched again by `chatHost.attach`. Leaving, by dropping
//! the session or with [`SessionControl::detach`], leaves the program running;
//! [`SessionControl::close`] ends it.

use bytes::Bytes;
use cm_model::SessionId;
use cm_proto::method::{ChatHostAttach, TerminalAttach};
use cm_proto::{
    ApiError, AttachChatHost, AttachParams, AttachTerminal, BootPhase, ChatHostDetachReason,
    ChatHostReplay, ChatHostSlot, ExitStatus, Notice, StreamEvent, TtySize, Welcome,
};
use tokio::sync::mpsc;

use crate::options::ConnectOptions;
use crate::stream::{SessionControl, SessionEvent};
use crate::wire::{Incoming, open};

/// What a held session's stream carries: those of a [`crate::Session`], plus the replay
/// that starts a `chatHost.attach` and the daemon letting go of the viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeldEvent {
    /// The account is still starting (`terminal.attach` only).
    Progress(BootPhase),
    /// The session is open; output follows (`terminal.attach` only).
    Ready,
    /// The first event of `chatHost.attach`: the replayed output follows, then `Live`.
    Replay(ChatHostReplay),
    /// The terminal's size from here on; apply it after the output before it.
    Resize(TtySize),
    /// Output from position `next` on is live.
    Live {
        next: u64,
    },
    Stdout(Bytes),
    Stderr(Bytes),
    Notice(Notice),
    Clipboard(String),
    ImagePasted {
        id: u32,
        error: Option<ApiError>,
    },
    /// The conversation the daemon runs goes on in a new `claude`: `Detached` (`Relaunched`)
    /// follows once it starts, `Exit` if none does.
    Relaunching,
    /// The daemon let go of this viewer; the program goes on. Last event.
    Detached(ChatHostDetachReason),
    /// The program ended. Last event.
    Exit(ExitStatus),
    /// The stream failed, or the connection was lost; the program may go on. Last event.
    Failed(ApiError),
}

impl From<SessionEvent> for HeldEvent {
    fn from(event: SessionEvent) -> Self {
        match event {
            SessionEvent::Progress(phase) => Self::Progress(phase),
            SessionEvent::Ready => Self::Ready,
            SessionEvent::Stdout(bytes) => Self::Stdout(bytes),
            SessionEvent::Stderr(bytes) => Self::Stderr(bytes),
            SessionEvent::Notice(notice) => Self::Notice(notice),
            SessionEvent::Clipboard(text) => Self::Clipboard(text),
            SessionEvent::ImagePasted { id, error } => Self::ImagePasted { id, error },
            SessionEvent::Exit(status) => Self::Exit(status),
            SessionEvent::Failed(error) => Self::Failed(error),
        }
    }
}

impl Incoming for HeldEvent {
    type Message = StreamEvent;

    fn output(bytes: Bytes) -> Self {
        Self::Stdout(bytes)
    }

    fn errors(bytes: Bytes) -> Self {
        Self::Stderr(bytes)
    }

    fn message(event: StreamEvent) -> Option<Self> {
        Some(match event {
            StreamEvent::Progress { phase } => Self::Progress(phase),
            StreamEvent::Ready {} => Self::Ready,
            StreamEvent::Replay(replay) => Self::Replay(replay),
            StreamEvent::Resize(size) => Self::Resize(size),
            StreamEvent::Live { next } => Self::Live { next },
            StreamEvent::Notice(notice) => Self::Notice(notice),
            StreamEvent::Clipboard { text } => Self::Clipboard(text),
            StreamEvent::ImagePasted { id, error } => Self::ImagePasted { id, error },
            StreamEvent::Relaunching {} => Self::Relaunching,
            StreamEvent::Detached { reason } => Self::Detached(reason),
            StreamEvent::Exit(status) => Self::Exit(status),
            StreamEvent::Error(error) => Self::Failed(error),
            StreamEvent::DesktopInstalling(_) | StreamEvent::DesktopOpenUri { .. } => return None,
        })
    }

    fn failed(error: ApiError) -> Self {
        Self::Failed(error)
    }

    fn is_last(&self) -> bool {
        matches!(self, Self::Detached(_) | Self::Exit(_) | Self::Failed(_))
    }
}

/// A held session's stream.
pub struct HeldSession {
    id: Option<SessionId>,
    welcome: Welcome,
    control: SessionControl,
    events: mpsc::Receiver<HeldEvent>,
}

impl HeldSession {
    /// The daemon's id for the session when this stream started it.
    pub fn id(&self) -> Option<SessionId> {
        self.id
    }

    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    pub fn control(&self) -> SessionControl {
        self.control.clone()
    }

    /// The next event; `None` after the last one. Cancel-safe.
    pub async fn next_event(&mut self) -> Option<HeldEvent> {
        self.events.recv().await
    }
}

/// Starts a session the daemon holds as `host`'s role. Refusals before it starts come back
/// here, as from [`crate::attach`].
pub async fn start_held(
    options: &ConnectOptions,
    params: AttachParams,
    host: ChatHostSlot,
) -> Result<HeldSession, ApiError> {
    let params = AttachTerminal {
        session: params,
        host: Some(host),
        stops_work: false,
    };
    let (accepted, welcome, control, events) = open::<TerminalAttach, _>(options, params).await?;
    Ok(HeldSession {
        id: Some(accepted.session_id),
        welcome,
        control,
        events,
    })
}

/// Watches a held session again: [`HeldEvent::Replay`], what it kept, [`HeldEvent::Live`],
/// then live output. An unknown or ended host comes back here as an error; it never starts
/// the account.
pub async fn attach_chat_host(
    options: &ConnectOptions,
    params: AttachChatHost,
) -> Result<HeldSession, ApiError> {
    let (_, welcome, control, events) = open::<ChatHostAttach, _>(options, params).await?;
    Ok(HeldSession {
        id: None,
        welcome,
        control,
        events,
    })
}
