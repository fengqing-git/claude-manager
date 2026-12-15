//! The plugin SDK reached by a path, for as long as it is not published on crates.io and npm.
//!
//! A plugin may then depend on the SDK's own packages by a path into a copy of the SDK, as the
//! examples in this repository do. Paths out of a plugin's folder are refused unless
//! `--sdk <folder>` names the SDK, and then only for its packages ([`PACKAGES`]). A source zip
//! carries those packages in `cm-sdk/` and its `Cargo.toml`, `package.json` and
//! `package-lock.json` point there, so the zip builds by itself; the plugin's folder is never
//! changed. Builds work on the same layout, so a plugin builds the same here and from its zip.
//!
//! Once the SDK is published, plugins depend on its releases like on any other package, and this
//! module with the `--sdk` option goes away.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::folder;

/// The SDK's packages: the Rust crates and the npm package.
pub const PACKAGES: [&str; 3] = [
    "claude-manager-plugin",
    "claude-manager-plugin-macros",
    "@claude-manager/plugin",
];
/// Where a source carries the SDK.
pub const FOLDER: &str = "cm-sdk";
/// What a folder holds to be taken for the SDK: at least one of these.
const MARKERS: [&str; 2] = [
    "rust/claude-manager-plugin/Cargo.toml",
    "ts/plugin/package.json",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sdk {
    root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SdkError {
    #[error("the folder does not exist")]
    Missing,
    #[error("the folder is not the plugin SDK")]
    NotSdk,
}

impl Sdk {
    pub fn open(folder: &Path) -> Result<Self, SdkError> {
        let root = fs::canonicalize(folder).map_err(|_| SdkError::Missing)?;
        if !MARKERS
            .iter()
            .any(|marker| folder::on_disk(&root, marker).is_file())
        {
            return Err(SdkError::NotSdk);
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where `target` is in the SDK (`rust/claude-manager-plugin`), when `name` is one of the
    /// SDK's packages and `target` is in the SDK's folder.
    pub fn place(&self, name: &str, target: &Path) -> Option<String> {
        if !PACKAGES.contains(&name) {
            return None;
        }
        inside(&self.root, target)
    }
}

/// `path` (which must exist) relative to `root`, with `/` between names, when it is inside it.
pub fn inside(root: &Path, path: &Path) -> Option<String> {
    let canonical = fs::canonicalize(path).ok()?;
    let relative = canonical.strip_prefix(root).ok()?;
    let names: Option<Vec<&str>> = relative
        .components()
        .map(|component| match component {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    Some(names?.join("/"))
}

/// The files of one SDK package as a source carries it, by their path in the package's folder:
/// what npm would publish of an npm package (its `files`), every source file of a crate; never
/// build output, dependencies, compiled or hidden files.
pub fn package_files(dir: &Path) -> io::Result<Vec<String>> {
    let all: Vec<String> = folder::list(dir, &[])?
        .files
        .into_iter()
        .map(|file| file.path)
        .collect();
    let Some(listed) = npm_files(dir)? else {
        return Ok(all);
    };
    Ok(all
        .into_iter()
        .filter(|path| {
            let lower = path.to_ascii_lowercase();
            path == "package.json"
                || (!path.contains('/')
                    && ["readme", "license", "licence"]
                        .iter()
                        .any(|start| lower.starts_with(start)))
                || listed
                    .iter()
                    .any(|entry| path == entry || path.starts_with(&format!("{entry}/")))
        })
        .collect())
}

/// The plain entries of `files` in an npm package's `package.json`; `None` when it has none, or
/// has patterns, and everything goes.
fn npm_files(dir: &Path) -> io::Result<Option<Vec<String>>> {
    let path = dir.join("package.json");
    if !path.is_file() {
        return Ok(None);
    }
    let json: Value = serde_json::from_slice(&fs::read(&path)?).map_err(io::Error::other)?;
    let Some(entries) = json.get("files").and_then(Value::as_array) else {
        return Ok(None);
    };
    let mut listed = Vec::new();
    for entry in entries {
        let Some(entry) = entry.as_str() else {
            return Ok(None);
        };
        let entry = entry.trim_start_matches("./").trim_end_matches('/');
        if entry.is_empty() || entry.contains(['*', '?', '[', '!']) {
            return Ok(None);
        }
        listed.push(entry.to_owned());
    }
    Ok(Some(listed))
}

/// The SDK content hash: SHA-256 over, for each file of `cm-sdk/` in the byte order of its path
/// there (`rust/claude-manager-plugin/src/lib.rs`), the path in UTF-8, a NUL byte, the lowercase
/// hex SHA-256 of the file and a line feed; written in lowercase hex. An unchanged SDK gives the
/// hash of its release; a changed one is the plugin's own code.
pub fn content_hash<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8; 32])>) -> String {
    let mut sorted: Vec<(&str, &[u8; 32])> = files.into_iter().collect();
    sorted.sort_unstable_by(|one, other| one.0.as_bytes().cmp(other.0.as_bytes()));
    let mut hasher = Sha256::new();
    for (path, digest) in sorted {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(hex(digest).as_bytes());
        hasher.update(b"\n");
    }
    hex(&hasher.finalize())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The path, relative to the folder `from` (a path in the plugin's folder, `""` for its root),
/// of `cm-sdk/<place>`.
pub fn moved(from: &str, place: &str) -> String {
    let depth = from.split('/').filter(|name| !name.is_empty()).count();
    format!("{}{FOLDER}/{place}", "../".repeat(depth))
}

/// Rewrites every JSON string of `text` that `change` answers for, leaving the rest of the
/// text, its spacing and order, as it is.
pub fn rewrite_json_strings(text: &str, change: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = string_end(after)?;
        let literal = &rest[start..start + 1 + end + 1];
        let decoded: String = serde_json::from_str(literal).ok()?;
        match change(&decoded) {
            Some(new) => out.push_str(&serde_json::to_string(&new).ok()?),
            None => out.push_str(literal),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Where the string that starts right after an opening quote ends (the closing quote's index).
fn string_end(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return Some(index),
            _ => {}
        }
    }
    None
}

/// The SDK packages of a plugin and where each is in the SDK.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Used {
    pub places: BTreeSet<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_the_repositorys_sdk_only() {
        let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk");
        let opened = Sdk::open(&sdk).expect("sdk");
        let crate_dir = sdk.join("rust/claude-manager-plugin");
        assert_eq!(
            opened.place("claude-manager-plugin", &crate_dir).as_deref(),
            Some("rust/claude-manager-plugin")
        );
        assert_eq!(opened.place("serde", &crate_dir), None);
        assert_eq!(opened.place("claude-manager-plugin", Path::new("/")), None);
        assert_eq!(
            Sdk::open(Path::new(env!("CARGO_MANIFEST_DIR"))),
            Err(SdkError::NotSdk)
        );
        assert_eq!(Sdk::open(&sdk.join("nothing-here")), Err(SdkError::Missing));
    }

    #[test]
    fn npm_packages_carry_what_npm_would_publish() {
        let ts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/ts/plugin");
        let files = package_files(&ts).expect("files");
        assert!(files.contains(&"package.json".to_owned()));
        assert!(files.contains(&"src/index.ts".to_owned()));
        assert!(files.contains(&"wit/world.wit".to_owned()));
        assert!(
            files.iter().all(|path| !path.starts_with("scripts/")),
            "{files:?}"
        );
        assert!(!files.contains(&"package-lock.json".to_owned()));
    }

    #[test]
    fn the_content_hash_is_fixed() {
        let one = [1_u8; 32];
        let two = [2_u8; 32];
        let hash = content_hash([("b/x", &two), ("a", &one)]);
        assert_eq!(hash, content_hash([("a", &one), ("b/x", &two)]));
        let mut text = String::new();
        text.push_str(&format!("a\0{}\n", hex(&one)));
        text.push_str(&format!("b/x\0{}\n", hex(&two)));
        assert_eq!(hash, hex(&Sha256::digest(text.as_bytes())));
        assert_ne!(hash, content_hash([("a", &two), ("b/x", &one)]));
    }

    #[test]
    fn moved_paths() {
        assert_eq!(moved("", "ts/plugin"), "cm-sdk/ts/plugin");
        assert_eq!(moved("crates/x", "rust/a"), "../../cm-sdk/rust/a");
    }

    #[test]
    fn json_strings_are_rewritten_in_place() {
        let text =
            "{\n  \"a\": \"file:../../ts/plugin\",\n  \"../../ts/plugin\": {\"x\": \"q\\\"\"}\n}\n";
        let out = rewrite_json_strings(text, |s| {
            s.strip_prefix("file:../../ts/plugin")
                .map(|rest| format!("file:cm-sdk/ts/plugin{rest}"))
                .or_else(|| (s == "../../ts/plugin").then(|| "cm-sdk/ts/plugin".to_owned()))
        })
        .expect("json");
        assert_eq!(
            out,
            "{\n  \"a\": \"file:cm-sdk/ts/plugin\",\n  \"cm-sdk/ts/plugin\": {\"x\": \"q\\\"\"}\n}\n"
        );
        assert_eq!(rewrite_json_strings("\"open", |_| None), None);
    }
}
