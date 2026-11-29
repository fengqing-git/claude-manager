//! Work in role-based teams (`docs/role-teams.md`, part B): tasks handed to roles, the members
//! as the scheduler sees them, handoff packs, and what touches a task.
//!
//! A task of a team (`TeamJob::place` with a role, not `is_legacy`) belongs to the team, not
//! to an account: its `leader` is only the 監工 account that handed it out, kept for display.
//! The git that makes an agent's worktree runs in an account of the team picked when it is
//! needed (`git_account`), and folders are shared through the team. The scheduler picks
//! the member from the role (`scheduler/roles.rs`); switching members is decided there and at
//! the end of each run (`switch.rs`). Tasks from before teams (`is_legacy`) finish under the
//! old rules with their old main account.

pub(in crate::team) mod activity;
pub(in crate::team) mod checkpoint;
pub(crate) mod choice;
pub(crate) mod closing;
pub(in crate::team) mod create;
pub(in crate::team) mod duty;
pub(in crate::team) mod executors;
pub(in crate::team) mod git_account;
pub(crate) mod handlers;
pub(crate) mod lead;
pub(in crate::team) mod lead_tools;
pub(in crate::team) mod pack;
pub(in crate::team) mod place;
pub(in crate::team) mod related;
pub(in crate::team) mod render;
pub(in crate::team) mod secrets;
pub(in crate::team) mod source;
pub(in crate::team) mod switch;
pub(in crate::team) mod workers;

use std::sync::Mutex;

/// What the team module keeps for role-based teams, beside the board.
#[derive(Default)]
pub(in crate::team) struct State {
    /// Held while an activity line is kept, so the feed keeps the order of events.
    pub(in crate::team) adding: tokio::sync::Mutex<()>,
    /// The members' view as last told (`teams.workers`), at most once a second.
    pub(in crate::team) workers_told: Mutex<workers::Told>,
    /// Runs each team started in the last minute.
    pub(in crate::team) starts: Mutex<super::limits::RateLimit<String>>,
    /// Part C's check of 監工's connections (`lead`).
    pub(in crate::team) leads: lead::Gate,
    /// The tasks' handoff packs (`pack`).
    pub(in crate::team) packs: pack::Packs,
    /// 監工's `memory_write` calls in the last minute, by team.
    pub(in crate::team) memory_writes: Mutex<super::limits::RateLimit<String>>,
    /// 監工's calls that hand out tasks in the last minute (`tools_orders::admit`).
    pub(in crate::team) dispatches: Mutex<Dispatches>,
}

/// Calls that hand out tasks in the last minute: by team, each as often as it may start runs,
/// and by 監工 account across its teams.
#[derive(Default)]
pub(in crate::team) struct Dispatches {
    pub(in crate::team) teams: super::limits::RateLimit<String>,
    pub(in crate::team) accounts: super::limits::RateLimit<cm_model::InstanceId>,
}
