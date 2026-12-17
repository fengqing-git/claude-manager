//! `cm-plugin.json`, the manifest at the root of a plugin (schema 1). The rules are the store's:
//! the JSON Schema's, plus what a schema cannot say (no key twice; no scope, host, placement id,
//! category or file listed twice; no Windows device names). Every problem is reported, in the
//! order of the schema's fields, each as a code and a JSON Pointer.

mod fields;
mod json;
pub mod locate;
pub mod names;
pub mod problem;
#[cfg(test)]
mod tests;
mod version;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

pub use problem::{Code, Detail, MAX_PROBLEMS, Problem};
pub use version::{InvalidVersion, Version};

/// Where the manifest is, in a plugin's folder and in its zips.
pub const FILE: &str = "cm-plugin.json";
pub const SCHEMA: u64 = 1;
/// The plugin API's major version (`claude-manager:plugin@1`).
pub const API: &str = "1";
pub const MAX_BYTES: usize = 64 * 1024;
/// Every localized text may have these languages; `summary` has all four.
pub const LANGUAGES: [&str; 4] = ["zh-TW", "zh-CN", "en", "ja"];
/// What a plugin may ask for. `network` comes with `network.domains`, `storage` with every
/// plugin and `ui` with `ui.placements`, so listing those three is optional. The last four are
/// the [`OFFICIAL_SCOPES`].
pub const SCOPES: [&str; 21] = [
    "accounts.read",
    "accounts.control",
    "chat.read",
    "chat.send",
    "crew.read",
    "crew.write",
    "proxies",
    "folders",
    "mcp",
    "ssh",
    "browser",
    "sharePages",
    "settings",
    "notify",
    "network",
    "storage",
    "ui",
    "sessions.host",
    "windows.linked",
    "ui.floating",
    "backend.token",
];
/// Only for native plugins of the store's own developers.
pub const OFFICIAL_SCOPES: [&str; 4] = [
    "sessions.host",
    "windows.linked",
    "ui.floating",
    "backend.token",
];
/// The first app that says what the [`OFFICIAL_SCOPES`] do before it installs a plugin with one:
/// those before it know the names and leave that out.
pub const OFFICIAL_SCOPES_MIN_APP: Version = Version {
    major: 0,
    minor: 1,
    patch: 61,
};
pub const PLACEMENTS: [&str; 5] = ["sidebar", "settings", "crewPanel", "toolbar", "window"];
/// Where on the screen a floating window may go; `auto` is where the system shows its own.
pub const CORNERS: [&str; 5] = ["auto", "topLeft", "topRight", "bottomLeft", "bottomRight"];
pub const FLOATING_WIDTHS: RangeInclusive<u64> = 240..=640;
pub const FLOATING_HEIGHTS: RangeInclusive<u64> = 80..=480;
pub const CATEGORIES: [&str; 8] = [
    "productivity",
    "chat",
    "accounts",
    "network",
    "developer-tools",
    "data",
    "appearance",
    "collaboration",
];

pub const MAX_NAME_CHARS: usize = 40;
pub const MAX_SUMMARY_CHARS: usize = 80;
pub const MAX_WHY_CHARS: usize = 60;
pub const MAX_TITLE_CHARS: usize = 32;
pub const MAX_SCREENSHOTS: usize = 10;
pub const MIN_CATEGORIES: usize = 1;
pub const MAX_CATEGORIES: usize = 3;
pub const MAX_DOMAINS: usize = 20;
pub const MAX_PLACEMENTS: usize = 10;
/// Skills, commands and agents each.
pub const MAX_ACCOUNT_FILES: usize = 50;

/// Text by language: only keys from [`LANGUAGES`].
pub type Localized = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    App,
    Account,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Account => "account",
        }
    }

    /// The world of the plugin API the component implements.
    pub fn world(self) -> &'static str {
        self.as_str()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    TypeScript,
}

impl Language {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::TypeScript => "typescript",
        }
    }

    /// The lockfile a plugin in this language has at its root.
    pub fn lockfile(self) -> &'static str {
        match self {
            Self::Rust => "Cargo.lock",
            Self::TypeScript => "package-lock.json",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Build {
    /// The Cargo package to build.
    Rust { package: String },
    /// The module the build starts from.
    TypeScript { entry: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permission {
    pub scope: &'static str,
    pub why: Localized,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domain {
    pub host: String,
    pub why: Localized,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub id: String,
    pub place: &'static str,
    /// An HTML file under `ui/`.
    pub entry: String,
    pub title: Localized,
    /// Only on a `window`.
    pub floating: Option<Floating>,
}

/// A page in a small window above all others. The size is the page's alone: Claude Manager adds
/// its own strip above it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Floating {
    pub width: u64,
    pub height: u64,
    /// One of [`CORNERS`].
    pub corner: &'static str,
}

/// What an account plugin gives its account's Claude: `skills/<name>/SKILL.md`, `commands/*.md`
/// and `agents/*.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    pub skills: Vec<String>,
    pub commands: Vec<String>,
    pub agents: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    /// The name in the languages the developer wrote one for; `name` stands in for the rest.
    pub names: Localized,
    pub slug: String,
    pub version: Version,
    pub kind: Kind,
    pub native: bool,
    pub language: Language,
    pub summary: Localized,
    /// Markdown files by language; may be empty.
    pub description: Localized,
    /// A PNG or SVG file under `assets/`.
    pub icon: String,
    pub screenshots: Vec<String>,
    pub categories: Vec<&'static str>,
    pub build: Build,
    pub permissions: Vec<Permission>,
    pub domains: Vec<Domain>,
    pub placements: Vec<Placement>,
    /// Only in account plugins (and then possibly empty).
    pub account: Option<Account>,
    pub min_app: Version,
}

impl Manifest {
    /// Every file the manifest names, with the pointer of the field that names it, in the order
    /// of the schema.
    pub fn files(&self) -> Vec<(String, &str)> {
        let mut files: Vec<(String, &str)> = Vec::new();
        for (language, path) in &self.description {
            files.push((format!("/description/{language}"), path));
        }
        files.push(("/icon".to_owned(), &self.icon));
        for (index, path) in self.screenshots.iter().enumerate() {
            files.push((format!("/screenshots/{index}"), path));
        }
        if let Build::TypeScript { entry } = &self.build {
            files.push(("/build/typescript/entry".to_owned(), entry));
        }
        for (index, placement) in self.placements.iter().enumerate() {
            files.push((format!("/ui/placements/{index}/entry"), &placement.entry));
        }
        if let Some(account) = &self.account {
            for (field, paths) in [
                ("skills", &account.skills),
                ("commands", &account.commands),
                ("agents", &account.agents),
            ] {
                for (index, path) in paths.iter().enumerate() {
                    files.push((format!("/account/{field}/{index}"), path));
                }
            }
        }
        files
    }
}

/// Reads and checks a manifest; every problem found otherwise (at most [`MAX_PROBLEMS`]).
pub fn parse(bytes: &[u8]) -> Result<Manifest, Vec<Problem>> {
    if bytes.len() > MAX_BYTES {
        return Err(vec![Problem::new(Code::TooLarge, "").with(Detail::Count {
            found: bytes.len(),
            max: MAX_BYTES,
        })]);
    }
    let value = json::parse(bytes).map_err(|code| vec![Problem::new(code, "")])?;
    fields::manifest(&value)
}
