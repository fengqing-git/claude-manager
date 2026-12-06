//! The contract a phone and its computer follow inside a [`Channel`](crate::Channel): the methods
//! a phone calls to remote-control the chat conversations and 協作 on the computer, the events it
//! follows, and what both carry. Nothing here reaches past them: no method carries a path to
//! read, a command to run, terminal bytes or any setting of the computer.
//!
//! Bodies are UTF-8 JSON in camelCase, as in `cm-chat-proto`, whose types they carry wherever the
//! chat contract has one. A request or a response is at most [`limits::MAX_BODY_BYTES`]; whatever
//! can be longer comes in pages.
//!
//! # Versions
//!
//! The channel agrees on [`API_VERSION`]; the chat contract keeps its own, which `computer.get`
//! exchanges. Within a version:
//!
//! - What the computer sends (responses, events, errors) reads on an older phone: unknown fields
//!   are ignored, every enum that may grow falls back to `Unknown`, and an error this version
//!   cannot read keeps its category ([`ApiError::Unrecognized`]).
//! - What a phone sends is read strictly on the computer: an unknown field, kind or value is
//!   refused. The one exception is `computer.get`, which is how two versions first meet.
//! - A phone calls only the methods [`ComputerInfo::methods`] lists; it never tries one to see.
//!
//! # Events
//!
//! Subscription 0 ([`SESSION_STREAM`]) carries [`SessionEvent`]s from the session's start;
//! `computer.watch`, `accounts.watch`, `crew.watch`, `list.watch`, `crew.followTask` and
//! `chat.open` each answer with a subscription and the sequence number of its next event. Sequence numbers count up by one from 1. When
//! [`Subscriptions`](crate::Subscriptions) reports a gap, the phone sends the request that
//! opened the stream again, which answers with the same subscription, a fresh starting point and
//! the sequence to follow from: `computer.watch` (then `computer.get` and `chat.list` again), or
//! `chat.open` with the epoch and the last `seq` it applied as `after`. A gap in the session
//! stream needs nothing: its events stand on their own. [`PhoneClient`] does all of this.

mod accounts;
mod avatar;
mod capability;
mod client;
mod codec;
mod command;
mod computer;
mod conversation;
mod crew;
mod dispatch;
mod error;
mod event;
mod followed;
mod lenient;
pub mod limits;
mod list;
mod method;
mod needs;
mod notification;
mod options;
mod quota;
mod rate;
mod seen;
mod streams;
mod upload;
mod uploads;
mod validate;

use crate::version::ProtocolVersions;

pub use accounts::{
    AccountDetail, AccountFault, AccountIdentity, AccountProxy, AccountResources, AccountRun,
    AccountSeat, AccountSignIn, AccountStop, AccountSummary, AccountWork, AccountsEvent,
    AccountsOverview, ComputerSummary, ComputerTask, GetAccountDetail, GetOverview, ProxyState,
    SeatRenewal, StartStep, StopAccount, StopSeen, UnwatchAccounts, WatchAccounts, mask_email,
};
pub use avatar::{AccountAvatar, AccountAvatarQuery, AvatarPicture};
pub use capability::{PhoneCapabilities, PhoneCapability};
pub use client::{CallError, ClientError, Delivery, PhoneClient, Reply};
pub use codec::{DecodeError, EncodeError};
pub use command::PhoneCommand;
pub use computer::{
    Account, AccountState, ChatStartBlock, ComputerInfo, ComputerPlatform, GetComputer,
    StartAccount, WatchComputer,
};
pub use conversation::{
    ChatResumed, ChatWatch, Done, Folder, FolderList, Forget, ListFolders, ResumeConversation,
    StartConversation, Visible,
};
pub use crew::{
    AddCrewMember, AnswerCrewTask, ApplyCrewLineup, BeginCrewImage, CREW_STANDARD_TIER,
    CloseCrewTask, CreateCrewProject, CrewActivity, CrewActivityKind, CrewActor, CrewAvatar,
    CrewCapacity, CrewChange, CrewChangedFile, CrewChanges, CrewChoices, CrewChoicesQuery,
    CrewClosed, CrewClosedHow, CrewColor, CrewCounts, CrewCrop, CrewDelivery, CrewDeliveryState,
    CrewEngineChoice, CrewFolder, CrewFolders, CrewFollowing, CrewGoal, CrewGoalDelay,
    CrewGoalDelayReason, CrewGoalNeed, CrewGoalPage, CrewGoalState, CrewGoalWaitReason,
    CrewGoalWaitWhy, CrewGoalWaiting, CrewGoalsQuery, CrewHandbook, CrewHandoverCause,
    CrewHistoryEntry, CrewHistoryKind, CrewHostUsage, CrewIcon, CrewImageAdded, CrewImageFor,
    CrewLanding, CrewLandingProblem, CrewLandingState, CrewLeadChange, CrewLineup, CrewLineupCard,
    CrewLineupState, CrewLineups, CrewLineupsQuery, CrewMember, CrewMemberDraft,
    CrewMemberImageQuery, CrewMerge, CrewMergeResult, CrewMerges, CrewModelChoice, CrewNext,
    CrewOutcome, CrewOutputStream, CrewOverview, CrewPause, CrewProblem, CrewProject, CrewQuestion,
    CrewQuestionTo, CrewQuota, CrewQuotaSource, CrewQuotaWindow, CrewRefusal, CrewRunsWith,
    CrewSent, CrewShortage, CrewSpeaker, CrewStanding, CrewStop, CrewStopReason, CrewTask,
    CrewTaskDetail, CrewTaskEvents, CrewTaskPage, CrewTaskState, CrewTaskTextQuery, CrewTasksQuery,
    CrewText, CrewTextOf, CrewTierChoice, CrewTodo, CrewTodoStatus, CrewTranscript,
    CrewTranscriptEvent, CrewTranscriptItem, CrewTranscriptQuery, CrewTranscriptSpeaker, CrewWait,
    CrewWaitReason, CrewWaitingMessage, CrewWiderFolder, CrewWorker, CrewWorkerKind,
    CrewWorkerName, CrewWorkerRef, CrewWorkerState, CrewWorkspace, DeleteCrewProject,
    DismissCrewLineup, EndCrewRest, FinishCrewImage, FollowCrewTask, GetCrewGoal, GetCrewHandbook,
    GetCrewHostUsage, GetCrewOverview, GetCrewTask, GiveCrewFolder, HoldCrewMember, LandCrewGoal,
    ListCrewFolders, MergeCrewTasks, MoveCrewMember, MoveCrewTask, NewCrewCapacity, NewCrewMember,
    OpenCrewGoal, PauseCrew, RemoveCrewMember, ResumeCrew, SendCrewGoal, SendCrewTask,
    SetCrewHandbook, SetCrewMemberImage, StartCrewGoal, StopCrewGoal, StopCrewTask,
    UnfollowCrewTask, UnwatchCrew, UpdateCrewGoal, UpdateCrewMember, UpdateCrewProject, WatchCrew,
};
pub use dispatch::{CapabilitiesApplied, Computer, Dispatcher};
pub use error::{ApiError, BusyReason, Missing, OpenPlace};
pub use event::{
    ApiEvent, ComputerEvent, PartingReason, SESSION_STREAM, SessionEvent, StreamKind, Watching,
};
pub use list::rules as list_rules;
pub use list::{
    AccountList, ChatDeleted, DeleteChat, GetList, ListChange, ListChanges, ListChat, ListOrigin,
    ListPath, ListPathQuery, ListProject, ListRows, ListRowsQuery, ListSource, ListSummary,
    ListTask, ListTaskKind, ListTitleFrom, MoveProject, PinChat, ProjectMove, RenameChat,
    ResetProjectOrder, StartInProject, UnwatchList, WatchList,
};
pub use method::{ApiRequest, ApiResponse, Call, Method};
pub use needs::{
    action_capabilities, answer_capabilities, capabilities_in_mode, check_in_mode,
    check_start_mode, mode_needs_answer, mode_needs_full_access, resume_mode,
};
pub use notification::{NotificationKind, NotificationPrefs};
pub use options::{AccountOptions, AccountOptionsQuery, ModeChoice};
pub use quota::{
    AccountQuota, MAX_QUOTA_KIND_LEN, MAX_QUOTA_WINDOWS, NEARLY_FULL_FIVE_HOUR_PERCENT,
    NEARLY_FULL_WEEKLY_PERCENT, QuotaSpan, QuotaState, QuotaWindow, is_quota_kind, quota_model,
};
pub use rate::{RateClass, RateLimits};
pub use seen::SeenDigest;
pub use streams::Streams;
pub use upload::{
    BeginImage, CancelImage, FinishImage, ImagePart, ImageParts, ImageUpload, OutgoingCrewImage,
    OutgoingImage, PartReceived, UploadedCrewImage, UploadedImage, running_hash,
};
pub use uploads::Uploads;

/// The version of this contract, which the channel's version agreement settles.
pub const API_VERSION: u16 = 1;

/// The versions to open a [`Channel`](crate::Channel) with.
pub fn protocol_versions() -> ProtocolVersions {
    ProtocolVersions::new(&[API_VERSION]).expect("a single version other than 0 is a valid list")
}
