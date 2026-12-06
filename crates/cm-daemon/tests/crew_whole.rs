//! 協作 from end to end (`docs/crew.md`), through the protocol and the tools the agents get: a
//! lead and an account member on scripted Claude Code, a member on a Codex that speaks the
//! app-server protocol, and a real git repository in a temporary folder. A goal from its first
//! message to the work branch, what limits and pauses stop and go on with, a daemon that starts
//! again in the middle, and a project of the old teams.
//!
//! Run: `TMPDIR=/private/tmp/cc cargo test -p cm-daemon --features fake --test crew_whole`
//! (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod crew_chat;

#[path = "crew_whole/codex.rs"]
mod codex;
#[path = "crew_whole/converted.rs"]
mod converted;
#[path = "crew_whole/files.rs"]
mod files;
#[path = "crew_whole/goal.rs"]
mod goal;
#[path = "crew_whole/hand_in.rs"]
mod hand_in;
#[path = "crew_whole/hidden.rs"]
mod hidden;
#[path = "crew_whole/interruptions.rs"]
mod interruptions;
#[path = "crew_whole/support.rs"]
mod support;
