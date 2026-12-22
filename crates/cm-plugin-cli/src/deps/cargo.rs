//! The dependencies of a Rust plugin: every `Cargo.toml` of its folder and its `Cargo.lock`.

use toml_edit::{Document, Item, TableLike};

use super::{Deps, Input, SdkPath, Target, line_at, resolve};
use crate::manifest::Build;
use crate::report::{Finding, Severity};

pub const MANIFEST: &str = "Cargo.toml";
pub const LOCKFILE: &str = "Cargo.lock";
/// crates.io, as Cargo.lock names it.
pub const CRATES_IO: [&str; 2] = [
    "registry+https://github.com/rust-lang/crates.io-index",
    "sparse+https://index.crates.io/",
];
const KINDS: [&str; 5] = [
    "dependencies",
    "dev-dependencies",
    "dev_dependencies",
    "build-dependencies",
    "build_dependencies",
];

pub(super) fn check(input: &Input<'_>, deps: &mut Deps) {
    if !input.listing.has_file(MANIFEST) {
        deps.findings
            .push(Finding::error("no_cargo_toml").file(MANIFEST));
        return;
    }
    let mut packages = Vec::new();
    for file in &input.listing.files {
        let is_manifest = file.path == MANIFEST || file.path.ends_with("/Cargo.toml");
        if !is_manifest {
            continue;
        }
        let Some((text, document)) = read(input, &file.path, &mut deps.findings) else {
            continue;
        };
        if file.path == MANIFEST && document.get("workspace").is_none() {
            deps.findings
                .push(Finding::error("cargo_workspace_missing").file(MANIFEST));
        }
        if let Some(package) = package(&document) {
            packages.push((file.path.clone(), package));
        }
        for (table, entries) in dependency_tables(&document) {
            for (name, item) in entries.iter() {
                dependency(input, deps, &file.path, &text, &table, name, item);
            }
        }
    }
    if let Build::Rust { package: wanted } = &input.manifest.build {
        match packages.iter().find(|(_, package)| package.name == *wanted) {
            None => deps.findings.push(
                Finding::error("rust_package_missing")
                    .path("/build/rust/package")
                    .arg("name", wanted.clone()),
            ),
            Some((file, package)) if !package.is_cdylib => deps.findings.push(
                Finding::error("not_cdylib")
                    .file(file.clone())
                    .path("/build/rust/package")
                    .arg("name", wanted.clone()),
            ),
            Some(_) => {}
        }
    }
    lockfile(input, deps);
}

fn read(
    input: &Input<'_>,
    path: &str,
    findings: &mut Vec<Finding>,
) -> Option<(String, Document<String>)> {
    let unreadable = || Finding::error("unreadable_toml").file(path.to_owned());
    let Ok(bytes) = (input.read)(path) else {
        findings.push(unreadable());
        return None;
    };
    let Ok(text) = String::from_utf8(bytes) else {
        findings.push(unreadable());
        return None;
    };
    match Document::parse(text.clone()) {
        Ok(document) => Some((text, document)),
        Err(error) => {
            let mut finding = unreadable();
            if let Some(span) = error.span() {
                finding = finding.line(line_at(&text, span.start));
            }
            findings.push(finding);
            None
        }
    }
}

struct Package {
    name: String,
    is_cdylib: bool,
}

fn package(document: &Document<String>) -> Option<Package> {
    let name = document.get("package")?.get("name")?.as_str()?.to_owned();
    let is_cdylib = document
        .get("lib")
        .and_then(|lib| lib.get("crate-type").or_else(|| lib.get("crate_type")))
        .and_then(Item::as_array)
        .is_some_and(|types| types.iter().any(|kind| kind.as_str() == Some("cdylib")));
    Some(Package { name, is_cdylib })
}

/// The tables of a manifest that list dependencies, by where they are.
fn dependency_tables(document: &Document<String>) -> Vec<(String, &dyn TableLike)> {
    let mut tables: Vec<(String, &dyn TableLike)> = Vec::new();
    let root = document.as_table();
    for kind in KINDS {
        if let Some(table) = root.get(kind).and_then(Item::as_table_like) {
            tables.push((kind.to_owned(), table));
        }
    }
    if let Some(targets) = root.get("target").and_then(Item::as_table_like) {
        for (cfg, target) in targets.iter() {
            for kind in KINDS {
                if let Some(table) = target.get(kind).and_then(Item::as_table_like) {
                    tables.push((format!("target.{cfg}.{kind}"), table));
                }
            }
        }
    }
    if let Some(table) = root
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(Item::as_table_like)
    {
        tables.push(("workspace.dependencies".to_owned(), table));
    }
    if let Some(patches) = root.get("patch").and_then(Item::as_table_like) {
        for (source, table) in patches.iter() {
            if let Some(table) = table.as_table_like() {
                tables.push((format!("patch.{source}"), table));
            }
        }
    }
    if let Some(table) = root.get("replace").and_then(Item::as_table_like) {
        tables.push(("replace".to_owned(), table));
    }
    tables
}

fn dependency(
    input: &Input<'_>,
    deps: &mut Deps,
    file: &str,
    text: &str,
    table: &str,
    key: &str,
    item: &Item,
) {
    let Some(spec) = item.as_table_like() else {
        return;
    };
    let line = |item: &Item| item.span().map(|span| line_at(text, span.start));
    let finding = |code: &'static str, at: &Item| {
        let mut finding = Finding::error(code)
            .file(file.to_owned())
            .arg("name", key.to_owned())
            .arg("table", table.to_owned());
        if let Some(line) = line(at) {
            finding = finding.line(line);
        }
        finding
    };
    if let Some(git) = spec.get("git") {
        deps.findings
            .push(finding("git_dependency", git).arg("source", git.as_str().unwrap_or_default()));
        return;
    }
    for field in ["registry", "registry-index", "registry_index"] {
        if let Some(registry) = spec.get(field)
            && !(field == "registry" && registry.as_str() == Some("crates-io"))
        {
            deps.findings.push(
                finding("other_source", registry)
                    .arg("source", registry.as_str().unwrap_or_default()),
            );
            return;
        }
    }
    let Some(path_item) = spec.get("path") else {
        return;
    };
    let Some(written) = path_item.as_str() else {
        return;
    };
    let name = spec
        .get("package")
        .and_then(Item::as_str)
        .unwrap_or(key)
        .to_owned();
    match resolve(input.root, file, written) {
        Target::Inside(_) => {}
        Target::Missing(_) => deps
            .findings
            .push(finding("path_missing", path_item).arg("path", written)),
        Target::Outside(target) => {
            let place = input.sdk.and_then(|sdk| sdk.place(&name, &target));
            match place {
                Some(place) => deps.sdk_paths.push(SdkPath {
                    file: file.to_owned(),
                    written: written.to_owned(),
                    place,
                    span: path_item.span(),
                }),
                None => {
                    let mut refused = finding("path_outside", path_item).arg("path", written);
                    if crate::sdk::PACKAGES.contains(&name.as_str()) {
                        refused = refused.arg("sdk", name.clone());
                    }
                    deps.findings.push(refused);
                }
            }
        }
    }
}

fn lockfile(input: &Input<'_>, deps: &mut Deps) {
    if !input.listing.has_file(LOCKFILE) {
        deps.findings
            .push(Finding::error("no_lockfile").file(LOCKFILE).path(""));
        return;
    }
    let Some((text, document)) = read(input, LOCKFILE, &mut deps.findings) else {
        return;
    };
    let Some(packages) = document.get("package").and_then(Item::as_array_of_tables) else {
        return;
    };
    for package in packages.iter() {
        let Some(source) = package.get("source").and_then(Item::as_str) else {
            continue;
        };
        if CRATES_IO.contains(&source) {
            continue;
        }
        let name = package
            .get("name")
            .and_then(Item::as_str)
            .unwrap_or_default();
        let version = package
            .get("version")
            .and_then(Item::as_str)
            .unwrap_or_default();
        let code = if source.starts_with("git+") {
            "git_dependency"
        } else {
            "other_source"
        };
        let mut finding = Finding::new(code, Severity::Error)
            .file(LOCKFILE)
            .arg("name", format!("{name} {version}"))
            .arg("source", source.split('#').next().unwrap_or(source));
        if let Some(span) = package.span() {
            finding = finding.line(line_at(&text, span.start));
        }
        deps.findings.push(finding);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::{Plugin, codes};
    use super::*;

    const LOCK: &str = "version = 4\n\n[[package]]\nname = \"plugin\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"00\"\n";

    fn rust(cargo_toml: &str, lock: &str) -> Plugin {
        Plugin::rust()
            .file("Cargo.toml", cargo_toml)
            .file("Cargo.lock", lock)
            .file("src/lib.rs", "")
    }

    const PACKAGE: &str = "[package]\nname = \"plugin\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[workspace]\n";

    #[test]
    fn registry_dependencies_pass() {
        let plugin = rust(
            &format!(
                "{PACKAGE}\n[dependencies]\nserde = \"1\"\nserde_json = {{ version = \"1\", registry = \"crates-io\" }}\n"
            ),
            LOCK,
        );
        assert_eq!(
            codes(&plugin.deps(None)),
            Vec::<(String, Option<usize>)>::new()
        );
    }

    #[test]
    fn git_and_other_sources_are_refused() {
        let plugin = rust(
            &format!(
                "{PACKAGE}\n[dependencies]\na = {{ git = \"https://example.com/a\" }}\n\n[target.'cfg(unix)'.dev-dependencies]\nb = {{ version = \"1\", registry = \"mine\" }}\n\n[patch.crates-io]\nc = {{ git = \"https://example.com/c\", branch = \"x\" }}\n"
            ),
            &format!(
                "{LOCK}\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\nsource = \"git+https://example.com/a#abc\"\n\n[[package]]\nname = \"b\"\nversion = \"1.0.0\"\nsource = \"sparse+https://crates.example.com/\"\n"
            ),
        );
        assert_eq!(
            codes(&plugin.deps(None)),
            [
                ("git_dependency".to_owned(), Some(12)),
                ("other_source".to_owned(), Some(15)),
                ("git_dependency".to_owned(), Some(18)),
                ("git_dependency".to_owned(), Some(13)),
                ("other_source".to_owned(), Some(18)),
            ]
        );
    }

    #[test]
    fn paths_must_stay_in_the_folder() {
        let plugin = rust(
            &format!(
                "{PACKAGE}members = [\"crates/helper\"]\n\n[dependencies]\nhelper = {{ path = \"crates/helper\" }}\nother = {{ path = \"../other\" }}\ngone = {{ path = \"crates/gone\" }}\nbuilt = {{ path = \"target/built\" }}\n"
            ),
            LOCK,
        )
        .file(
            "crates/helper/Cargo.toml",
            "[package]\nname = \"helper\"\nversion = \"0.1.0\"\n\n[dependencies]\nup = { path = \"../..\" }\n",
        )
        .outside("other/Cargo.toml", "")
        .file("target/built/Cargo.toml", "");
        let deps = plugin.deps(None);
        assert_eq!(
            codes(&deps),
            [
                ("path_outside".to_owned(), Some(14)),
                ("path_missing".to_owned(), Some(15)),
                ("path_outside".to_owned(), Some(16)),
            ]
        );
        assert_eq!(deps.findings[0].get("path"), Some("../other"));
    }

    #[test]
    fn the_package_is_a_cdylib_in_a_workspace_of_its_own() {
        let plugin = rust("[package]\nname = \"plugin\"\nversion = \"0.1.0\"\n", LOCK);
        assert_eq!(
            codes(&plugin.deps(None)),
            [
                ("cargo_workspace_missing".to_owned(), None),
                ("not_cdylib".to_owned(), None),
            ]
        );
        let other = Plugin::rust_package("another")
            .file("Cargo.toml", PACKAGE)
            .file("Cargo.lock", LOCK);
        assert_eq!(
            codes(&other.deps(None)),
            [("rust_package_missing".to_owned(), None)]
        );
        let unlocked = Plugin::rust().file("Cargo.toml", PACKAGE);
        assert_eq!(
            codes(&unlocked.deps(None)),
            [("no_lockfile".to_owned(), None)]
        );
        let broken = rust("[package\nname = 1", LOCK);
        assert_eq!(
            codes(&broken.deps(None)),
            [
                ("unreadable_toml".to_owned(), Some(1)),
                ("rust_package_missing".to_owned(), None),
            ]
        );
    }

    #[test]
    fn the_sdk_may_be_reached_by_a_path() {
        let plugin = rust(
            &format!(
                "{PACKAGE}\n[dependencies]\nclaude-manager-plugin = {{ path = \"../sdk/rust/claude-manager-plugin\" }}\n"
            ),
            LOCK,
        )
        .outside("sdk/rust/claude-manager-plugin/Cargo.toml", "")
        .outside("sdk/ts/plugin/package.json", "{}");
        let refused = plugin.deps(None);
        assert_eq!(codes(&refused), [("path_outside".to_owned(), Some(12))]);
        assert_eq!(
            refused.findings[0].get("sdk"),
            Some("claude-manager-plugin")
        );

        let sdk = plugin.sdk("sdk");
        let deps = plugin.deps(Some(&sdk));
        assert_eq!(codes(&deps), Vec::<(String, Option<usize>)>::new());
        let [path] = deps.sdk_paths.as_slice() else {
            panic!("{:?}", deps.sdk_paths)
        };
        assert_eq!(path.place, "rust/claude-manager-plugin");
        assert_eq!(path.written, "../sdk/rust/claude-manager-plugin");
        let text = plugin.text("Cargo.toml");
        let span = path.span.clone().expect("span");
        assert_eq!(&text[span], "\"../sdk/rust/claude-manager-plugin\"");
    }

    #[test]
    fn settings_of_other_tools_are_ignored() {
        let plugin = rust(PACKAGE, LOCK)
            .file(".cargo/config.toml", "")
            .file("sub/.npmrc", "");
        let deps = plugin.deps(None);
        let ignored: Vec<(&str, Option<&str>)> = deps
            .findings
            .iter()
            .map(|finding| {
                assert_eq!(finding.severity, Severity::Ignored);
                (finding.code, finding.file.as_deref())
            })
            .collect();
        assert_eq!(
            ignored,
            [
                ("cargo_config_ignored", Some(".cargo")),
                ("npmrc_ignored", Some("sub/.npmrc")),
            ]
        );
    }

    #[test]
    fn a_toolchain_file_is_refused_in_any_folder_of_the_source() {
        const CHANNEL: &str = "[toolchain]\nchannel = \"nightly\"\n";
        let plugin = rust(PACKAGE, LOCK)
            .file("rust-toolchain", "nightly\n")
            .file("rust-toolchain.toml", CHANNEL)
            .file("crates/helper/rust-toolchain.toml", CHANNEL)
            .file("target/x/rust-toolchain.toml", CHANNEL)
            .file(".git/rust-toolchain.toml", CHANNEL)
            .file("docs/rust-toolchain.md", "")
            .file("rust-toolchain.toml.txt", "");
        let deps = plugin.deps(None);
        let refused: Vec<(&str, Severity, Option<&str>)> = deps
            .findings
            .iter()
            .map(|finding| (finding.code, finding.severity, finding.file.as_deref()))
            .collect();
        assert_eq!(
            refused,
            [
                "crates/helper/rust-toolchain.toml",
                "rust-toolchain",
                "rust-toolchain.toml",
            ]
            .map(|file| ("rust_toolchain_file", Severity::Error, Some(file)))
        );
    }
}
