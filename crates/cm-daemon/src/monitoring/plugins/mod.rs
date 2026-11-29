//! Receiver plugins (`docs/receiver-plugins.md`): packages a team-managed seat's provider has
//! installed as root in the seat's Linux. The list names them in server-signed documents;
//! a seat gets those whose hashes hold its own, in the list's order, and loses them when it
//! is no longer bound to them. Packages are downloaded once, kept by SHA-256 and checked
//! here before Linux checks and runs them. The monitoring loop decides which account should
//! have what; one worker does it, one account at a time.

mod cache;
mod detail;
mod document;
mod holders;
mod package;
mod worker;

pub(crate) use cache::{Cache, Server};
pub(crate) use document::{Plugin, verify};
pub(crate) use holders::HolderFile;
pub(crate) use worker::{Job, News, NewsKind, Work, run};

/// The most plugins one seat has: one receiver's.
pub(crate) const MAX_PER_SEAT: usize = 8;

#[cfg(test)]
pub(crate) use document::testing as document_testing;
#[cfg(all(feature = "fake", unix))]
pub(crate) use package::check as check_package;
#[cfg(feature = "fake")]
pub(crate) use package::testing as package_testing;
