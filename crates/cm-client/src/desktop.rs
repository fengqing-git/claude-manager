//! `desktop.open`: a desktop app in an account's Linux, its windows as bytes.

use bytes::Bytes;
use cm_proto::method::DesktopOpen;
use cm_proto::{
    ApiError, BootPhase, DesktopApp, DesktopInstallProgress, ExitStatus, OpenDesktopApp,
    StreamEvent,
};
use tokio::sync::mpsc;

use crate::options::ConnectOptions;
use crate::stream::SessionControl;
use crate::wire::{Incoming, open};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopEvent {
    /// The account is still starting.
    Progress(BootPhase),
    /// The app is being installed in Linux.
    Installing(DesktopInstallProgress),
    /// The app runs; its messages follow.
    Ready,
    /// A link for the app (`StreamEvent::DesktopOpenUri`): a sign-in's return to Claude
    /// Desktop, or a web page for Google Chrome.
    OpenUri(String),
    /// A web page a program in Linux asked for, not the person: it must not take the focus.
    GuestUri(String),
    Bytes(Bytes),
    /// The app's session ended. Last event.
    Exit(ExitStatus),
    /// The stream failed, or the connection was lost. Last event.
    Failed(ApiError),
}

impl Incoming for DesktopEvent {
    type Message = StreamEvent;

    fn output(bytes: Bytes) -> Self {
        Self::Bytes(bytes)
    }

    /// The display program's own diagnostics stay in the daemon's log.
    fn errors(_: Bytes) -> Self {
        Self::Bytes(Bytes::new())
    }

    fn message(event: StreamEvent) -> Option<Self> {
        Some(match event {
            StreamEvent::Progress { phase } => Self::Progress(phase),
            StreamEvent::DesktopInstalling(progress) => Self::Installing(progress),
            StreamEvent::Ready {} => Self::Ready,
            StreamEvent::DesktopOpenUri {
                url,
                from_guest: false,
            } => Self::OpenUri(url),
            StreamEvent::DesktopOpenUri {
                url,
                from_guest: true,
            } => Self::GuestUri(url),
            StreamEvent::Exit(status) => Self::Exit(status),
            StreamEvent::Error(error) => Self::Failed(error),
            _ => return None,
        })
    }

    fn failed(error: ApiError) -> Self {
        Self::Failed(error)
    }

    fn is_last(&self) -> bool {
        matches!(self, Self::Exit(_) | Self::Failed(_))
    }
}

/// A desktop app's session in one account.
pub struct DesktopTunnel {
    control: SessionControl,
    events: mpsc::Receiver<DesktopEvent>,
}

impl DesktopTunnel {
    /// Sends messages to Linux (`send_input`); `close` ends the session.
    pub fn control(&self) -> SessionControl {
        self.control.clone()
    }

    /// `None` after the last event.
    pub async fn next_event(&mut self) -> Option<DesktopEvent> {
        self.events.recv().await
    }
}

/// Opens `app` (Claude Desktop, or Google Chrome) in an account, starting the account and
/// installing the app first when needed. Refusals before anything starts, such as an unknown
/// account, return here; later failures arrive as [`DesktopEvent::Failed`].
pub async fn open_desktop_app(
    options: &ConnectOptions,
    instance: &str,
    app: DesktopApp,
) -> Result<DesktopTunnel, ApiError> {
    let params = OpenDesktopApp {
        instance: instance.to_owned(),
        app,
    };
    let (_, _, control, events) = open::<DesktopOpen, DesktopEvent>(options, params).await?;
    Ok(DesktopTunnel { control, events })
}
