//! The guard end to end: real FSEvents on temporary folders, and the real `/usr/bin/git` (the
//! Command Line Tools) where git's behavior matters. A temporary home folder keeps both away
//! from the user's own configuration.
#![allow(clippy::unwrap_used)]

#[cfg(unix)]
mod bursts;
#[cfg(unix)]
mod config;
#[cfg(unix)]
mod git;
#[cfg(unix)]
mod harness;
#[cfg(unix)]
mod hooks;
#[cfg(unix)]
mod links;
