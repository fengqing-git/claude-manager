//! Chats the daemon holds for the app (docs/daemon-chat/hosting.md), with the simulated
//! runtime, whose sessions run as processes on this Mac.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "chat_host/bridge.rs"]
mod bridge;
#[path = "chat_host/in_use.rs"]
mod in_use;
#[path = "chat_host/lifecycle.rs"]
mod lifecycle;
#[path = "chat_host/methods.rs"]
mod methods;
#[path = "chat_host/support.rs"]
mod support;
#[path = "chat_host/terminal.rs"]
mod terminal;
#[path = "chat_host/viewers.rs"]
mod viewers;
