//! What waits to go into a goal's conversation besides its first message (`first`): the line a
//! lead change begins with (the handover line, or the brief a new conversation starts from)
//! and the person's messages that waited in the conversation it left. In
//! `<data>/leads/<goal>.next`, private, until the lead's Claude Code took each in: the run may
//! end, or the daemon stop, before it does.

use std::io::Read;
use std::path::{Path, PathBuf};

use cm_proto::is_goal_id;
use serde::{Deserialize, Serialize};

/// The most a goal's waiting messages are read back.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// The person's messages one goal carries at most; the oldest go first.
const MAX_QUEUED: usize = 32;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pending {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) line: Option<String>,
    /// `line` is the brief of a new conversation that never took it: nothing of it was
    /// written, so it starts again under the same id.
    #[serde(default)]
    pub(super) is_fresh: bool,
    /// The person's messages, oldest first.
    #[serde(default)]
    pub(super) queued: Vec<String>,
}

impl Pending {
    pub(super) fn is_empty(&self) -> bool {
        self.line.is_none() && self.queued.is_empty()
    }

    /// What goes in, in order.
    pub(super) fn texts(&self) -> Vec<String> {
        self.line.iter().chain(&self.queued).cloned().collect()
    }

    /// A lead change begins with `line` now, in place of one that never went in.
    pub(super) fn begin_with(&mut self, line: String, is_fresh: bool) {
        self.line = Some(line);
        self.is_fresh = is_fresh;
    }

    /// The person's `messages` wait too.
    pub(super) fn carry(&mut self, messages: impl IntoIterator<Item = String>) {
        self.queued.extend(messages);
        let extra = self.queued.len().saturating_sub(MAX_QUEUED);
        self.queued.drain(..extra);
    }

    /// `text` went in; whether it was one of these.
    pub(super) fn took(&mut self, text: &str) -> bool {
        if self.line.as_deref() == Some(text) {
            self.line = None;
            self.is_fresh = false;
            return true;
        }
        match self.queued.iter().position(|queued| queued == text) {
            Some(at) => {
                self.queued.remove(at);
                true
            }
            None => false,
        }
    }
}

fn name(goal: &str) -> String {
    format!("{goal}.next")
}

fn file(folder: &Path, goal: &str) -> Option<PathBuf> {
    is_goal_id(goal).then(|| folder.join(name(goal)))
}

/// What waits for `goal`. Blocking.
pub(super) fn read(folder: &Path, goal: &str) -> Pending {
    let Some(path) = file(folder, goal) else {
        return Pending::default();
    };
    let mut bytes = Vec::new();
    let read =
        std::fs::File::open(path).and_then(|file| file.take(MAX_BYTES).read_to_end(&mut bytes));
    match read {
        Ok(_) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            tracing::warn!(goal, %error, "a goal's waiting messages can't be read; they are left out");
            Pending::default()
        }),
        Err(_) => Pending::default(),
    }
}

/// Keeps `pending` for `goal`, removing the file once nothing waits. Blocking.
pub(super) fn keep(folder: &Path, goal: &str, pending: &Pending) {
    let Some(path) = file(folder, goal) else {
        return;
    };
    let kept = if pending.is_empty() {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    } else {
        serde_json::to_vec(pending)
            .map_err(std::io::Error::other)
            .and_then(|bytes| {
                cm_platform::create_private_dir(folder).map_err(std::io::Error::other)?;
                crate::chat_host::files::replace_file(folder, &name(goal), &bytes)
            })
    };
    if let Err(error) = kept {
        tracing::warn!(goal, error = %crate::errors::Chain(&error), "could not keep a goal's waiting messages");
    }
}

/// Removes what waits for goals that are gone. Blocking.
pub(super) fn keep_only(folder: &Path, goals: &[String]) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let goal = name.strip_suffix(".next").unwrap_or_default();
        if is_goal_id(goal) && !goals.iter().any(|kept| kept == goal) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_messages_are_kept_until_each_went_in() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("leads");
        let mut pending = Pending::default();
        pending.begin_with("[Lead handed over] Continue.".into(), false);
        pending.carry(["Also check Safari".to_owned()]);
        keep(&folder, "oabc12", &pending);
        let read_back = read(&folder, "oabc12");
        assert_eq!(read_back, pending);
        assert_eq!(
            read_back.texts(),
            ["[Lead handed over] Continue.", "Also check Safari"]
        );
        pending.begin_with("A brief".into(), true);
        assert_eq!(
            pending.texts()[0],
            "A brief",
            "a new line takes the old one's place"
        );
        assert!(pending.took("A brief"));
        assert!(!pending.is_fresh);
        assert!(!pending.took("A brief"));
        assert!(pending.took("Also check Safari"));
        keep(&folder, "oabc12", &pending);
        assert!(!folder.join("oabc12.next").exists(), "nothing waits");
        keep(&folder, "oxyz99", &read_back);
        keep_only(&folder, &[]);
        assert_eq!(
            read(&folder, "oxyz99"),
            Pending::default(),
            "its goal is gone"
        );
        keep(&folder, "../x", &read_back);
        assert!(!dir.path().join("x.next").exists());
    }

    #[test]
    fn carries_at_most_the_latest_messages() {
        let mut pending = Pending::default();
        pending.carry((0..40).map(|index| format!("m{index}")));
        assert_eq!(pending.queued.len(), MAX_QUEUED);
        assert_eq!(pending.queued[0], "m8");
    }
}
