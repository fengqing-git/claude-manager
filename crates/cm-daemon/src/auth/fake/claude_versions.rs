//! `claude` in `POST /v1/monitoring/events`, as the backend takes it: each seat's Claude Code
//! version. `claude` must be an array of no more entries than `present`, or the whole request
//! is refused; each entry is exactly `{email, version}` and is checked alone, a bad one being
//! skipped. The version must be `^\d{1,4}\.\d{1,4}\.\d{1,6}([-+.][0-9A-Za-z.-]{1,32})?$` and at
//! most 48 characters, as it is, never trimmed. An entry is taken for an address in that
//! request's `present` that is listed and bound to the caller (the first entry per mailbox).

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use super::failure::Failure;
use super::session::{Caller, checked_email};
use super::state::{State, normalize_email};

const MAX_EMAIL_INPUT: usize = 320;
const MAX_VERSION: usize = 48;

/// A seat's Claude Code version as the fake keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FakeClaudeVersion {
    pub version: String,
    /// How many reports it was taken from.
    pub seen: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Incoming {
    email: String,
    version: String,
}

/// The rule on the list as a whole.
pub(super) fn check(claude: &[Value], present: &[String]) -> Result<(), Failure> {
    if claude.len() > present.len() {
        return Err(Failure::invalid(
            "the request body does not have the expected fields and types",
        ));
    }
    Ok(())
}

/// Takes the valid entries for seats the caller reports.
pub(super) fn take(state: &mut State, caller: &Caller, present: &[String], claude: &[Value]) {
    let present: HashSet<String> = present.iter().map(|email| normalize_email(email)).collect();
    let monitoring = &mut state.monitoring;
    let mut done = HashSet::new();
    for (email, version) in claude.iter().filter_map(parse) {
        let is_taken = present.contains(&email)
            && monitoring.mailboxes.contains(&email)
            && monitoring.bound.get(&email) == Some(&caller.user_id)
            && done.insert(email.clone());
        if !is_taken {
            continue;
        }
        let seen = monitoring
            .claude_versions
            .get(&email)
            .map_or(0, |known| known.seen)
            + 1;
        monitoring
            .claude_versions
            .insert(email, FakeClaudeVersion { version, seen });
    }
}

fn parse(value: &Value) -> Option<(String, String)> {
    let incoming = Incoming::deserialize(value).ok()?;
    if incoming.email.len() > MAX_EMAIL_INPUT || !is_version(&incoming.version) {
        return None;
    }
    Some((checked_email(&incoming.email).ok()?, incoming.version))
}

/// The server's pattern, written out: three runs of ASCII digits and an optional suffix.
fn is_version(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    let is_core = text.len() <= MAX_VERSION
        && digits(bytes, &mut at, 4)
        && dot(bytes, &mut at)
        && digits(bytes, &mut at, 4)
        && dot(bytes, &mut at)
        && digits(bytes, &mut at, 6);
    is_core
        && match bytes.get(at) {
            None => true,
            Some(b'-' | b'+' | b'.') => {
                let tail = &bytes[at + 1..];
                (1..=32).contains(&tail.len())
                    && tail
                        .iter()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
            }
            Some(_) => false,
        }
}

/// A run of 1 to `most` digits at `at`, moving past all of them.
fn digits(bytes: &[u8], at: &mut usize, most: usize) -> bool {
    let start = *at;
    while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
        *at += 1;
    }
    (1..=most).contains(&(*at - start))
}

fn dot(bytes: &[u8], at: &mut usize) -> bool {
    let is_dot = bytes.get(*at) == Some(&b'.');
    *at += 1;
    is_dot
}

impl super::FakeAccountServer {
    /// The Claude Code version the seat last reported, if any.
    pub fn claude_version(&self, email: &str) -> Option<FakeClaudeVersion> {
        self.lock()
            .monitoring
            .claude_versions
            .get(&normalize_email(email))
            .cloned()
    }
}
