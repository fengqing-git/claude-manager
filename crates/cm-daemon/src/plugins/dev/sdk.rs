//! Finding the SDK a plugin is built with, for `cm-plugin --sdk`. Until the SDK is published,
//! plugins depend on it by path: `claude-manager-plugin = { path = ".../rust/claude-manager-plugin" }`
//! in `Cargo.toml`, `"@claude-manager/plugin": "file:.../ts/plugin"` in `package.json`. The
//! SDK's folder is the one holding `rust/claude-manager-plugin` or `ts/plugin`.

use std::path::{Path, PathBuf};

const RUST_PACKAGE: &str = "claude-manager-plugin";
const TS_PACKAGE: &str = "@claude-manager/plugin";
const RUST_IN_SDK: [&str; 2] = ["rust", "claude-manager-plugin"];
const TS_IN_SDK: [&str; 2] = ["ts", "plugin"];
/// The most of a manifest read.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// What the plugin's manifests say of the SDK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sdk {
    /// The SDK's folder.
    Found(PathBuf),
    /// No path to it: cm-plugin gets it as any other dependency.
    NotByPath,
    /// A path to it that leads to no SDK, as written.
    Missing(String),
}

/// Looks for the SDK the plugin in `folder` depends on by path.
pub(crate) fn find(folder: &Path) -> Sdk {
    let paths = [
        read(&folder.join("Cargo.toml")).and_then(|text| cargo_path(&text)),
        read(&folder.join("package.json")).and_then(|text| npm_path(&text)),
    ];
    let mut missing = None;
    for path in paths.into_iter().flatten() {
        match root_of(&folder.join(&path)) {
            Some(root) => return Sdk::Found(root),
            None => missing = Some(path),
        }
    }
    missing.map_or(Sdk::NotByPath, Sdk::Missing)
}

fn read(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// The SDK's folder, when `package` is one of its two packages.
fn root_of(package: &Path) -> Option<PathBuf> {
    let package = package.canonicalize().ok()?;
    let names: Vec<String> = package
        .components()
        .rev()
        .take(2)
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let is_sdk_package = [RUST_IN_SDK, TS_IN_SDK]
        .iter()
        .any(|[parent, name]| names == [*name, *parent]);
    if !is_sdk_package {
        return None;
    }
    let root = package.parent()?.parent()?.to_path_buf();
    let has_packages = root.join(RUST_IN_SDK[0]).join(RUST_IN_SDK[1]).is_dir()
        || root.join(TS_IN_SDK[0]).join(TS_IN_SDK[1]).is_dir();
    has_packages.then_some(root)
}

/// The `path` of the dependency on the SDK in `Cargo.toml`, inline or as its own table.
fn cargo_path(text: &str) -> Option<String> {
    let mut in_own_table = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            let table = line.trim_matches(|c| c == '[' || c == ']').trim();
            in_own_table = table.rsplit_once('.').is_some_and(|(section, name)| {
                section.ends_with("dependencies") && unquote(name) == RUST_PACKAGE
            });
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = unquote(key.trim());
        if in_own_table && key == "path" {
            return quoted(value);
        }
        if key == RUST_PACKAGE {
            let (_, after) = value.split_once("path")?;
            let (_, after) = after.split_once('=')?;
            return quoted(after);
        }
    }
    None
}

/// The `file:` path of the dependency on the SDK in `package.json`.
fn npm_path(text: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    ["dependencies", "devDependencies"]
        .iter()
        .find_map(|section| json.get(section)?.get(TS_PACKAGE)?.as_str())
        .and_then(|spec| spec.strip_prefix("file:"))
        .map(str::to_owned)
}

fn unquote(text: &str) -> &str {
    text.trim().trim_matches(|c| c == '"' || c == '\'')
}

/// The first quoted string in `text`.
fn quoted(text: &str) -> Option<String> {
    let start = text.find(['"', '\''])?;
    let quote = text[start..].chars().next()?;
    let rest = &text[start + 1..];
    let end = rest.find(quote)?;
    Some(rest[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sdk(root: &Path) {
        std::fs::create_dir_all(root.join("rust/claude-manager-plugin")).unwrap();
        std::fs::create_dir_all(root.join("ts/plugin")).unwrap();
    }

    #[test]
    fn finds_the_sdk_a_rust_plugin_depends_on_by_path() {
        let top = tempfile::tempdir().unwrap();
        sdk(&top.path().join("sdk"));
        let plugin = top.path().join("sdk/examples/quota-alerts");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(
            plugin.join("Cargo.toml"),
            "[package]\nname = \"quota-alerts\"\n\n[dependencies]\nclaude-manager-plugin = { path = \"../../rust/claude-manager-plugin\" }\n",
        )
        .unwrap();
        let root = top.path().join("sdk").canonicalize().unwrap();
        assert_eq!(find(&plugin), Sdk::Found(root));
    }

    #[test]
    fn finds_it_in_a_table_of_its_own_and_for_typescript() {
        let top = tempfile::tempdir().unwrap();
        sdk(&top.path().join("cm-sdk"));
        let rust = top.path().join("rust-plugin");
        std::fs::create_dir_all(&rust).unwrap();
        std::fs::write(
            rust.join("Cargo.toml"),
            "[dependencies.claude-manager-plugin]\nversion = \"0.1\"\npath = '../cm-sdk/rust/claude-manager-plugin'\n",
        )
        .unwrap();
        let root = top.path().join("cm-sdk").canonicalize().unwrap();
        assert_eq!(find(&rust), Sdk::Found(root.clone()));
        let ts = top.path().join("ts-plugin");
        std::fs::create_dir_all(&ts).unwrap();
        std::fs::write(
            ts.join("package.json"),
            r#"{"dependencies":{"@claude-manager/plugin":"file:../cm-sdk/ts/plugin"}}"#,
        )
        .unwrap();
        assert_eq!(find(&ts), Sdk::Found(root));
    }

    #[test]
    fn says_when_a_path_leads_nowhere_or_there_is_none() {
        let top = tempfile::tempdir().unwrap();
        let plugin = top.path().join("plugin");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(
            plugin.join("package.json"),
            r#"{"dependencies":{"@claude-manager/plugin":"file:../gone/ts/plugin"}}"#,
        )
        .unwrap();
        assert_eq!(find(&plugin), Sdk::Missing("../gone/ts/plugin".into()));
        std::fs::write(
            plugin.join("package.json"),
            r#"{"dependencies":{"@claude-manager/plugin":"^0.1.0"}}"#,
        )
        .unwrap();
        assert_eq!(find(&plugin), Sdk::NotByPath);
    }
}
