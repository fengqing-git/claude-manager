//! 協作 on a phone (`docs/crew.md`, `docs/daemon-chat/remote.md`): the computer's projects,
//! goals, tasks and members as a phone reads them, and what it may ask of them. Every type here
//! is this contract's own, made field by field from the computer's, so that what it never says
//! is decided in one place: no path of the computer (a folder is an id and words to show), no
//! worktree, no command of an agent's, no address of an account. Words a member wrote are data,
//! cut to fit.
//!
//! 監工's and an account member's conversations are read with the chat methods; speaking to them
//! goes through `crew.sendGoal` and `crew.send`.

mod goal;
mod overview;
mod project;
mod runs;
mod strict;
mod task;
mod transcript;
mod validate;
mod words;
mod worker;

pub(crate) use validate::{goal as check_goal, task as check_task};

pub use goal::*;
pub use overview::*;
pub use project::*;
pub use runs::CrewRunsWith;
pub use task::*;
pub use transcript::*;
pub use words::{
    CrewActivityKind, CrewActor, CrewClosedHow, CrewColor, CrewDelivery, CrewDeliveryState,
    CrewGoalDelayReason, CrewGoalNeed, CrewGoalState, CrewGoalWaitReason, CrewGoalWaitWhy,
    CrewHandoverCause, CrewHistoryKind, CrewIcon, CrewLandingProblem, CrewLandingState,
    CrewLineupState, CrewMergeResult, CrewNext, CrewOutcome, CrewOutputStream, CrewProblem,
    CrewQuestionTo, CrewQuotaSource, CrewQuotaWindow, CrewRefusal, CrewShortage, CrewSpeaker,
    CrewStopReason, CrewTaskState, CrewTextOf, CrewTodoStatus, CrewTranscriptSpeaker,
    CrewWaitReason, CrewWorkerKind, CrewWorkerState, CrewWorkspace,
};
pub use worker::*;
