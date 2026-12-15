//! `cm-plugin pack`: the store package, `<slug>-<version>.zip`. It holds `cm-plugin.json` as it
//! is, `plugin.wasm`, the pages under `ui/`, the images under `assets/`, the descriptions where
//! they are and, for an account plugin, its `skills/`, `commands/` and `agents/` moved under
//! `account/`. The same files always give the same zip.

use std::collections::{BTreeMap, HashMap};

use crate::account;
use crate::check::Checked;
use crate::folder::{self, Listing};
use crate::manifest::{self, Kind, Manifest, names};
use crate::privacy;
use crate::report::{Finding, Report};
use crate::zip;

/// What a package may be, as the store takes it.
pub const MAX_ZIP: u64 = 50 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 5000;
pub const MAX_UNPACKED: u64 = 4 * MAX_ZIP;
/// The folders that go into a package as they are.
const FOLDERS: [&str; 2] = ["ui", "assets"];

/// Where each file of the package comes from: its path in the plugin's folder, or `None` for
/// the component.
pub fn contents(manifest: &Manifest, listing: &Listing) -> BTreeMap<String, Option<String>> {
    let mut contents = BTreeMap::new();
    contents.insert(manifest::FILE.to_owned(), Some(manifest::FILE.to_owned()));
    contents.insert(crate::build::COMPONENT.to_owned(), None);
    for file in &listing.files {
        let path = &file.path;
        let top = path.split('/').next().unwrap_or_default();
        if path.contains('/') && FOLDERS.contains(&top) {
            contents.insert(path.clone(), Some(path.clone()));
        }
        if manifest.kind == Kind::Account && path.contains('/') && account::FOLDERS.contains(&top) {
            contents.insert(format!("account/{path}"), Some(path.clone()));
        }
    }
    for path in manifest.description.values() {
        if listing.has_file(path) {
            contents.insert(path.clone(), Some(path.clone()));
        }
    }
    contents
}

/// What the store would refuse in a package with these paths.
pub fn path_problems(paths: &[&str]) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut seen: HashMap<String, &str> = HashMap::new();
    for path in paths {
        if !names::is_path(path) {
            findings.push(Finding::error("package_bad_path").file((*path).to_owned()));
            continue;
        }
        let lower = path.to_lowercase();
        if let Some(first) = seen.insert(lower.clone(), path) {
            findings.push(
                Finding::error("package_duplicate")
                    .file((*path).to_owned())
                    .arg("other", first.to_owned()),
            );
        }
    }
    for path in paths {
        let lower = path.to_lowercase();
        let mut prefix = String::new();
        for name in lower.split('/') {
            if !prefix.is_empty() {
                if let Some(file) = seen.get(&prefix) {
                    findings.push(
                        Finding::error("package_duplicate")
                            .file((*path).to_owned())
                            .arg("other", (*file).to_owned()),
                    );
                    break;
                }
                prefix.push('/');
            }
            prefix.push_str(name);
        }
    }
    findings
}

/// Packs what `check` read and `build` made into the package; false when it could not.
pub fn run(
    checked: &Checked,
    component: &[u8],
    out: &std::path::Path,
    report: &mut Report,
) -> bool {
    let Some(manifest) = &checked.manifest else {
        return false;
    };
    let contents = contents(manifest, &checked.listing);
    let paths: Vec<&str> = contents.keys().map(String::as_str).collect();
    let problems = path_problems(&paths);
    if !problems.is_empty() {
        report.findings.extend(problems);
        return false;
    }
    if contents.len() > MAX_ENTRIES {
        report.findings.push(
            Finding::error("too_many_entries")
                .arg("found", contents.len().to_string())
                .arg("max", MAX_ENTRIES.to_string()),
        );
        return false;
    }
    let read = |path: &str| -> std::io::Result<Vec<u8>> {
        match contents.get(path) {
            Some(Some(source)) => std::fs::read(folder::on_disk(&checked.root, source)),
            _ => Ok(component.to_vec()),
        }
    };
    let names: Vec<String> = contents.keys().cloned().collect();
    let zip = match zip::write(&names, read) {
        Ok(zip) => zip,
        Err(error) => {
            report.fail(
                Finding::error("unreadable_file").arg("error", error.to_string()),
                None,
            );
            return false;
        }
    };
    let unpacked: u64 = zip.entries.iter().map(|entry| entry.size).sum();
    if unpacked > MAX_UNPACKED {
        report.findings.push(
            Finding::error("too_big_uncompressed")
                .arg("bytes", unpacked.to_string())
                .arg("max_bytes", MAX_UNPACKED.to_string()),
        );
        return false;
    }
    if zip.bytes.len() as u64 > MAX_ZIP {
        report.findings.push(
            Finding::error("too_large")
                .arg("bytes", zip.bytes.len().to_string())
                .arg("max_bytes", MAX_ZIP.to_string()),
        );
        return false;
    }
    for (path, source) in &contents {
        if let Some(source) = source
            && let Ok(bytes) = std::fs::read(folder::on_disk(&checked.root, source))
        {
            report.findings.extend(privacy::scan(path, &bytes));
        }
    }
    let file = out.join(format!("{}-{}.zip", manifest.slug, manifest.version));
    match zip.save(&file, "package") {
        Ok(artifact) => {
            report.artifacts.push(artifact);
            true
        }
        Err(error) => {
            report.fail(
                Finding::error("unwritable_folder")
                    .arg("folder", out.display().to_string())
                    .arg("error", error.to_string()),
                None,
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deps::tests_support::Plugin;

    #[test]
    fn packages_hold_what_the_app_uses() {
        let mut plugin = Plugin::typescript()
            .file("cm-plugin.json", "{}")
            .file("assets/icon.svg", "")
            .file("assets/.DS_Store", "")
            .file("ui/index.html", "")
            .file("ui/js/app.js", "")
            .file("docs/en.md", "")
            .file("docs/notes.md", "")
            .file("skills/x/SKILL.md", "")
            .file("src/main.ts", "")
            .file("README.md", "");
        plugin
            .manifest
            .description
            .insert("en".to_owned(), "docs/en.md".to_owned());
        let listing = folder::list(&plugin.root(), &[]).expect("list");
        let paths: Vec<String> = contents(&plugin.manifest, &listing).into_keys().collect();
        assert_eq!(
            paths,
            [
                "assets/icon.svg",
                "cm-plugin.json",
                "docs/en.md",
                "plugin.wasm",
                "ui/index.html",
                "ui/js/app.js",
            ]
        );
        plugin.manifest.kind = Kind::Account;
        let account: Vec<String> = contents(&plugin.manifest, &listing).into_keys().collect();
        assert!(account.contains(&"account/skills/x/SKILL.md".to_owned()));
    }

    #[test]
    fn package_paths_differ_in_more_than_case() {
        let found = path_problems(&[
            "assets/Icon.png",
            "assets/icon.png",
            "ui/a",
            "ui/a/b.html",
            "ui/x y.html",
        ]);
        let codes: Vec<(&str, Option<&str>)> = found
            .iter()
            .map(|finding| (finding.code, finding.file.as_deref()))
            .collect();
        assert_eq!(
            codes,
            [
                ("package_duplicate", Some("assets/icon.png")),
                ("package_bad_path", Some("ui/x y.html")),
                ("package_duplicate", Some("ui/a/b.html")),
            ]
        );
    }
}
