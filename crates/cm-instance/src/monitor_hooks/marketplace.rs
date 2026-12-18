//! The chat plugin `cm` as the directory marketplace a monitored seat's managed settings
//! enable, so `cm` reports usage in every Claude Code session (`docs/monitoring-usage.md`).
//! The folder is the one `bridge.py` keeps for organizations (`docs/organizations.md`):
//! the same files, modes and digest, so either of them finds the other's install current.

use std::collections::BTreeMap;

use serde::Deserialize;

/// Where the folder goes; the managed settings name it.
pub(crate) const PATH: &str = "/usr/local/share/cm/marketplace";
/// The marketplace's name in its manifest, and the plugin as the settings enable it.
pub(crate) const NAME: &str = "claude-manager";
pub(crate) const PLUGIN: &str = "cm@claude-manager";

/// `MARKETPLACE_MANIFEST` in `bridge.py`, byte for byte.
pub(crate) const MANIFEST: &str = r#"{
  "name": "claude-manager",
  "owner": { "name": "Claude Manager" },
  "description": "Claude Manager's own plugin. The desktop app rewrites this folder when a Claude tab opens.",
  "plugins": [
    {
      "name": "cm",
      "source": "./cm",
      "description": "Mirrors the session to the desktop chat view."
    }
  ]
}
"#;

macro_rules! plugin_files {
    ($($path:literal),* $(,)?) => {
        [$((
            $path,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../apps/desktop/guest/claude-gui/plugin/",
                $path
            )),
        )),*]
    };
}

/// The plugin as the app ships it, every file a session runs: a test holds this to the folder.
pub(crate) const PLUGIN_FILES: [(&str, &str); 25] = plugin_files![
    ".claude-plugin/plugin.json",
    "hooks/announcements.ts",
    "hooks/approvals.ts",
    "hooks/attention.ts",
    "hooks/channel.ts",
    "hooks/commands.ts",
    "hooks/details.ts",
    "hooks/effort.ts",
    "hooks/expiry.ts",
    "hooks/held.ts",
    "hooks/hello.ts",
    "hooks/hooks.json",
    "hooks/journal.ts",
    "hooks/mcp.ts",
    "hooks/model.ts",
    "hooks/modes.ts",
    "hooks/monitor.ts",
    "hooks/printed.ts",
    "hooks/register.ts",
    "hooks/renewal.tsx",
    "hooks/sessions.ts",
    "hooks/suggest.ts",
    "hooks/tasks.ts",
    "hooks/tools.ts",
    "hooks/worktree.ts",
];

/// What the folder holds, by path: the manifest, and the plugin in `cm/`.
pub(crate) fn tree() -> BTreeMap<String, &'static str> {
    let mut tree = BTreeMap::from([(".claude-plugin/marketplace.json".to_owned(), MANIFEST)]);
    for (path, content) in PLUGIN_FILES {
        tree.insert(format!("cm/{path}"), content);
    }
    tree
}

/// What `helper.py status` reports for the folder this version installs.
pub(crate) fn digest() -> String {
    tree_digest(&tree())
}

/// `entries_digest(tree_entries(tree))` in `helper.py` and `bridge.py`: the SHA-256 of the
/// compact JSON of the sorted `[path, value]` pairs, each folder as `"dir/"` with `null` and
/// each file with the SHA-256 of what it holds.
pub(crate) fn tree_digest<T: AsRef<str>>(tree: &BTreeMap<String, T>) -> String {
    let mut entries: BTreeMap<&str, Option<String>> = BTreeMap::new();
    for (path, content) in tree {
        for (end, _) in path.match_indices('/') {
            entries.insert(&path[..=end], None);
        }
        entries.insert(path, Some(super::digest(content.as_ref())));
    }
    let pairs: Vec<_> = entries.into_iter().collect();
    super::digest(&serde_json::to_string(&pairs).expect("the entries serialize"))
}

/// What the helper did with the folder, as `bridge.py` names the same outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum MarketplaceState {
    Installed,
    Current,
    /// Changed since the last install, and written again.
    Repaired,
    Unavailable,
}

#[cfg(test)]
mod tests;
