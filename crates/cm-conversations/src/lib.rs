//! The rules of an account's conversation view (`docs/conversation-sync.md`), shared by both
//! file servers: which of Claude Code's project folders come live from this computer's
//! conversation library and which stay the account's own, and what the account may not delete
//! there; and how a transcript becomes a row of the account's conversation list. Pure: callers
//! do the file system work, except in [`history`], which reads a closed conversation's
//! transcript on this computer as the chat contract's items, and in [`Judge`], which follows
//! where a conversation's working directory leads and looks for the folders a project code could
//! be of.

use std::io::{BufRead, BufReader, Read};

use serde::{Deserialize, Serialize};

mod begun;
mod code;
#[cfg(target_os = "macos")]
mod follow;
pub mod history;
mod launch;
#[cfg(target_os = "macos")]
mod mounts;
mod opening;
mod place;
mod project;
mod prompt;
mod records;
mod standing;
mod tags;
mod title;
mod transcript;

pub use launch::Launch;
pub use opening::command_title;
pub use place::Place;
pub use project::{Project, RECHECK};
pub use prompt::person_prompt;
pub use records::{Said, Source, Stamp, nanoseconds};
pub use standing::{Hidden, Judge, Standing, Verdict};
pub use title::{MAX_TITLE, MAX_TITLE_SCAN, PromptTitle, prompt_title};
pub use transcript::{HEAD_SCAN, MAX_CWD, TAIL_SCAN, Titles, Transcript, TranscriptScan, one_line};

/// Longest project code Claude Code writes in full; longer ones are cut and get a hash.
const MAX_KEY: usize = 200;

/// Claude Code's project code for a working directory: every UTF-16 unit that is not an ASCII
/// letter or digit becomes `-`; past 200 characters, the first 200 and a base-36 hash.
pub fn project_key(path: &str) -> String {
    let replaced = replaced(path);
    if replaced.len() <= MAX_KEY {
        return replaced;
    }
    let hash = path.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    });
    let mut value = i64::from(hash).unsigned_abs();
    let mut digits = Vec::new();
    while value > 0 {
        let digit = usize::try_from(value % 36).unwrap_or(0);
        digits.push(char::from(b"0123456789abcdefghijklmnopqrstuvwxyz"[digit]));
        value /= 36;
    }
    if digits.is_empty() {
        digits.push('0');
    }
    format!(
        "{}-{}",
        &replaced[..MAX_KEY],
        digits.into_iter().rev().collect::<String>()
    )
}

/// The code of `path` before it is cut.
pub(crate) fn replaced(path: &str) -> String {
    path.encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(byte) if byte.is_ascii_alphanumeric() => char::from(byte),
            _ => '-',
        })
        .collect()
}

/// One shared folder an account may use, as Linux and this computer name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    /// [`project_key`] of `guest_path`.
    pub guest_key: String,
    /// [`project_key`] of `host_path`.
    pub host_key: String,
    /// The folder in Linux, as a conversation started there gives its `cwd`.
    pub guest_path: String,
    /// The folder on this computer, as a conversation started here gives its `cwd`.
    pub host_path: String,
}

impl Folder {
    pub fn new(guest_path: &str, host_path: &str) -> Self {
        Self {
            guest_key: project_key(guest_path),
            host_key: project_key(host_path),
            guest_path: guest_path.to_owned(),
            host_path: host_path.to_owned(),
        }
    }
}

/// Where a first-level name of the view lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// In the library under `host_name`, if it belongs to `folder` (see [`Rules::belongs`]).
    Library { host_name: String, folder: usize },
    /// In the account's own folder, under the same name.
    Private,
}

/// The shared folders one account may use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    pub folders: Vec<Folder>,
}

impl Rules {
    pub fn new(folders: Vec<Folder>) -> Self {
        Self { folders }
    }

    /// Where the project folder Linux calls `name` lives. The longest matching folder wins, so
    /// a shared folder inside another keeps its own name mapping.
    pub fn route(&self, name: &str) -> Route {
        let found = self
            .folders
            .iter()
            .enumerate()
            .filter_map(|(index, folder)| {
                rest_after(name, &folder.guest_key).map(|rest| (index, folder, rest))
            })
            .max_by_key(|(_, folder, _)| folder.guest_key.len());
        match found {
            Some((index, folder, rest)) => Route::Library {
                host_name: format!("{}{rest}", folder.host_key),
                folder: index,
            },
            None => Route::Private,
        }
    }

    /// The name Linux sees for the library's project folder `host_name`, with the folder it
    /// would belong to; `None` for a project outside every shared folder.
    pub fn guest_name(&self, host_name: &str) -> Option<(String, usize)> {
        self.folders
            .iter()
            .enumerate()
            .filter_map(|(index, folder)| {
                rest_after(host_name, &folder.host_key).map(|rest| (index, folder, rest))
            })
            .max_by_key(|(_, folder, _)| folder.host_key.len())
            .map(|(index, folder, rest)| (format!("{}{rest}", folder.guest_key), index))
    }

    /// The name the view shows the library's project folder `host_name` under, with its shared
    /// folder: only when that name leads back to the same folder, so that every library folder
    /// has at most one name. Whether it is shown also takes [`Rules::belongs`].
    pub fn shown_name(&self, host_name: &str) -> Option<(String, usize)> {
        let (name, folder) = self.guest_name(host_name)?;
        let back = Route::Library {
            host_name: host_name.to_owned(),
            folder,
        };
        (self.route(&name) == back).then_some((name, folder))
    }

    /// Whether a conversation started in `cwd` belongs to the folder by how that is written: the
    /// folder itself or anything inside it, the way Linux or this computer writes it. Project
    /// codes are lossy (`/a/b-c` and `/a/b/c` share one), so a library folder is only shown after
    /// its conversations say it belongs ([`Judge`], which also follows links).
    pub fn belongs(&self, folder: usize, cwd: &str) -> bool {
        let Some(folder) = self.folders.get(folder) else {
            return false;
        };
        // `/a/b/../c` starts like the folder and is not in it.
        if cwd
            .split(['/', '\\'])
            .any(|part| part == "." || part == "..")
        {
            return false;
        }
        is_within(cwd, &folder.guest_path, false) || is_within(cwd, &folder.host_path, true)
    }
}

/// `name` itself or what follows `key-` in it.
fn rest_after<'a>(name: &'a str, key: &str) -> Option<&'a str> {
    if key.is_empty() {
        return None;
    }
    let rest = name.strip_prefix(key)?;
    (rest.is_empty() || rest.starts_with('-')).then_some(rest)
}

/// Whether `path` is `folder` or below it. On this computer a Windows path ignores case and
/// takes either separator; a Linux path is compared exactly.
pub(crate) fn is_within(path: &str, folder: &str, is_host: bool) -> bool {
    if folder.is_empty() {
        return false;
    }
    let is_windows = is_host && is_windows_path(folder);
    let normalize = |text: &str| -> String {
        if is_windows {
            text.replace('/', "\\").to_lowercase()
        } else {
            text.to_owned()
        }
    };
    let (path, folder) = (normalize(path), normalize(folder));
    let separator = if is_windows { '\\' } else { '/' };
    let folder = folder.trim_end_matches(separator);
    if folder.is_empty() {
        // The root itself: everything is below it.
        return path.starts_with(separator);
    }
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with(separator))
}

pub(crate) fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || path.starts_with("\\\\")
}

/// Whether removing or replacing `name` through the view is refused in the library: a
/// conversation record (main or a subagent's).
pub fn is_protected(name: &str) -> bool {
    name.ends_with(".jsonl")
}

/// The `<uuid>.jsonl` file name of a conversation's main record, as its session id.
pub fn session_of(name: &str) -> Option<&str> {
    let id = name.strip_suffix(".jsonl")?;
    is_uuid(id).then_some(id)
}

/// A Claude Code session id: a UUID in its usual form, either case.
pub fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if [8, 13, 18, 23].contains(&index) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

/// The working directory of the first record that names one, within the first `limit` bytes.
/// Damaged or foreign lines are skipped.
pub fn transcript_cwd(source: impl Read, limit: u64) -> Option<String> {
    let reader = BufReader::new(source.take(limit));
    for line in reader.split(b'\n') {
        let Ok(line) = line else {
            return None;
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(cwd) = value.get("cwd").and_then(serde_json::Value::as_str)
            && !cwd.is_empty()
        {
            return Some(cwd.to_owned());
        }
    }
    None
}

/// One line of an account's origin log: the conversation it started in the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub session: String,
    /// The library's project folder.
    pub project: String,
    pub account: String,
    /// Unix milliseconds.
    pub at: u64,
}

impl Origin {
    /// The line to append, newline included.
    pub fn line(&self) -> String {
        let mut line = serde_json::to_string(self).unwrap_or_default();
        line.push('\n');
        line
    }
}

/// A Claude Code process with a conversation open, as it registers itself in
/// `~/.claude/sessions/<pid>.json` on its own machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registered {
    pub pid: u32,
    pub session: String,
    /// Answering right now rather than waiting for the person.
    pub busy: bool,
    /// Ending it may cut something off, so the person is asked first: a turn, a question in it to
    /// them (`waiting`), or a command in the background (`shell`). Whatever it does not call
    /// `idle` counts, and one that says nothing, as older Claude Codes do, may be at anything.
    #[serde(default)]
    pub at_work: bool,
    /// The Claude Code of Claude Desktop's Code tab (桌面版) in an account's Linux, as the
    /// account's helper tells by [`DESKTOP_KEY`]; never set for this computer's own.
    #[serde(default)]
    pub desktop: bool,
}

/// What the helper that lists an account's open conversations adds to a registration whose
/// process Claude Desktop started; Claude Code's own registrations never carry it.
pub const DESKTOP_KEY: &str = "cmDesktop";

/// Reads one registration; `None` for anything that is not one.
pub fn registered(json: &[u8]) -> Option<Registered> {
    let value: serde_json::Value = serde_json::from_slice(json).ok()?;
    let pid = u32::try_from(value.get("pid")?.as_u64()?).ok()?;
    let session = value.get("sessionId")?.as_str()?;
    if !is_uuid(session) {
        return None;
    }
    let status = value.get("status").and_then(serde_json::Value::as_str);
    Some(Registered {
        pid,
        session: session.to_owned(),
        busy: status == Some("busy"),
        at_work: status != Some("idle"),
        desktop: value.get(DESKTOP_KEY).and_then(serde_json::Value::as_bool) == Some(true),
    })
}

#[cfg(test)]
mod tests;
