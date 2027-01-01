//! The relay's program, built into the daemon as the one for Codex is (`crate::chat::codex`):
//! files of `apps/desktop/guest/agy` and those of the others it shares, sent on its input behind
//! the same loader, then `init`. `assemble.py` puts together the same for its tests.

use std::sync::LazyLock;

use serde::Serialize;
use serde_json::Value;

use crate::chat::codex::program as codex;
use crate::chat::handle::RoleSpec;
use crate::chat::runner::config::{WorktreeBase, WorktreeLaunch};

macro_rules! guest {
    ($path:literal) => {
        (
            $path,
            include_str!(concat!("../../../../../apps/desktop/guest/agy/", $path)),
        )
    };
}

/// The guest's files in the order they run as one program, the relay last: each may use what
/// the ones before it define.
const PROGRAM: [(&str, &str); 15] = [
    guest!("../claude-gui/gitrepo.py"),
    guest!("../claude-gui/worktrees.py"),
    guest!("../claude-gui/files.py"),
    guest!("../claude-gui/notes.py"),
    guest!("../codex/outbox.py"),
    guest!("../codex/worktrees.py"),
    guest!("wire.py"),
    guest!("masks.py"),
    guest!("trust.py"),
    guest!("processes.py"),
    guest!("beside.py"),
    guest!("spoken.py"),
    guest!("modes.py"),
    guest!("keeper.py"),
    guest!("relay.py"),
];

static SOURCE: LazyLock<String> = LazyLock::new(|| PROGRAM.map(|(_, text)| text).join("\n"));

/// The relay's whole program.
pub(super) fn source() -> &'static str {
    &SOURCE
}

/// What the relay's role is opened with: pipes, no terminal, none of Claude's.
pub(super) fn role() -> RoleSpec {
    codex::role()
}

/// What a relay is opened for.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "wants", rename_all = "camelCase")]
pub(super) enum Wants<'a> {
    /// A program of its own for the conversation; one there may still be of it ends first.
    New(Begin<'a>),
    /// The way back to the one that runs, after the last line that was read of it.
    Join { run: &'a str, read: u64 },
    /// The end of that one, and of all it runs; of whichever there is where nobody heard its name.
    End {
        #[serde(skip_serializing_if = "Option::is_none")]
        run: Option<&'a str>,
    },
    /// Only answers, while no program runs.
    Ask,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Begin<'a> {
    /// The conversation, by `agy`'s own id: nobody else is to have it open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) session: Option<&'a str>,
    /// The folder it went on to work in, where that is not the tab's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) works_in: Option<&'a str>,
    /// The worktree it begins in, opened before the program starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) worktree: Option<Worktree<'a>>,
    /// The person said that it may work in the folder.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) trusts_folder: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Worktree<'a> {
    name: Option<&'a str>,
    base: WorktreeBase,
    is_existing: bool,
}

impl<'a> From<&'a WorktreeLaunch> for Worktree<'a> {
    fn from(launch: &'a WorktreeLaunch) -> Self {
        Self {
            name: launch.name.as_deref(),
            base: launch.base,
            is_existing: launch.is_existing,
        }
    }
}

/// The first two lines a relay is given: its program, then `init`. Each ends with a newline.
/// `chat` is the chat host's id, by which the keeper goes, and `cwd` the tab's folder in Linux.
pub(super) fn opening(chat: &str, cwd: &str, wants: Wants<'_>) -> [String; 2] {
    #[derive(Serialize)]
    struct Init<'a> {
        r#type: &'static str,
        chat: &'a str,
        cwd: &'a str,
        #[serde(flatten)]
        wants: Wants<'a>,
    }
    let init = Init {
        r#type: "init",
        chat,
        cwd,
        wants,
    };
    let init = serde_json::to_value(init).unwrap_or_default();
    [format!("{}\n", Value::from(source())), format!("{init}\n")]
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    #[test]
    fn the_program_and_its_loader_are_the_ones_its_tests_run() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/guest/agy");
        let assembled = std::fs::read_to_string(folder.join("assemble.py")).unwrap();
        let files: Vec<&str> = assembled
            .lines()
            .skip_while(|line| *line != "FILES = (")
            .skip(1)
            .take_while(|line| *line != ")")
            .map(|line| line.trim().trim_end_matches(',').trim_matches('"'))
            .collect();
        assert_eq!(files, PROGRAM.map(|(name, _)| name));
        let loader = format!("LOADER = '{}'", codex::LOADER);
        assert!(assembled.lines().any(|line| line == loader));
        let starts = source().matches("\nif __name__ == \"__main__\":\n");
        assert_eq!(starts.count(), 1);
    }

    fn init(wants: Wants<'_>) -> Value {
        let [program, init] = opening("0123", "/Users/me/app", wants);
        assert_eq!(serde_json::from_str::<Value>(&program).unwrap(), source());
        serde_json::from_str(init.strip_suffix('\n').unwrap()).unwrap()
    }

    #[test]
    fn says_what_it_is_opened_for() {
        let plain = json!({
            "type": "init", "chat": "0123", "cwd": "/Users/me/app", "wants": "new",
        });
        assert_eq!(init(Wants::New(Begin::default())), plain);
        let launch = WorktreeLaunch {
            name: Some("fix".to_owned()),
            base: WorktreeBase::Head,
            is_existing: true,
            ..WorktreeLaunch::default()
        };
        let whole = Begin {
            session: Some("s1"),
            works_in: Some("/Users/me/app/.claude/worktrees/fix"),
            worktree: Some(Worktree::from(&launch)),
            trusts_folder: true,
        };
        let said = init(Wants::New(whole));
        assert_eq!(said["session"], "s1");
        assert_eq!(said["worksIn"], "/Users/me/app/.claude/worktrees/fix");
        let worktree = json!({ "name": "fix", "base": "head", "isExisting": true });
        assert_eq!(said["worktree"], worktree);
        assert_eq!(said["trustsFolder"], true);
        let back = init(Wants::Join { run: "r1", read: 7 });
        assert_eq!(
            (&back["wants"], &back["run"]),
            (&json!("join"), &json!("r1"))
        );
        assert_eq!(back["read"], 7);
        let end = init(Wants::End { run: Some("r1") });
        assert_eq!((&end["wants"], &end["run"]), (&json!("end"), &json!("r1")));
        assert_eq!(init(Wants::End { run: None }).get("run"), None);
        assert_eq!(init(Wants::Ask)["wants"], "ask");
    }
}
