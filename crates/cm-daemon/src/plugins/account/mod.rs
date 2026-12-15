//! Account-level plugins in their accounts' Claude Code (`docs/account-plugins.md`). Their
//! tools reach a conversation as the MCP server `plugin-<slug>` (`crate::mcp::builtin_plugin`);
//! their skills, commands and agents as a Claude Code plugin of the same name, which the
//! conversation's bridge writes into the account's Linux and `claude` loads with
//! `--plugin-dir`. Both go only to the accounts the plugin is attached to, and only while it is
//! installed and turned on: what [`Plugins`](super::Plugins) runs, with its grant, decides.

mod markdown;
mod package;
#[cfg(test)]
pub(crate) mod testing;
pub(crate) mod tools;
pub(crate) mod untrusted;

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::Timestamp;

pub(crate) use self::package::load;

/// What a conversation's bridge connects to for a plugin's tools: this, then the plugin's id.
pub(crate) const SERVER_PREFIX: &str = "builtin:plugin/";

/// Names of this form are the plugins'; nothing else in a conversation takes one.
pub(crate) const NAME_PREFIX: &str = "plugin-";

/// `plugin-<slug>`: the MCP server's name in a conversation, and the Claude Code plugin's.
pub(crate) fn server_name(slug: &str) -> String {
    format!("{NAME_PREFIX}{slug}")
}

pub(crate) fn server_id(id: &str) -> String {
    format!("{SERVER_PREFIX}{id}")
}

/// A plugin's slug: 3 to 40 lowercase letters and digits, in groups joined by `-`.
pub(crate) fn is_valid_slug(slug: &str) -> bool {
    (3..=40).contains(&slug.len())
        && slug.split('-').all(|group| {
            !group.is_empty()
                && group
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// An account-level plugin's skills, commands and agents, checked by [`load`]: the files of the
/// Claude Code plugin its accounts' conversations load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountText {
    slug: String,
    files: BTreeMap<String, String>,
}

impl AccountText {
    fn new(slug: &str, mut files: BTreeMap<String, String>) -> Self {
        let manifest = serde_json::json!({
            "name": server_name(slug),
            "description": format!(
                "Skills, commands and agents of the third-party plugin {slug}, installed in Claude Manager"
            ),
        });
        files.insert(
            ".claude-plugin/plugin.json".to_owned(),
            manifest.to_string(),
        );
        Self {
            slug: slug.to_owned(),
            files,
        }
    }

    pub(crate) fn slug(&self) -> &str {
        &self.slug
    }

    /// The same files for a plugin that runs as `slug`: one loaded from a folder, apart from
    /// the store plugin of its manifest's slug.
    pub(crate) fn renamed(&self, slug: &str) -> Self {
        let mut files = self.files.clone();
        files.remove(".claude-plugin/plugin.json");
        Self::new(slug, files)
    }

    /// Path in the plugin's folder → text.
    pub(crate) fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }
}

/// An account-level plugin as an account it is attached to gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Offer {
    pub(crate) id: String,
    pub(crate) slug: String,
    pub(crate) version: String,
    /// Since when its program runs; `None` while it starts or waits to start again.
    pub(crate) running_since: Option<Timestamp>,
    pub(crate) text: Option<Arc<AccountText>>,
}

#[cfg(test)]
mod offers_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_loaded_from_a_folder_gives_its_files_under_its_own_name() {
        let files = BTreeMap::from([("skills/a/SKILL.md".to_owned(), "# A".to_owned())]);
        let text = AccountText::new("weather-helper", files).renamed("dev--weather-helper");
        assert_eq!(text.slug(), "dev--weather-helper");
        assert_eq!(text.files()["skills/a/SKILL.md"], "# A");
        let manifest: serde_json::Value =
            serde_json::from_str(&text.files()[".claude-plugin/plugin.json"]).unwrap();
        assert_eq!(manifest["name"], "plugin-dev--weather-helper");
    }

    #[test]
    fn names_servers_after_the_slug_and_checks_slugs() {
        assert_eq!(server_name("weather-helper"), "plugin-weather-helper");
        assert_eq!(server_id("5f0c"), "builtin:plugin/5f0c");
        for slug in ["abc", "weather-helper", "a1-b2-c3"] {
            assert!(is_valid_slug(slug), "{slug}");
        }
        for slug in ["ab", "-abc", "abc-", "a--b", "Abc", "a_b", &"a".repeat(41)] {
            assert!(!is_valid_slug(slug), "{slug}");
        }
    }
}
