//! The Linux side of the chat, built into the daemon so that it opens a conversation's bridge
//! itself (stage2.md, 由 daemon 開 bridge): the bridge's program, sent on its input behind a
//! loader that fits any command line, and the plugin's files, sent in `init`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

macro_rules! guest {
    ($path:literal) => {
        include_str!(concat!("../../../../apps/desktop/guest/claude-gui/", $path))
    };
}

/// What `python3 -I -c` runs: the first line of its input, a JSON string, as its own program.
pub(crate) const BRIDGE_LOADER: &str =
    r#"import json,sys;exec(compile(json.loads(sys.stdin.readline(1<<22)),"bridge","exec"))"#;

/// The guest's files in the order they run as one program, the bridge last: each may use what
/// the ones before it define.
pub(crate) const PROGRAM: [(&str, &str); 9] = [
    ("history.py", guest!("history.py")),
    ("subagents.py", guest!("subagents.py")),
    ("branch.py", guest!("branch.py")),
    ("gitrepo.py", guest!("gitrepo.py")),
    ("worktrees.py", guest!("worktrees.py")),
    ("files.py", guest!("files.py")),
    ("notes.py", guest!("notes.py")),
    ("mcpsources.py", guest!("mcpsources.py")),
    ("bridge.py", guest!("bridge.py")),
];

/// Every file the plugin runs on, by its path in the plugin's folder.
pub(crate) const PLUGIN_FILES: [(&str, &str); 25] = [
    (
        ".claude-plugin/plugin.json",
        guest!("plugin/.claude-plugin/plugin.json"),
    ),
    (
        "hooks/announcements.ts",
        guest!("plugin/hooks/announcements.ts"),
    ),
    ("hooks/approvals.ts", guest!("plugin/hooks/approvals.ts")),
    ("hooks/attention.ts", guest!("plugin/hooks/attention.ts")),
    ("hooks/channel.ts", guest!("plugin/hooks/channel.ts")),
    ("hooks/commands.ts", guest!("plugin/hooks/commands.ts")),
    ("hooks/details.ts", guest!("plugin/hooks/details.ts")),
    ("hooks/effort.ts", guest!("plugin/hooks/effort.ts")),
    ("hooks/expiry.ts", guest!("plugin/hooks/expiry.ts")),
    ("hooks/held.ts", guest!("plugin/hooks/held.ts")),
    ("hooks/hello.ts", guest!("plugin/hooks/hello.ts")),
    ("hooks/hooks.json", guest!("plugin/hooks/hooks.json")),
    ("hooks/journal.ts", guest!("plugin/hooks/journal.ts")),
    ("hooks/mcp.ts", guest!("plugin/hooks/mcp.ts")),
    ("hooks/model.ts", guest!("plugin/hooks/model.ts")),
    ("hooks/modes.ts", guest!("plugin/hooks/modes.ts")),
    ("hooks/monitor.ts", guest!("plugin/hooks/monitor.ts")),
    ("hooks/printed.ts", guest!("plugin/hooks/printed.ts")),
    ("hooks/register.ts", guest!("plugin/hooks/register.ts")),
    ("hooks/renewal.tsx", guest!("plugin/hooks/renewal.tsx")),
    ("hooks/sessions.ts", guest!("plugin/hooks/sessions.ts")),
    ("hooks/suggest.ts", guest!("plugin/hooks/suggest.ts")),
    ("hooks/tasks.ts", guest!("plugin/hooks/tasks.ts")),
    ("hooks/tools.ts", guest!("plugin/hooks/tools.ts")),
    ("hooks/worktree.ts", guest!("plugin/hooks/worktree.ts")),
];

static SOURCE: LazyLock<String> = LazyLock::new(|| {
    PROGRAM
        .iter()
        .map(|(_, text)| *text)
        .collect::<Vec<_>>()
        .join("\n")
});

/// The bridge's whole program, as `BRIDGE_SOURCE` joins it.
pub(crate) fn bridge_source() -> &'static str {
    &SOURCE
}

pub(crate) fn plugin_files() -> BTreeMap<String, String> {
    PLUGIN_FILES
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn guest_folder() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/guest/claude-gui")
    }

    fn names(folder: &Path, keep: impl Fn(&str, &str) -> bool) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_type().unwrap().is_file())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| keep(name, &std::fs::read_to_string(folder.join(name)).unwrap()))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_program_is_every_guest_file_that_is_not_a_test_in_the_order_its_tests_run_it() {
        let folder = guest_folder();
        let sent = names(&folder, |name, text| {
            name.ends_with(".py")
                && !name.starts_with("test_")
                && !text.lines().any(|line| line == "import unittest")
        });
        let mut program: Vec<String> = PROGRAM.iter().map(|(name, _)| (*name).to_owned()).collect();
        let order = program.clone();
        program.sort();
        assert_eq!(sent, program);
        let scratch = std::fs::read_to_string(folder.join("scratch_repos.py")).unwrap();
        let parts = scratch
            .lines()
            .find_map(|line| line.strip_prefix("PARTS = ("))
            .unwrap();
        let parts: Vec<String> = parts
            .trim_end_matches(')')
            .split(',')
            .map(|part| part.trim().trim_matches('"').to_owned())
            .filter(|part| !part.is_empty())
            .collect();
        assert_eq!(parts, order);
        for (name, text) in PROGRAM {
            assert_eq!(text, std::fs::read_to_string(folder.join(name)).unwrap());
        }
        assert_eq!(
            bridge_source()
                .matches("\nif __name__ == \"__main__\":\n")
                .count(),
            1
        );
    }

    #[test]
    fn the_plugin_is_every_file_of_its_hooks_folder_and_its_manifest() {
        let plugin = guest_folder().join("plugin");
        let hooks: Vec<String> = names(&plugin.join("hooks"), |_, _| true)
            .into_iter()
            .map(|name| format!("hooks/{name}"))
            .collect();
        let shipped: Vec<String> = plugin_files()
            .into_keys()
            .filter(|path| path.starts_with("hooks/"))
            .collect();
        assert_eq!(shipped, hooks);
        for (path, text) in PLUGIN_FILES {
            assert_eq!(
                text,
                std::fs::read_to_string(plugin.join(path)).unwrap(),
                "{path}"
            );
        }
    }

    #[test]
    fn the_loader_fits_a_command_line_and_the_program_one_line() {
        assert!(BRIDGE_LOADER.len() < 256 && !BRIDGE_LOADER.contains('\''));
        let line = cm_chat::wire::encode_source(bridge_source()).unwrap();
        assert!(line.len() < 1 << 22);
        assert_eq!(line.matches('\n').count(), 1);
    }
}
