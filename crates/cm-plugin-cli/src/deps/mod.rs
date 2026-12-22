//! Where a plugin's dependencies come from: crates.io and registry.npmjs.org only, by the
//! lockfile, or a path inside the plugin's folder. With `--sdk`, the SDK's own packages may also
//! come from a path into the SDK (see `sdk`). Settings the build never reads are said to be
//! ignored, so that nobody relies on them, or refused where the store refuses them.

pub mod cargo;
pub mod npm;
#[cfg(test)]
pub(crate) mod tests_support;

use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use crate::folder::{self, Listing};
use crate::manifest::{Language, Manifest};
use crate::report::{Finding, Severity};
use crate::sdk::Sdk;

/// The files rustup reads a toolchain from; the second is the older name.
const TOOLCHAIN_FILES: [&str; 2] = ["rust-toolchain.toml", "rust-toolchain"];

/// A dependency on one of the SDK's packages by a path into the SDK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkPath {
    /// The plugin's file that names the path.
    pub file: String,
    /// The path as written there, from the folder of that file.
    pub written: String,
    /// Where in the SDK it points: `rust/claude-manager-plugin`.
    pub place: String,
    /// In a TOML file: the bytes of the string that holds the path.
    pub span: Option<Range<usize>>,
}

#[derive(Debug, Default)]
pub struct Deps {
    pub findings: Vec<Finding>,
    pub sdk_paths: Vec<SdkPath>,
}

/// What the dependency rules look at.
pub struct Input<'a> {
    /// The plugin's folder, as `fs::canonicalize` gives it.
    pub root: &'a Path,
    pub listing: &'a Listing,
    pub manifest: &'a Manifest,
    pub sdk: Option<&'a Sdk>,
    /// Reads a file of the folder by its path there.
    pub read: &'a dyn Fn(&str) -> std::io::Result<Vec<u8>>,
}

pub fn check(input: &Input<'_>) -> Deps {
    let mut deps = Deps::default();
    unread_settings(input.listing, &mut deps.findings);
    match input.manifest.language {
        Language::Rust => cargo::check(input, &mut deps),
        Language::TypeScript => npm::check(input, &mut deps),
    }
    deps
}

/// Settings of other tools that a plugin's folder may hold and that are never read. Hidden ones
/// are no part of a source, so they are only said to be ignored; a toolchain file is, and the
/// store refuses a plugin that has one in any of its folders.
fn unread_settings(listing: &Listing, findings: &mut Vec<Finding>) {
    for hidden in &listing.hidden {
        let name = hidden.rsplit('/').next().unwrap_or(hidden);
        let code = match name {
            ".cargo" => "cargo_config_ignored",
            ".npmrc" | ".yarnrc" | ".yarnrc.yml" => "npmrc_ignored",
            _ => continue,
        };
        findings.push(Finding::new(code, Severity::Ignored).file(hidden.clone()));
    }
    for file in &listing.files {
        let name = file.path.rsplit('/').next().unwrap_or(&file.path);
        if TOOLCHAIN_FILES.contains(&name) {
            findings.push(
                Finding::error("rust_toolchain_file")
                    .file(file.path.clone())
                    .arg("rust", crate::toolchain::RUST),
            );
        }
    }
}

/// Where a path written in the plugin's file `from` (a path of the folder) points, and whether
/// that is part of the plugin's source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Inside the folder, at this path of it (`""` for the folder itself).
    Inside(String),
    /// Outside the folder, or in a part of it that is not source (hidden, build output).
    Outside(PathBuf),
    Missing(PathBuf),
}

pub fn resolve(root: &Path, from: &str, written: &str) -> Target {
    let base = match from.rsplit_once('/') {
        Some((dir, _)) => folder::on_disk(root, dir),
        None => root.to_path_buf(),
    };
    let joined = base.join(written);
    let Ok(canonical) = std::fs::canonicalize(&joined) else {
        return Target::Missing(joined);
    };
    let Ok(relative) = canonical.strip_prefix(root) else {
        return Target::Outside(canonical);
    };
    let mut names = Vec::new();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Target::Outside(canonical);
        };
        let Some(name) = name.to_str() else {
            return Target::Outside(canonical);
        };
        if folder::is_hidden(name) || folder::is_output(name, true) {
            return Target::Outside(canonical);
        }
        names.push(name);
    }
    Target::Inside(names.join("/"))
}

/// The line of the byte at `offset` in `text`, from 1.
pub fn line_at(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

/// The line where the JSON object key `key` is first written, if it is.
pub fn json_key_line(text: &str, key: &str) -> Option<usize> {
    let quoted = serde_json::to_string(key).ok()?;
    let mut from = 0;
    while let Some(found) = text[from..].find(&quoted) {
        let at = from + found;
        let after = text[at + quoted.len()..].trim_start();
        if after.starts_with(':') {
            return Some(line_at(text, at));
        }
        from = at + quoted.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn lines() {
        assert_eq!(line_at("a\nb\nc", 0), 1);
        assert_eq!(line_at("a\nb\nc", 2), 2);
        assert_eq!(line_at("a\nb\nc", 99), 3);
        let json = "{\n  \"x\": \"\\\"y\\\"\",\n  \"y\" : 1\n}";
        assert_eq!(json_key_line(json, "y"), Some(3));
        assert_eq!(json_key_line(json, "z"), None);
    }

    #[test]
    fn targets() {
        let dir = tempfile::tempdir().expect("dir");
        let root = fs::canonicalize(dir.path()).expect("root");
        for path in [
            "plugin/crates/a",
            "plugin/target/b",
            "plugin/.hidden/c",
            "sdk/x",
        ] {
            fs::create_dir_all(root.join(path)).expect("dirs");
        }
        let plugin = root.join("plugin");
        assert_eq!(
            resolve(&plugin, "Cargo.toml", "crates/a"),
            Target::Inside("crates/a".to_owned())
        );
        assert_eq!(
            resolve(&plugin, "crates/a/Cargo.toml", "../a"),
            Target::Inside("crates/a".to_owned())
        );
        assert_eq!(
            resolve(&plugin, "Cargo.toml", "../sdk/x"),
            Target::Outside(root.join("sdk/x"))
        );
        assert!(matches!(
            resolve(&plugin, "Cargo.toml", "target/b"),
            Target::Outside(_)
        ));
        assert!(matches!(
            resolve(&plugin, "Cargo.toml", ".hidden/c"),
            Target::Outside(_)
        ));
        assert!(matches!(
            resolve(&plugin, "Cargo.toml", "nothing"),
            Target::Missing(_)
        ));
    }
}
