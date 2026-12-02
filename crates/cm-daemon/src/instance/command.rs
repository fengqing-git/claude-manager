use cm_model::Instance;
use cm_proto::{ApiError, BootPhase, InstanceStatus, SessionInfo};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::activity::{Activity, ActivityGuard};
use super::registry::{OpenedSession, SessionOpen};
use crate::runtime::{Machine, RuntimeUpdate};

pub(crate) type Reply<T> = oneshot::Sender<Result<T, ApiError>>;

pub(crate) enum Command {
    Start {
        wait: bool,
        reply: Reply<InstanceStatus>,
    },
    Stop {
        force: bool,
        /// What its sessions are told.
        reason: cm_proto::NoticeCode,
        reply: oneshot::Sender<InstanceStatus>,
    },
    /// Stops the account only while `sessions` sessions are open in it, as the one asking saw:
    /// `checked` hears at once whether that holds (else how many are open, and nothing stops),
    /// `reply` once it stopped.
    StopIfUnchanged {
        sessions: u32,
        reason: cm_proto::NoticeCode,
        checked: oneshot::Sender<Result<(), u32>>,
        reply: oneshot::Sender<InstanceStatus>,
    },
    BeginDelete {
        reply: Reply<()>,
    },
    FinishDelete {
        deleted: bool,
    },
    OpenSession {
        open: Box<SessionOpen>,
        reply: Reply<OpenedSession>,
    },
    Sessions {
        reply: oneshot::Sender<Vec<SessionInfo>>,
    },
    ConfigChanged {
        instance: Box<Instance>,
        needs_restart: bool,
    },
    /// The daemon is stopping; stop gracefully until `force` is cancelled, then exit.
    Shutdown {
        force: CancellationToken,
        reply: oneshot::Sender<()>,
    },
    BootProgress {
        generation: u64,
        phase: BootPhase,
        percent: Option<u8>,
    },
    BootFinished {
        generation: u64,
        result: Result<Machine, ApiError>,
    },
    /// Keeps the account from stopping when idle until the guard drops.
    Hold {
        reply: oneshot::Sender<ActivityGuard>,
    },
    ActivityEnded(Activity),
    /// The runtime did something on its own.
    Runtime(RuntimeUpdate),
    /// Whether the account's seat is reported to its provider, or only a seat's conversations in
    /// Claude Desktop, for the status clients see.
    SetMonitored {
        is_monitored: bool,
        is_desktop_monitored: bool,
    },
    /// The receiver plugins of the seat's provider in Linux, for the status clients see.
    SetReceiverPlugins(Vec<cm_proto::ReceiverPluginStatus>),
    /// The seat's mailbox is due for renewal, for the status clients see.
    SetRenewal(Option<Box<cm_proto::MailboxRenewal>>),
    /// Whether the account may not be copied, and whether it is a copy that can't start here.
    SetCopy {
        is_restricted: bool,
        is_blocked: bool,
    },
}
