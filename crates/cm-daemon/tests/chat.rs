//! The daemon's chat service (docs/daemon-chat/stage2.md) through the local protocol, on
//! scripted runners in place of package D's: the engine runs on bridge lines a test plays, and
//! nothing starts in an account.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "chat/claude_desktop.rs"]
mod claude_desktop;
#[path = "chat/clear.rs"]
mod clear;
#[path = "chat/desktop.rs"]
mod desktop;
#[path = "chat/events.rs"]
mod events;
#[path = "chat/files.rs"]
mod files;
#[path = "chat/fork.rs"]
mod fork;
#[path = "chat/in_desktop.rs"]
mod in_desktop;
#[path = "chat/lifecycle.rs"]
mod lifecycle;
#[path = "chat/lines.rs"]
mod lines;
#[path = "chat/list.rs"]
mod list;
#[path = "chat/memory.rs"]
mod memory;
#[path = "chat/replies.rs"]
mod replies;
#[path = "chat/replies_across.rs"]
mod replies_across;
#[path = "chat/requests.rs"]
mod requests;
#[path = "chat/support.rs"]
mod support;
#[path = "chat/tasks.rs"]
mod tasks;
#[path = "chat/texts.rs"]
mod texts;
