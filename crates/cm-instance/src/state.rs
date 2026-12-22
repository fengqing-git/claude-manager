//! What an account's Linux is doing, as observed by the daemon.

use std::fmt;
use std::time::Duration;

use url::Url;

use crate::session::SessionId;

/// Lifecycle of one account's VM. `Failed` and `Stopped` are both startable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceState {
    /// `create` is writing keys, disk and seed.
    Creating,
    Stopped(StopCause),
    /// The helper is being launched and the network attached.
    Starting,
    Booting(BootPhase),
    Ready {
        provisioning: Provisioning,
    },
    Stopping,
    Failed(Failure),
}

impl InstanceState {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }

    pub(crate) fn is_startable(&self) -> bool {
        matches!(self, Self::Stopped(_) | Self::Failed(_))
    }

    /// A VM exists or is being brought up.
    pub(crate) fn is_active(&self) -> bool {
        matches!(self, Self::Starting | Self::Booting(_) | Self::Ready { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopCause {
    /// Not started since the runtime was created.
    NotStarted,
    Requested,
    /// No sessions for the configured idle time.
    Idle,
    /// Linux powered itself off.
    GuestPoweredOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootPhase {
    /// Windows, instead of `WaitingForSsh`: the firmware's variable store is nearly full, so the
    /// firmware rewrites it before Linux starts, which takes minutes.
    TidyingFirmware,
    WaitingForSsh,
    /// First boot only: cloud-init sets up the user, keys and system files.
    CloudInit,
    /// Helper scripts, shared folders and the clock.
    Preparing,
}

/// First-time setup of packages and Claude Code; shells work meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provisioning {
    Pending,
    Running(ProvisionStep),
    Done,
    Failed(String),
    /// The account is held to a Claude Code release that does not exist. Not retried: only a
    /// new choice, at the next boot, can change it.
    Unreleased(cm_model::ClaudeVersion),
    /// Another Claude Code was installed and switching it to the release the account is held
    /// to failed (why); retried like `Failed`.
    SwitchFailed {
        version: cm_model::ClaudeVersion,
        message: String,
    },
}

impl Provisioning {
    /// Finished, either way: nothing runs until something asks for another attempt.
    pub fn is_settled(&self) -> bool {
        matches!(
            self,
            Self::Done | Self::Failed(_) | Self::Unreleased(_) | Self::SwitchFailed { .. }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvisionStep {
    /// Re-checks what cloud-init's first boot should have done.
    System,
    /// `apt-get install git ncurses-term`.
    Packages,
    /// The official native installer, run as the user.
    ClaudeCode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
    /// A cause the app explains on its own, from `cm_vm::VmError::reason`.
    pub reason: Option<&'static str>,
}

impl Failure {
    pub(crate) fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            reason: None,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.kind, self.message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// The helper could not configure or start the VM.
    Launch,
    /// Not ready within 180 s on the first boot or 60 s later.
    BootTimeout,
    /// The guest proved a different identity than the one baked into its seed.
    HostKeyMismatch,
    /// The helper exited or QEMU stopped with an error.
    Crashed,
    /// Linux booted but could not be prepared (scripts, folders, clock).
    Guest,
}

/// Things worth showing that are not state changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceEvent {
    /// One line of first-boot or provisioning output.
    Log {
        source: LogSource,
        line: String,
    },
    /// A login link from a session's terminal, already validated by `cm-guest`.
    OpenUrl {
        session: SessionId,
        url: Url,
    },
    HostResumed {
        slept: Duration,
    },
    /// The conversation view was mounted or went away, or moving conversations into it ended.
    ConversationsChanged,
    /// Something went wrong without stopping Linux.
    Warning(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogSource {
    CloudInit,
    Provisioning,
}
