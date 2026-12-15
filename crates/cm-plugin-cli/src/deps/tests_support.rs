//! Plugin folders for tests, next to folders outside them.

use std::fs;
use std::path::PathBuf;

use super::{Deps, Input, check};
use crate::folder;
use crate::manifest::{Build, Kind, Language, Localized, Manifest};
use crate::sdk::Sdk;

pub(crate) fn manifest(language: Language, build: Build) -> Manifest {
    Manifest {
        name: "Plugin".to_owned(),
        names: Localized::new(),
        slug: "plugin".to_owned(),
        version: "1.0.0".parse().expect("version"),
        kind: Kind::App,
        native: false,
        language,
        summary: Localized::new(),
        description: Localized::new(),
        icon: "assets/icon.svg".to_owned(),
        screenshots: Vec::new(),
        categories: vec!["productivity"],
        build,
        permissions: Vec::new(),
        domains: Vec::new(),
        placements: Vec::new(),
        account: None,
        min_app: "0.1.0".parse().expect("version"),
    }
}

/// A plugin in `<temporary folder>/plugin`.
pub(crate) struct Plugin {
    dir: tempfile::TempDir,
    pub manifest: Manifest,
}

impl Plugin {
    fn new(manifest: Manifest) -> Self {
        let dir = tempfile::tempdir().expect("dir");
        fs::create_dir(dir.path().join("plugin")).expect("plugin");
        Self { dir, manifest }
    }

    pub fn rust() -> Self {
        Self::rust_package("plugin")
    }

    pub fn rust_package(name: &str) -> Self {
        Self::new(manifest(
            Language::Rust,
            Build::Rust {
                package: name.to_owned(),
            },
        ))
    }

    pub fn typescript() -> Self {
        Self::new(manifest(
            Language::TypeScript,
            Build::TypeScript {
                entry: "src/main.ts".to_owned(),
            },
        ))
    }

    fn write(&self, path: &str, content: &str) {
        let full = folder::on_disk(self.dir.path(), path);
        fs::create_dir_all(full.parent().expect("parent")).expect("dirs");
        fs::write(full, content).expect("write");
    }

    /// A file of the plugin.
    pub fn file(self, path: &str, content: &str) -> Self {
        self.write(&format!("plugin/{path}"), content);
        self
    }

    /// A file next to the plugin's folder.
    pub fn outside(self, path: &str, content: &str) -> Self {
        self.write(path, content);
        self
    }

    pub fn root(&self) -> PathBuf {
        fs::canonicalize(self.dir.path().join("plugin")).expect("root")
    }

    pub fn sdk(&self, path: &str) -> Sdk {
        Sdk::open(&self.dir.path().join(path)).expect("sdk")
    }

    pub fn text(&self, path: &str) -> String {
        fs::read_to_string(folder::on_disk(&self.root(), path)).expect("text")
    }

    pub fn deps(&self, sdk: Option<&Sdk>) -> Deps {
        let root = self.root();
        let listing = folder::list(&root, &[]).expect("list");
        let read = |path: &str| fs::read(folder::on_disk(&root, path));
        check(&Input {
            root: &root,
            listing: &listing,
            manifest: &self.manifest,
            sdk,
            read: &read,
        })
    }
}

/// Each finding's code and line.
pub(crate) fn codes(deps: &Deps) -> Vec<(String, Option<usize>)> {
    deps.findings
        .iter()
        .map(|finding| (finding.code.to_owned(), finding.line))
        .collect()
}
