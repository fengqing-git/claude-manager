//! `desktop.open`: Claude Desktop in an account's Linux, its windows as bytes.

use bytes::Bytes;
use cm_proto::method::DesktopOpen;
use cm_proto::{
    ApiError, BootPhase, DesktopInstallProgress, ExitStatus, OpenDesktopApp, StreamEvent,
};
use tokio::sync::mpsc;

use crate::options::ConnectOptions;
use crate::stream::SessionControl;
use crate::wire::{Incoming, open};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopEvent {
    /// The account is still starting.
    Progress(BootPhase),
    /// Claude Desktop is being installed in Linux.
    Installing(DesktopInstallProgress),
    /// Claude Desktop runs; its messages follow.
    Ready,
    /// A sign-in in the account's browser returns to Claude Desktop with this link.
    OpenUri(String),
    Bytes(Bytes),
    /// Claude Desktop's session ended. Last event.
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
            StreamEvent::DesktopOpenUri { url } => Self::OpenUri(url),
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

/// Claude Desktop's session in one account.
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

/// Opens Claude Desktop in an account, starting the account and installing Claude Desktop
/// first when needed. Refusals before anything starts, such as an unknown account, return
/// here; later failures arrive as [`DesktopEvent::Failed`].
pub async fn open_desktop_app(
    options: &ConnectOptions,
    instance: &str,
) -> Result<DesktopTunnel, ApiError> {
    let params = OpenDesktopApp {
        instance: instance.to_owned(),
    };
    let (_, _, control, events) = open::<DesktopOpen, DesktopEvent>(options, params).await?;
    Ok(DesktopTunnel { control, events })
}
