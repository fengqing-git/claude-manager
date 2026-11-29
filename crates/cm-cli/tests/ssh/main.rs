//! `cm ssh` and `cm ssh-proxy`.
//!
//! Most tests run against a scripted endpoint that stands in for the background service: it
//! speaks the wire format by hand and answers what each test tells it to, so they pin what
//! the command line tool does with the protocol, whatever the service does to produce those
//! answers. `daemon` checks the same refusals against the real service.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod commands;
#[path = "../common/mod.rs"]
mod common;
mod daemon;
mod endpoint;
mod proxy;
