//! The dependencies of a TypeScript plugin: its `package.json` and `package-lock.json`.

use serde_json::{Map, Value};

use super::{Deps, Input, SdkPath, Target, json_key_line, resolve};
use crate::report::{Finding, Severity};
use crate::toolchain::NPM_TOOLS;

pub const MANIFEST: &str = "package.json";
pub const LOCKFILE: &str = "package-lock.json";
/// npm takes this one over `package-lock.json`.
pub const SHRINKWRAP: &str = "npm-shrinkwrap.json";
pub const REGISTRY: &str = "https://registry.npmjs.org/";
const FIELDS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
];
/// The scripts `npm install` and `npm ci` run in the project itself.
const INSTALL_SCRIPTS: [&str; 7] = [
    "preinstall",
    "install",
    "postinstall",
    "prepublish",
    "preprepare",
    "prepare",
    "postprepare",
];

pub(super) fn check(input: &Input<'_>, deps: &mut Deps) {
    if input.listing.has_file(SHRINKWRAP) {
        deps.findings
            .push(Finding::error("shrinkwrap").file(SHRINKWRAP));
    }
    match read(input, MANIFEST) {
        Ok((text, json)) => manifest(input, deps, &text, &json),
        Err(code) => deps.findings.push(Finding::error(code).file(MANIFEST)),
    }
    match read(input, LOCKFILE) {
        Ok((text, json)) => lockfile(input, deps, &text, &json),
        Err("no_package_json") => deps
            .findings
            .push(Finding::error("no_lockfile").file(LOCKFILE).path("")),
        Err(code) => deps.findings.push(Finding::error(code).file(LOCKFILE)),
    }
}

fn read(input: &Input<'_>, path: &str) -> Result<(String, Map<String, Value>), &'static str> {
    if !input.listing.has_file(path) {
        return Err("no_package_json");
    }
    let text = (input.read)(path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or("unreadable_json")?;
    match serde_json::from_str(&text) {
        Ok(Value::Object(object)) => Ok((text, object)),
        _ => Err("unreadable_json"),
    }
}

/// How a version in `package.json` says where a package comes from.
enum Spec<'a> {
    Registry,
    Path(&'a str),
    Git,
    Other,
}

fn spec(value: &str) -> Spec<'_> {
    let value = value.trim();
    for prefix in ["file:", "link:"] {
        if let Some(path) = value.strip_prefix(prefix) {
            return Spec::Path(path);
        }
    }
    if value.starts_with("./") || value.starts_with("../") || value.starts_with('/') {
        return Spec::Path(value);
    }
    let git = ["git+", "git:", "github:", "gitlab:", "bitbucket:", "gist:"];
    if git.iter().any(|prefix| value.starts_with(prefix)) {
        return Spec::Git;
    }
    if value.starts_with("http:") || value.starts_with("https:") || value.contains("://") {
        return Spec::Other;
    }
    if let Some(alias) = value.strip_prefix("npm:") {
        // `npm:name@version`, where the name may start with `@`.
        let version = alias
            .get(1..)
            .and_then(|rest| rest.split_once('@'))
            .map(|(_, version)| version);
        return match version {
            Some(version) if !version.is_empty() => spec(version),
            _ => Spec::Registry,
        };
    }
    // `owner/repository`, GitHub's shorthand.
    let is_shorthand = !value.starts_with('@')
        && value.split('#').next().is_some_and(|repository| {
            let parts: Vec<&str> = repository.split('/').collect();
            parts.len() == 2
                && parts
                    .iter()
                    .all(|part| !part.is_empty() && !part.contains(' '))
        });
    if is_shorthand {
        return Spec::Git;
    }
    if value.contains(':') {
        return Spec::Other;
    }
    Spec::Registry
}

fn manifest(input: &Input<'_>, deps: &mut Deps, text: &str, json: &Map<String, Value>) {
    for field in FIELDS {
        let Some(Value::Object(entries)) = json.get(field) else {
            continue;
        };
        for (name, version) in entries {
            if let Some(version) = version.as_str() {
                dependency(input, deps, text, field, name, version);
            }
        }
    }
    if let Some(overrides) = json.get("overrides") {
        overridden(input, deps, text, "overrides", overrides);
    }
    if let Some(Value::Object(scripts)) = json.get("scripts") {
        let run: Vec<&str> = INSTALL_SCRIPTS
            .into_iter()
            .filter(|name| scripts.contains_key(*name))
            .collect();
        if !run.is_empty() {
            let mut finding = Finding::new("install_scripts_ignored", Severity::Ignored)
                .file(MANIFEST)
                .arg("names", run.join(", "));
            if let Some(line) = json_key_line(text, run[0]) {
                finding = finding.line(line);
            }
            deps.findings.push(finding);
        }
    }
}

fn overridden(input: &Input<'_>, deps: &mut Deps, text: &str, name: &str, value: &Value) {
    match value {
        Value::String(version) if !version.starts_with('$') => {
            dependency(input, deps, text, "overrides", name, version);
        }
        Value::Object(entries) => {
            for (key, value) in entries {
                let name = if key == "." { name } else { key };
                overridden(input, deps, text, name, value);
            }
        }
        _ => {}
    }
}

fn dependency(
    input: &Input<'_>,
    deps: &mut Deps,
    text: &str,
    field: &str,
    name: &str,
    version: &str,
) {
    let finding = |code: &'static str| {
        let mut finding = Finding::error(code)
            .file(MANIFEST)
            .arg("name", name.to_owned())
            .arg("table", field.to_owned());
        if let Some(line) = json_key_line(text, name) {
            finding = finding.line(line);
        }
        finding
    };
    match spec(version) {
        Spec::Registry => {}
        Spec::Git => deps
            .findings
            .push(finding("git_dependency").arg("source", version)),
        Spec::Other => deps
            .findings
            .push(finding("other_source").arg("source", version)),
        Spec::Path(written) => {
            local(
                input,
                deps,
                MANIFEST,
                name,
                written,
                || finding("path_outside"),
                || finding("path_missing"),
            );
        }
    }
}

/// A package from a path: inside the folder, or the SDK's when `--sdk` names it.
fn local(
    input: &Input<'_>,
    deps: &mut Deps,
    file: &str,
    name: &str,
    written: &str,
    outside: impl Fn() -> Finding,
    missing: impl Fn() -> Finding,
) {
    match resolve(input.root, file, written) {
        Target::Inside(_) => {}
        Target::Missing(_) => deps.findings.push(missing().arg("path", written)),
        Target::Outside(target) => match input.sdk.and_then(|sdk| sdk.place(name, &target)) {
            Some(place) => {
                let path = SdkPath {
                    file: file.to_owned(),
                    written: written.trim_end_matches('/').to_owned(),
                    place,
                    span: None,
                };
                if !deps.sdk_paths.contains(&path) {
                    deps.sdk_paths.push(path);
                }
            }
            None => {
                let mut refused = outside().arg("path", written);
                if crate::sdk::PACKAGES.contains(&name) {
                    refused = refused.arg("sdk", name.to_owned());
                }
                deps.findings.push(refused);
            }
        },
    }
}

/// The package a `node_modules/…` key installs.
fn installed_name(key: &str) -> Option<&str> {
    key.rsplit_once("node_modules/").map(|(_, name)| name)
}

fn lockfile(input: &Input<'_>, deps: &mut Deps, text: &str, json: &Map<String, Value>) {
    let version = json.get("lockfileVersion").and_then(Value::as_u64);
    let Some(Value::Object(packages)) = json.get("packages") else {
        deps.findings
            .push(Finding::error("old_lockfile").file(LOCKFILE).arg(
                "version",
                version.map_or_else(String::new, |v| v.to_string()),
            ));
        return;
    };
    if !matches!(version, Some(2 | 3)) {
        deps.findings
            .push(Finding::error("old_lockfile").file(LOCKFILE).arg(
                "version",
                version.map_or_else(String::new, |v| v.to_string()),
            ));
    }
    let mut scripts = Vec::new();
    for (key, entry) in packages {
        if key.is_empty() {
            continue;
        }
        let Value::Object(entry) = entry else {
            continue;
        };
        let line = json_key_line(text, key);
        let at = |code: &'static str, name: &str| {
            let mut finding = Finding::error(code)
                .file(LOCKFILE)
                .arg("name", name.to_owned());
            if let Some(line) = line {
                finding = finding.line(line);
            }
            finding
        };
        let resolved = entry.get("resolved").and_then(Value::as_str);
        let is_link = entry.get("link").and_then(Value::as_bool) == Some(true);
        let installed = installed_name(key);
        if is_link || installed.is_none() {
            // A link to a folder, or the folder itself: the key or `resolved` is its path.
            let written = if is_link {
                resolved.unwrap_or_default()
            } else {
                key
            };
            let name = match installed {
                Some(name) if is_link => name.to_owned(),
                _ => entry
                    .get("name")
                    .and_then(Value::as_str)
                    .map_or_else(|| package_name(input, written), str::to_owned),
            };
            local(
                input,
                deps,
                LOCKFILE,
                &name,
                written,
                || at("path_outside", &name),
                || at("path_missing", &name),
            );
            continue;
        }
        let name = installed.unwrap_or(key);
        if entry.get("hasInstallScript").and_then(Value::as_bool) == Some(true) {
            scripts.push(name.to_owned());
        }
        if entry.get("inBundle").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let has_integrity = entry.get("integrity").and_then(Value::as_str).is_some();
        match resolved {
            Some(url) if url.starts_with(REGISTRY) => {
                if !has_integrity {
                    deps.findings.push(at("no_integrity", name));
                }
            }
            None if has_integrity => {}
            None => deps.findings.push(at("no_integrity", name)),
            Some(url) => match spec(url) {
                Spec::Git => deps
                    .findings
                    .push(at("git_dependency", name).arg("source", url)),
                Spec::Path(written) => {
                    let written = written.to_owned();
                    local(
                        input,
                        deps,
                        LOCKFILE,
                        name,
                        &written,
                        || at("path_outside", name),
                        || at("path_missing", name),
                    );
                }
                Spec::Registry | Spec::Other => deps
                    .findings
                    .push(at("other_source", name).arg("source", url)),
            },
        }
    }
    if !scripts.is_empty() {
        deps.findings.push(
            Finding::new("dependency_scripts_ignored", Severity::Ignored)
                .file(LOCKFILE)
                .arg("names", scripts.join(", ")),
        );
    }
    tools(deps, packages);
}

/// The `name` in the `package.json` of a folder a lockfile points to.
fn package_name(input: &Input<'_>, written: &str) -> String {
    let (Target::Outside(dir) | Target::Missing(dir)) = resolve(input.root, LOCKFILE, written)
    else {
        return String::new();
    };
    std::fs::read(dir.join(MANIFEST))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|json| json.get("name").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default()
}

/// The tools the build runs come from the lockfile: they must be the pinned ones.
fn tools(deps: &mut Deps, packages: &Map<String, Value>) {
    for tool in NPM_TOOLS {
        let entry = packages.get(&format!("node_modules/{}", tool.name));
        let version = entry
            .and_then(|entry| entry.get("version"))
            .and_then(Value::as_str);
        let integrity = entry
            .and_then(|entry| entry.get("integrity"))
            .and_then(Value::as_str);
        if version == Some(tool.version) && integrity == Some(tool.integrity) {
            continue;
        }
        deps.findings.push(
            Finding::error("tool_version")
                .file(LOCKFILE)
                .arg("name", tool.name)
                .arg("pinned", tool.version)
                .arg("found", version.unwrap_or_default()),
        );
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::tests_support::{Plugin, codes};
    use super::*;

    fn lock(extra: Value) -> String {
        let mut packages = json!({
            "": {"name": "p", "version": "1.0.0"},
        });
        for tool in NPM_TOOLS {
            packages[format!("node_modules/{}", tool.name)] = json!({
                "version": tool.version,
                "resolved": tool.tarball(),
                "integrity": tool.integrity,
                "dev": true,
            });
        }
        if let (Value::Object(packages), Value::Object(extra)) = (&mut packages, extra) {
            packages.extend(extra);
        }
        serde_json::to_string_pretty(&json!({
            "name": "p",
            "version": "1.0.0",
            "lockfileVersion": 3,
            "packages": packages,
        }))
        .expect("json")
    }

    fn typescript(package: Value, lockfile: &str) -> Plugin {
        Plugin::typescript()
            .file(
                "package.json",
                &serde_json::to_string_pretty(&package).expect("json"),
            )
            .file("package-lock.json", lockfile)
            .file("src/main.ts", "")
    }

    #[test]
    fn registry_packages_pass() {
        let plugin = typescript(
            json!({"name": "p", "dependencies": {"x": "^1.2.0", "y": "npm:z@1"}}),
            &lock(json!({
                "node_modules/x": {"version": "1.2.3", "resolved": "https://registry.npmjs.org/x/-/x-1.2.3.tgz", "integrity": "sha512-x"},
                "node_modules/x/node_modules/b": {"version": "1.0.0", "inBundle": true},
            })),
        );
        assert_eq!(
            codes(&plugin.deps(None)),
            Vec::<(String, Option<usize>)>::new()
        );
    }

    #[test]
    fn git_and_other_sources_are_refused() {
        let plugin = typescript(
            json!({
                "name": "p",
                "dependencies": {"a": "github:o/a", "b": "o/b#main", "c": "https://example.com/c.tgz"},
                "overrides": {"d": "git+https://example.com/d.git"},
            }),
            &lock(json!({
                "node_modules/a": {"version": "1.0.0", "resolved": "git+ssh://git@github.com/o/a.git#abc"},
                "node_modules/e": {"version": "1.0.0", "resolved": "https://npm.example.com/e/-/e-1.0.0.tgz", "integrity": "sha512-e"},
                "node_modules/f": {"version": "1.0.0", "resolved": "https://registry.npmjs.org/f/-/f-1.0.0.tgz"},
            })),
        );
        let found: Vec<String> = plugin
            .deps(None)
            .findings
            .iter()
            .map(|finding| {
                format!(
                    "{} {}",
                    finding.code,
                    finding.get("name").unwrap_or_default()
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                "git_dependency a",
                "git_dependency b",
                "other_source c",
                "git_dependency d",
                "git_dependency a",
                "other_source e",
                "no_integrity f",
            ]
        );
    }

    #[test]
    fn paths_must_stay_in_the_folder() {
        let plugin = typescript(
            json!({"name": "p", "dependencies": {"in": "file:packages/in", "out": "file:../out", "gone": "./gone"}}),
            &lock(json!({
                "packages/in": {"name": "in", "version": "1.0.0"},
                "node_modules/in": {"resolved": "packages/in", "link": true},
                "../out": {"name": "out", "version": "1.0.0"},
                "node_modules/out": {"resolved": "../out", "link": true},
            })),
        )
        .file("packages/in/package.json", "{\"name\": \"in\"}")
        .outside("out/package.json", "{\"name\": \"out\"}");
        let found: Vec<String> = plugin
            .deps(None)
            .findings
            .iter()
            .map(|finding| {
                format!(
                    "{} {} {}",
                    finding.code,
                    finding.file.as_deref().unwrap_or_default(),
                    finding.get("name").unwrap_or_default()
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                "path_missing package.json gone",
                "path_outside package.json out",
                "path_outside package-lock.json out",
                "path_outside package-lock.json out",
            ]
        );
    }

    #[test]
    fn the_sdk_may_be_reached_by_a_path() {
        let plugin = typescript(
            json!({"name": "p", "dependencies": {"@claude-manager/plugin": "file:../sdk/ts/plugin"}}),
            &lock(json!({
                "../sdk/ts/plugin": {"name": "@claude-manager/plugin", "version": "0.1.0"},
                "node_modules/@claude-manager/plugin": {"resolved": "../sdk/ts/plugin", "link": true},
            })),
        )
        .outside("sdk/ts/plugin/package.json", "{\"name\": \"@claude-manager/plugin\"}");
        let refused = plugin.deps(None);
        assert_eq!(refused.findings.len(), 3, "{:?}", refused.findings);
        assert!(
            refused
                .findings
                .iter()
                .all(|finding| finding.code == "path_outside"
                    && finding.get("sdk") == Some("@claude-manager/plugin"))
        );

        let sdk = plugin.sdk("sdk");
        let deps = plugin.deps(Some(&sdk));
        assert_eq!(codes(&deps), Vec::<(String, Option<usize>)>::new());
        let found: Vec<(&str, &str, &str)> = deps
            .sdk_paths
            .iter()
            .map(|path| {
                (
                    path.file.as_str(),
                    path.written.as_str(),
                    path.place.as_str(),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("package.json", "../sdk/ts/plugin", "ts/plugin"),
                ("package-lock.json", "../sdk/ts/plugin", "ts/plugin"),
            ]
        );
    }

    #[test]
    fn scripts_are_ignored_and_tools_are_pinned() {
        let mut lockfile: Value = serde_json::from_str(&lock(json!({
            "node_modules/n": {"version": "1.0.0", "resolved": "https://registry.npmjs.org/n/-/n-1.0.0.tgz", "integrity": "sha512-n", "hasInstallScript": true},
        })))
        .expect("json");
        lockfile["packages"]["node_modules/typescript"]["version"] = json!("5.9.0");
        let plugin = typescript(
            json!({"name": "p", "scripts": {"build": "x", "postinstall": "y", "prepare": "z"}}),
            &serde_json::to_string(&lockfile).expect("json"),
        )
        .file("npm-shrinkwrap.json", "{}");
        let deps = plugin.deps(None);
        let found: Vec<(&str, Severity)> = deps
            .findings
            .iter()
            .map(|finding| (finding.code, finding.severity))
            .collect();
        assert_eq!(
            found,
            [
                ("shrinkwrap", Severity::Error),
                ("install_scripts_ignored", Severity::Ignored),
                ("dependency_scripts_ignored", Severity::Ignored),
                ("tool_version", Severity::Error),
            ]
        );
        assert_eq!(deps.findings[1].get("names"), Some("postinstall, prepare"));
        assert_eq!(deps.findings[2].get("names"), Some("n"));
        assert_eq!(deps.findings[3].get("found"), Some("5.9.0"));
    }

    #[test]
    fn specs() {
        assert!(matches!(spec("^1"), Spec::Registry));
        assert!(matches!(spec("latest"), Spec::Registry));
        assert!(matches!(spec("@scope/x"), Spec::Registry));
        assert!(matches!(spec("npm:@scope/x@1"), Spec::Registry));
        assert!(matches!(spec("npm:@scope/x"), Spec::Registry));
        assert!(matches!(spec("npm:x@github:o/x"), Spec::Git));
        assert!(matches!(spec("o/x"), Spec::Git));
        assert!(matches!(spec("file:a"), Spec::Path("a")));
        assert!(matches!(spec("../a"), Spec::Path("../a")));
        assert!(matches!(spec("workspace:*"), Spec::Other));
        assert!(matches!(spec("1.0.0 - 2.0.0"), Spec::Registry));
    }
}
