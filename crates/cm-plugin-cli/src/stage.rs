//! The source as its zip carries it and as every build works on it: the plugin's files and,
//! with `--sdk`, the SDK's packages in `cm-sdk/` with the paths to them moved there. The
//! plugin's folder itself is never changed; builds work on a copy.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};
use toml_edit::{Document, Item, TableLike};

use crate::deps::{Deps, SdkPath};
use crate::folder::{self, Listing};
use crate::report::{Finding, SdkInfo};
use crate::sdk::{self, Sdk};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Disk(PathBuf),
    Bytes(Vec<u8>),
}

#[derive(Debug, Clone, Default)]
pub struct Staged {
    /// Every file, by its path in the source, in the byte order of the paths.
    pub files: BTreeMap<String, Content>,
    pub sdk: Option<SdkInfo>,
}

impl Staged {
    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        match self.files.get(path) {
            Some(Content::Disk(file)) => fs::read(file),
            Some(Content::Bytes(bytes)) => Ok(bytes.clone()),
            None => Err(io::Error::new(io::ErrorKind::NotFound, path.to_owned())),
        }
    }

    pub fn paths(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    /// Makes `dir` hold these files, writing only those that changed so that builds can reuse
    /// what they did before. Anything else in it goes, but the folders named in `keep` at its
    /// root (where tools install what they need).
    pub fn sync(&self, dir: &Path, keep: &[&str]) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        for (path, content) in &self.files {
            let target = folder::on_disk(dir, path);
            let bytes = match content {
                Content::Disk(file) => fs::read(file)?,
                Content::Bytes(bytes) => bytes.clone(),
            };
            if fs::read(&target).is_ok_and(|old| old == bytes) {
                continue;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            if fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_dir()) {
                fs::remove_dir_all(&target)?;
            }
            fs::write(&target, bytes)?;
        }
        self.prune(dir, "", keep)?;
        Ok(())
    }

    /// Removes what is not staged from `dir`; whether `dir` is left empty.
    fn prune(&self, dir: &Path, prefix: &str, keep: &[&str]) -> io::Result<bool> {
        let mut empty = true;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{prefix}{name}");
            if prefix.is_empty() && keep.contains(&name.as_str()) {
                empty = false;
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if self.prune(&entry.path(), &format!("{path}/"), keep)? {
                    fs::remove_dir(entry.path())?;
                } else {
                    empty = false;
                }
            } else if kind.is_file() && self.files.contains_key(&path) {
                empty = false;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(empty)
    }
}

/// Stages the plugin at `root` with what [`crate::deps::check`] found about it.
pub fn stage(
    root: &Path,
    listing: &Listing,
    deps: &Deps,
    sdk: Option<&Sdk>,
) -> Result<Staged, Finding> {
    let mut staged = Staged::default();
    for file in &listing.files {
        staged.files.insert(
            file.path.clone(),
            Content::Disk(folder::on_disk(root, &file.path)),
        );
    }
    let Some(sdk) = sdk.filter(|_| !deps.sdk_paths.is_empty()) else {
        return Ok(staged);
    };
    if let Some(taken) = staged
        .files
        .keys()
        .find(|path| path.starts_with(&format!("{}/", sdk::FOLDER)))
    {
        return Err(Finding::error("sdk_folder_taken").file(taken.clone()));
    }
    let direct: BTreeSet<String> = deps
        .sdk_paths
        .iter()
        .map(|path| path.place.clone())
        .collect();
    let places = places(sdk, direct)?;
    let mut digests: Vec<(String, [u8; 32])> = Vec::new();
    for place in &places {
        let dir = folder::on_disk(sdk.root(), place);
        let files = sdk::package_files(&dir).map_err(|error| sdk_unreadable(place, &error))?;
        for file in files {
            let in_sdk = format!("{place}/{file}");
            let disk = folder::on_disk(&dir, &file);
            let bytes = fs::read(&disk).map_err(|error| sdk_unreadable(&in_sdk, &error))?;
            digests.push((in_sdk.clone(), Sha256::digest(&bytes).into()));
            staged
                .files
                .insert(format!("{}/{in_sdk}", sdk::FOLDER), Content::Disk(disk));
        }
    }
    let mut by_file: BTreeMap<&str, Vec<&SdkPath>> = BTreeMap::new();
    for path in &deps.sdk_paths {
        by_file.entry(path.file.as_str()).or_default().push(path);
    }
    for (file, paths) in by_file {
        let text = staged
            .read(file)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| Finding::error("sdk_rewrite_failed").file(file.to_owned()))?;
        let rewritten = if file.ends_with(".toml") {
            rewrite_toml(&text, file, &paths)
        } else {
            rewrite_json(&text, file, &paths)
        }
        .ok_or_else(|| Finding::error("sdk_rewrite_failed").file(file.to_owned()))?;
        staged
            .files
            .insert(file.to_owned(), Content::Bytes(rewritten.into_bytes()));
    }
    staged.sdk = Some(SdkInfo {
        hash: sdk::content_hash(digests.iter().map(|(path, digest)| (path.as_str(), digest))),
        files: digests.len(),
        packages: places
            .iter()
            .map(|place| format!("{}/{place}", sdk::FOLDER))
            .collect(),
    });
    Ok(staged)
}

fn sdk_unreadable(path: &str, error: &io::Error) -> Finding {
    Finding::error("sdk_unreadable")
        .file(format!("{}/{path}", sdk::FOLDER))
        .arg("error", error.to_string())
}

/// The SDK's packages the plugin uses, with those they use in turn.
fn places(sdk: &Sdk, direct: BTreeSet<String>) -> Result<BTreeSet<String>, Finding> {
    let mut all = BTreeSet::new();
    let mut pending: Vec<String> = direct.into_iter().collect();
    while let Some(place) = pending.pop() {
        if !all.insert(place.clone()) {
            continue;
        }
        let dir = folder::on_disk(sdk.root(), &place);
        for written in package_paths(&dir) {
            match sdk::inside(sdk.root(), &dir.join(&written)) {
                Some(next) => pending.push(next),
                None => {
                    return Err(Finding::error("sdk_path_outside")
                        .file(format!("{}/{place}", sdk::FOLDER))
                        .arg("path", written));
                }
            }
        }
    }
    Ok(all)
}

/// The paths a package of the SDK depends on to build (development dependencies left out).
fn package_paths(dir: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    if let Some(document) = fs::read_to_string(dir.join("Cargo.toml"))
        .ok()
        .and_then(|text| Document::parse(text).ok())
    {
        let root = document.as_table();
        let mut tables: Vec<&dyn TableLike> = Vec::new();
        for kind in ["dependencies", "build-dependencies", "build_dependencies"] {
            tables.extend(root.get(kind).and_then(Item::as_table_like));
            if let Some(targets) = root.get("target").and_then(Item::as_table_like) {
                for (_, target) in targets.iter() {
                    tables.extend(target.get(kind).and_then(Item::as_table_like));
                }
            }
        }
        for table in tables {
            for (_, spec) in table.iter() {
                if let Some(path) = spec.get("path").and_then(Item::as_str) {
                    paths.push(path.to_owned());
                }
            }
        }
    }
    if let Some(json) = fs::read(dir.join("package.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    {
        for field in ["dependencies", "optionalDependencies", "peerDependencies"] {
            let Some(Value::Object(entries)) = json.get(field) else {
                continue;
            };
            for version in entries.values().filter_map(Value::as_str) {
                if let Some(path) = version
                    .strip_prefix("file:")
                    .or_else(|| version.strip_prefix("link:"))
                {
                    paths.push(path.to_owned());
                }
            }
        }
    }
    paths
}

/// The folder of a file of the source, for paths written in it.
fn folder_of(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn rewrite_toml(text: &str, file: &str, paths: &[&SdkPath]) -> Option<String> {
    let mut spans: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for path in paths {
        let new = sdk::moved(folder_of(file), &path.place);
        spans.push((path.span.clone()?, toml_string(&new)));
    }
    spans.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut out = text.to_owned();
    for (span, literal) in spans {
        out.get(span.clone())?;
        out.replace_range(span, &literal);
    }
    Document::parse(out.clone()).ok()?;
    Some(out)
}

fn toml_string(text: &str) -> String {
    let mut literal = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => literal.push_str("\\\""),
            '\\' => literal.push_str("\\\\"),
            _ => literal.push(character),
        }
    }
    literal.push('"');
    literal
}

fn rewrite_json(text: &str, file: &str, paths: &[&SdkPath]) -> Option<String> {
    let moves: Vec<(String, String)> = paths
        .iter()
        .map(|path| {
            (
                path.written.clone(),
                sdk::moved(folder_of(file), &path.place),
            )
        })
        .collect();
    let out = sdk::rewrite_json_strings(text, |string| {
        for (written, new) in &moves {
            for prefix in ["", "file:", "link:"] {
                let Some(rest) = string.strip_prefix(prefix) else {
                    continue;
                };
                if rest == written {
                    return Some(format!("{prefix}{new}"));
                }
                if let Some(tail) = rest.strip_prefix(written.as_str())
                    && tail.starts_with('/')
                {
                    return Some(format!("{prefix}{new}{tail}"));
                }
            }
        }
        None
    })?;
    serde_json::from_str::<Value>(&out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::deps::tests_support::Plugin;
    use crate::toolchain::NPM_TOOLS;

    fn sdk_files(plugin: Plugin) -> Plugin {
        plugin
            .outside(
                "sdk/rust/claude-manager-plugin/Cargo.toml",
                "[package]\nname = \"claude-manager-plugin\"\n\n[dependencies]\nclaude-manager-plugin-macros = { path = \"../claude-manager-plugin-macros\" }\n\n[dev-dependencies]\ntests = { path = \"../../tests\" }\n",
            )
            .outside("sdk/rust/claude-manager-plugin/src/lib.rs", "pub fn f() {}\n")
            .outside("sdk/rust/claude-manager-plugin/target/x.rlib", "")
            .outside(
                "sdk/rust/claude-manager-plugin-macros/Cargo.toml",
                "[package]\nname = \"claude-manager-plugin-macros\"\n",
            )
            .outside("sdk/rust/claude-manager-plugin-macros/src/lib.rs", "")
            .outside("sdk/ts/plugin/package.json", "{\"name\": \"@claude-manager/plugin\", \"files\": [\"src\"]}")
            .outside("sdk/ts/plugin/src/index.ts", "export {};\n")
            .outside("sdk/ts/plugin/scripts/gen.mjs", "")
    }

    #[test]
    fn a_rust_plugin_carries_the_crates_it_uses() {
        let cargo_toml = "[package]\nname = \"plugin\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[workspace]\n\n[dependencies]\n# The SDK.\nclaude-manager-plugin = { path = \"../sdk/rust/claude-manager-plugin\", features = [] } # here\n";
        let plugin = sdk_files(
            Plugin::rust()
                .file("Cargo.toml", cargo_toml)
                .file("Cargo.lock", "version = 4\n")
                .file("src/lib.rs", ""),
        );
        let sdk = plugin.sdk("sdk");
        let deps = plugin.deps(Some(&sdk));
        assert!(deps.findings.is_empty(), "{:?}", deps.findings);
        let root = plugin.root();
        let listing = folder::list(&root, &[]).expect("list");
        let staged = stage(&root, &listing, &deps, Some(&sdk)).expect("stage");
        assert_eq!(
            staged.paths(),
            [
                "Cargo.lock",
                "Cargo.toml",
                "cm-sdk/rust/claude-manager-plugin-macros/Cargo.toml",
                "cm-sdk/rust/claude-manager-plugin-macros/src/lib.rs",
                "cm-sdk/rust/claude-manager-plugin/Cargo.toml",
                "cm-sdk/rust/claude-manager-plugin/src/lib.rs",
                "src/lib.rs",
            ]
        );
        let rewritten = String::from_utf8(staged.read("Cargo.toml").expect("read")).expect("text");
        assert_eq!(
            rewritten,
            cargo_toml.replace(
                "\"../sdk/rust/claude-manager-plugin\"",
                "\"cm-sdk/rust/claude-manager-plugin\""
            )
        );
        assert_eq!(plugin.text("Cargo.toml"), cargo_toml);
        let info = staged.sdk.clone().expect("sdk");
        assert_eq!(info.files, 4);
        assert_eq!(
            info.packages,
            [
                "cm-sdk/rust/claude-manager-plugin",
                "cm-sdk/rust/claude-manager-plugin-macros",
            ]
        );

        let dir = tempfile::tempdir().expect("dir");
        fs::create_dir_all(dir.path().join("target/x")).expect("dirs");
        fs::write(dir.path().join("stale.rs"), "").expect("write");
        fs::create_dir_all(dir.path().join("old/empty")).expect("dirs");
        staged.sync(dir.path(), &["target"]).expect("sync");
        let synced = folder::list(dir.path(), &[]).expect("list");
        let paths: Vec<&str> = synced.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, staged.paths());
        assert!(dir.path().join("target/x").is_dir());
        assert!(!dir.path().join("old").exists());
    }

    #[test]
    fn a_typescript_plugin_carries_what_npm_would_publish() {
        let mut packages = json!({
            "": {"name": "p", "dependencies": {"@claude-manager/plugin": "file:../sdk/ts/plugin"}},
            "../sdk/ts/plugin": {"name": "@claude-manager/plugin", "version": "0.1.0"},
            "node_modules/@claude-manager/plugin": {"resolved": "../sdk/ts/plugin", "link": true},
        });
        for tool in NPM_TOOLS {
            packages[format!("node_modules/{}", tool.name)] = json!({
                "version": tool.version, "resolved": tool.tarball(), "integrity": tool.integrity,
            });
        }
        let lock =
            serde_json::to_string_pretty(&json!({"lockfileVersion": 3, "packages": packages}))
                .expect("json");
        let package = "{\n  \"name\": \"p\",\n  \"dependencies\": {\n    \"@claude-manager/plugin\": \"file:../sdk/ts/plugin\"\n  }\n}\n";
        let plugin = sdk_files(
            Plugin::typescript()
                .file("package.json", package)
                .file("package-lock.json", &lock)
                .file("src/main.ts", ""),
        );
        let sdk = plugin.sdk("sdk");
        let deps = plugin.deps(Some(&sdk));
        assert!(deps.findings.is_empty(), "{:?}", deps.findings);
        let root = plugin.root();
        let listing = folder::list(&root, &[]).expect("list");
        let staged = stage(&root, &listing, &deps, Some(&sdk)).expect("stage");
        assert_eq!(
            staged.paths(),
            [
                "cm-sdk/ts/plugin/package.json",
                "cm-sdk/ts/plugin/src/index.ts",
                "package-lock.json",
                "package.json",
                "src/main.ts",
            ]
        );
        let package = String::from_utf8(staged.read("package.json").expect("read")).expect("text");
        assert!(package.contains("\"file:cm-sdk/ts/plugin\""), "{package}");
        let lock: Value =
            serde_json::from_slice(&staged.read("package-lock.json").expect("read")).expect("json");
        assert_eq!(lock["packages"]["cm-sdk/ts/plugin"]["version"], "0.1.0");
        assert_eq!(
            lock["packages"]["node_modules/@claude-manager/plugin"]["resolved"],
            "cm-sdk/ts/plugin"
        );
        assert_eq!(
            lock["packages"][""]["dependencies"]["@claude-manager/plugin"],
            "file:cm-sdk/ts/plugin"
        );
        let hash = staged.sdk.expect("sdk").hash;
        let expected = sdk::content_hash([
            (
                "ts/plugin/package.json",
                &Sha256::digest(b"{\"name\": \"@claude-manager/plugin\", \"files\": [\"src\"]}")
                    .into(),
            ),
            (
                "ts/plugin/src/index.ts",
                &Sha256::digest(b"export {};\n").into(),
            ),
        ]);
        assert_eq!(hash, expected);
    }

    #[test]
    fn the_plugin_cannot_have_its_own_sdk_folder() {
        let plugin = sdk_files(
            Plugin::rust()
                .file(
                    "Cargo.toml",
                    "[package]\nname = \"plugin\"\n[lib]\ncrate-type = [\"cdylib\"]\n[workspace]\n[dependencies]\nclaude-manager-plugin = { path = \"../sdk/rust/claude-manager-plugin\" }\n",
                )
                .file("Cargo.lock", "version = 4\n")
                .file("cm-sdk/notes.md", ""),
        );
        let sdk = plugin.sdk("sdk");
        let deps = plugin.deps(Some(&sdk));
        let root = plugin.root();
        let listing = folder::list(&root, &[]).expect("list");
        let refused = stage(&root, &listing, &deps, Some(&sdk)).expect_err("taken");
        assert_eq!(refused.code, "sdk_folder_taken");
    }
}
