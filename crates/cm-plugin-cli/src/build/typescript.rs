//! A TypeScript plugin: `npm ci` from the cache `fetch` filled, without the network or any
//! script; `tsc` for the types; then jco builds the component with QuickJS. jco changes the WIT
//! folder it is given and adds what Node's globals need, so it works on a copy of the SDK's WIT
//! and what it adds is caught by the check that follows.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::{Dirs, component};
use crate::fetch::{self, NPM};
use crate::manifest::{Build, Manifest};
use crate::process::{Echo, Run, Runner};
use crate::progress::{Compiler, Sources};
use crate::report::{Finding, Report};
use crate::toolchain::{self, COMPONENTIZE_QJS, JCO, NpmTool, TYPESCRIPT};

/// The SDK's package, whose `wit/` folder the component implements.
const SDK_PACKAGE: &str = "@claude-manager/plugin";

pub(super) fn build(
    manifest: &Manifest,
    dirs: &Dirs,
    output: &Path,
    runner: &Runner,
    sources: &Arc<Sources>,
    report: &mut Report,
) -> bool {
    let Build::TypeScript { entry } = &manifest.build else {
        return false;
    };
    let node = match toolchain::node(runner, &dirs.stage) {
        Ok(node) => node,
        Err(missing) => {
            report.fail(fetch::missing(missing), None);
            return false;
        }
    };
    report.used.node = Some(node.node_version.clone());
    report.used.npm = Some(node.npm_version.clone());
    // Empty settings in place of yours; npm refuses one file for both.
    let user = dirs.target.join("npmrc-user");
    let global = dirs.target.join("npmrc-global");
    if let Err(error) = fs::write(&user, "").and_then(|()| fs::write(&global, "")) {
        report.fail(
            Finding::error("unwritable_folder")
                .arg("folder", dirs.target.display().to_string())
                .arg("error", error.to_string()),
            None,
        );
        return false;
    }
    let install = Run::new(&node.npm, &dirs.stage)
        .args([
            "ci",
            "--offline",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
            "--update-notifier=false",
            "--loglevel=warn",
            "--registry=https://registry.npmjs.org/",
        ])
        .arg("--prefix")
        .arg(&dirs.stage)
        .arg("--cache")
        .arg(dirs.deps.join(NPM))
        .arg("--userconfig")
        .arg(&user)
        .arg("--globalconfig")
        .arg(&global)
        .arg("--logs-dir")
        .arg(dirs.target.join("npm-logs"))
        .echo(Echo::All);
    if !step(runner, &install, "npm_ci_failed", false, report) {
        return false;
    }
    let modules = dirs.stage.join("node_modules");
    for tool in [TYPESCRIPT, JCO, COMPONENTIZE_QJS] {
        let found = installed_version(&modules, tool.name);
        if found.as_deref() != Some(tool.version) {
            report.fail_plugin(
                fetch::missing(toolchain::Missing::NpmTool { tool, found }),
                None,
            );
            return false;
        }
    }
    report.used.typescript = Some(TYPESCRIPT.version.to_owned());
    report.used.jco = Some(JCO.version.to_owned());
    report.used.componentize_qjs = Some(COMPONENTIZE_QJS.version.to_owned());

    let Some(tsc) = bin(&modules, TYPESCRIPT, "tsc") else {
        report.fail(
            Finding::error("npm_ci_failed").arg("name", TYPESCRIPT.name),
            None,
        );
        return false;
    };
    let configs = match tsconfigs(&dirs.stage) {
        Ok(configs) if !configs.is_empty() => configs,
        _ => {
            report.fail_plugin(Finding::error("no_tsconfig").file("tsconfig.json"), None);
            return false;
        }
    };
    for config in configs {
        let check = Run::new(&node.node, &dirs.stage)
            .arg(&tsc)
            .args(["--noEmit", "--pretty", "false", "-p"])
            .arg(&config)
            .echo(Echo::All)
            .diagnostics(Compiler::TypeScript, sources);
        if !step(runner, &check, "typecheck_failed", true, report) {
            return false;
        }
    }

    let wit = dirs.target.join("wit");
    let sdk_wit = modules.join(SDK_PACKAGE).join("wit");
    if let Err(error) = fresh_copy(&sdk_wit, &wit) {
        report.fail_plugin(
            Finding::error("sdk_wit_missing")
                .arg("package", SDK_PACKAGE)
                .arg("error", error.to_string()),
            None,
        );
        return false;
    }
    let Some(jco) = bin(&modules, JCO, "jco") else {
        report.fail(Finding::error("npm_ci_failed").arg("name", JCO.name), None);
        return false;
    };
    let componentize = Run::new(&node.node, &dirs.stage)
        .arg(&jco)
        .arg("componentize")
        .arg(entry)
        .arg("--wit")
        .arg(&wit)
        .args([
            "-n",
            manifest.kind.world(),
            "--backend",
            "qjs",
            "--backend-qjs-stub-wasi",
        ])
        .arg("-o")
        .arg(output)
        .echo(Echo::Quiet);
    let result = runner.run(&componentize);
    // What the plugin's code needs from Node.js is the reason, whatever jco did next.
    let injected = component::injected(&wit);
    if !injected.is_empty() {
        report.findings.extend(injected);
        return false;
    }
    match result {
        Ok(output) if output.success() => true,
        Ok(output) => {
            let text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let log = without_import_notes(&text);
            report.fail_plugin(Finding::error("componentize_failed"), Some(log));
            false
        }
        Err(error) => {
            report.fail(
                Finding::error("componentize_failed").arg("error", error.to_string()),
                None,
            );
            false
        }
    }
}

/// The last lines of what jco wrote, without its notes on the plugin API's imports, which it
/// cannot see while bundling and which are not problems.
fn without_import_notes(text: &str) -> String {
    let mut kept = Vec::new();
    let mut skipping = false;
    for line in text.lines() {
        if line.contains("[UNRESOLVED_IMPORT]") && line.contains("'claude-manager:") {
            skipping = true;
            continue;
        }
        if skipping {
            skipping = !line.trim_end().ends_with('\u{256f}');
            continue;
        }
        kept.push(line);
    }
    while kept.first().is_some_and(|line| line.trim().is_empty()) {
        kept.remove(0);
    }
    kept[kept.len().saturating_sub(40)..].join("\n")
}

/// Runs a step; a failure is the plugin's when `plugins` (its types, its code).
fn step(
    runner: &Runner,
    run: &Run<'_>,
    code: &'static str,
    plugins: bool,
    report: &mut Report,
) -> bool {
    match runner.run(run) {
        Ok(output) if output.success() => true,
        Ok(output) => {
            let finding = Finding::error(code);
            let log = Some(output.tail(40));
            if plugins {
                report.fail_plugin(finding, log);
            } else {
                report.fail(finding, log);
            }
            false
        }
        Err(error) => {
            report.fail(Finding::error(code).arg("error", error.to_string()), None);
            false
        }
    }
}

fn package_json(modules: &Path, name: &str) -> Option<Value> {
    let bytes = fs::read(modules.join(name).join("package.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn installed_version(modules: &Path, name: &str) -> Option<String> {
    package_json(modules, name)?
        .get("version")?
        .as_str()
        .map(str::to_owned)
}

/// The script a package runs as `command`, from its `bin`.
fn bin(modules: &Path, tool: NpmTool, command: &str) -> Option<PathBuf> {
    let json = package_json(modules, tool.name)?;
    let relative = match json.get("bin")? {
        Value::String(path) => path.clone(),
        Value::Object(commands) => commands.get(command)?.as_str()?.to_owned(),
        _ => return None,
    };
    let path = modules.join(tool.name).join(relative);
    path.is_file().then_some(path)
}

/// The TypeScript projects at the root of the plugin: `tsconfig.json`, then `tsconfig.*.json`.
fn tsconfigs(stage: &Path) -> io::Result<Vec<PathBuf>> {
    let mut configs = Vec::new();
    for entry in fs::read_dir(stage)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let is_config =
            name == "tsconfig.json" || (name.starts_with("tsconfig.") && name.ends_with(".json"));
        if is_config {
            configs.push(name);
        }
    }
    configs.sort_by_key(|name| (name != "tsconfig.json", name.clone()));
    if configs.first().map(String::as_str) != Some("tsconfig.json") {
        return Ok(Vec::new());
    }
    Ok(configs.into_iter().map(|name| stage.join(name)).collect())
}

/// Copies the folder `from` (through links) to `to`, which is emptied first.
fn fresh_copy(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        fs::remove_dir_all(to)?;
    }
    copy_dir(from, to)
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        if fs::metadata(&source)?.is_dir() {
            copy_dir(&source, &target)?;
        } else {
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_start_with_tsconfig_json() {
        let dir = tempfile::tempdir().expect("dir");
        for name in [
            "tsconfig.ui.json",
            "tsconfig.json",
            "tsconfigx.json",
            "package.json",
        ] {
            fs::write(dir.path().join(name), "{}").expect("write");
        }
        let configs = tsconfigs(dir.path()).expect("configs");
        let names: Vec<String> = configs
            .iter()
            .map(|path| {
                path.file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["tsconfig.json", "tsconfig.ui.json"]);
        fs::remove_file(dir.path().join("tsconfig.json")).expect("remove");
        assert!(tsconfigs(dir.path()).expect("configs").is_empty());
    }

    #[test]
    fn leaves_out_notes_on_the_plugin_api() {
        let text = "src/a.ts (1:2) [UNRESOLVED_IMPORT] Could not resolve 'claude-manager:plugin/log@1.0.0' in a.ts\n\
            \u{2502} import * as log from \"claude-manager:plugin/log@1.0.0\";\n\
            \u{2500}\u{2500}\u{2500}\u{256f}\n\
            \n\
            src/b.ts (3:1) [UNRESOLVED_IMPORT] Could not resolve 'left-pad' in b.ts\n\
            (jco componentizeCommand) Error: something else";
        assert_eq!(
            without_import_notes(text),
            "src/b.ts (3:1) [UNRESOLVED_IMPORT] Could not resolve 'left-pad' in b.ts\n\
             (jco componentizeCommand) Error: something else"
        );
    }

    #[test]
    fn copies_folders_through_links() {
        let dir = tempfile::tempdir().expect("dir");
        let from = dir.path().join("wit");
        fs::create_dir_all(from.join("deps/x")).expect("dirs");
        fs::write(from.join("world.wit"), "package a:b;").expect("write");
        fs::write(from.join("deps/x/x.wit"), "").expect("write");
        let to = dir.path().join("copy");
        fs::create_dir_all(to.join("stale")).expect("stale");
        fresh_copy(&from, &to).expect("copy");
        assert!(to.join("deps/x/x.wit").is_file());
        assert!(!to.join("stale").exists());
        fs::write(to.join("world.wit"), "changed").expect("write");
        assert_eq!(
            fs::read_to_string(from.join("world.wit")).expect("read"),
            "package a:b;"
        );
    }
}
