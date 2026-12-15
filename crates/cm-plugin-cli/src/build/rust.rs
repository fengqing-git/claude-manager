//! A Rust plugin: `cargo build --release --frozen --target wasm32-wasip3` on the staged source,
//! with the pinned toolchain and the crates `cargo vendor` fetched. Cargo runs from the root of
//! the file system with a Cargo home of its own, so no `.cargo/config.toml` around the plugin or
//! in your home folder takes part; this computer's paths become fixed names in the output.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::Dirs;
use crate::fetch::{self, CARGO};
use crate::manifest::{Build, Manifest};
use crate::process::{Echo, Run, Runner, neutral_dir};
use crate::progress::{Compiler, Sources};
use crate::report::{Finding, Report};
use crate::toolchain::{self, WASM_TARGET};

/// What the staged source is written as.
pub(super) const SOURCE: &str = "/cm-plugin/source";
/// What the paths of this computer are written as in what the build makes.
const REMAPPED: [(&str, &str); 5] = [
    ("home", "/cm-plugin/cargo-home"),
    ("sysroot", "/cm-plugin/rust"),
    ("registry", "/cm-plugin/registry"),
    ("target", "/cm-plugin/target"),
    ("source", SOURCE),
];

pub(super) fn build(
    manifest: &Manifest,
    dirs: &Dirs,
    output: &Path,
    runner: &Runner,
    sources: &Arc<Sources>,
    report: &mut Report,
) -> bool {
    let Build::Rust { package } = &manifest.build else {
        return false;
    };
    let neutral = neutral_dir(&dirs.stage);
    let rust = match toolchain::rust(runner, &neutral) {
        Ok(rust) => rust,
        Err(missing) => {
            report.fail(fetch::missing(missing), None);
            return false;
        }
    };
    report.used.rustc = Some(rust.rustc.clone());
    report.used.cargo = Some(rust.cargo_version.clone());
    let home = dirs.target.join("cargo-home");
    let cargo_target = dirs.target.join("cargo");
    let registry = dirs.deps.join(CARGO);
    if let Err(error) = write_config(&home, &registry) {
        report.fail(
            Finding::error("unwritable_folder")
                .arg("folder", home.display().to_string())
                .arg("error", error.to_string()),
            None,
        );
        return false;
    }
    let mut run = Run::new(&rust.cargo, &neutral)
        .args([
            "build",
            "--release",
            "--frozen",
            "--message-format=json-render-diagnostics",
        ])
        .args(["--target", WASM_TARGET, "--package", package])
        .arg("--manifest-path")
        .arg(dirs.stage.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&cargo_target)
        .env("CARGO_HOME", &home)
        .env("CARGO_TERM_COLOR", "never")
        .env(
            "CARGO_ENCODED_RUSTFLAGS",
            rustflags(&[&home, &rust.sysroot, &registry, &cargo_target, &dirs.stage]),
        )
        .echo(Echo::Errors)
        .diagnostics(Compiler::Rust, sources);
    for (key, value) in toolchain::rust_env() {
        run = run.env(key, value);
    }
    let result = match runner.run(&run) {
        Ok(result) => result,
        Err(error) => {
            report.fail(
                Finding::error("build_failed").arg("error", error.to_string()),
                None,
            );
            return false;
        }
    };
    if !result.success() {
        report.fail_plugin(Finding::error("build_failed"), Some(result.tail(40)));
        return false;
    }
    let Some(wasm) = artifact(&result.stdout, package) else {
        report.fail_plugin(
            Finding::error("not_cdylib")
                .path("/build/rust/package")
                .arg("name", package.clone()),
            None,
        );
        return false;
    };
    if let Err(error) = fs::copy(&wasm, output) {
        report.fail(
            Finding::error("unwritable_folder").arg("error", error.to_string()),
            None,
        );
        return false;
    }
    true
}

/// `--remap-path-prefix` for each of the paths, in the order of [`REMAPPED`]: rustc takes the
/// last that matches, so the deeper paths come later.
fn rustflags(paths: &[&PathBuf]) -> OsString {
    let mut flags = OsString::new();
    for (index, (path, (_, to))) in paths.iter().zip(REMAPPED).enumerate() {
        if index > 0 {
            flags.push("\u{1f}");
        }
        flags.push("--remap-path-prefix=");
        flags.push(path.as_os_str());
        flags.push("=");
        flags.push(to);
    }
    flags
}

/// A Cargo home that takes crates only from the vendored folder and never goes online.
fn write_config(home: &Path, registry: &Path) -> std::io::Result<()> {
    fs::create_dir_all(home)?;
    let mut document = toml_edit::DocumentMut::new();
    document["source"]["crates-io"]["replace-with"] = toml_edit::value("cm-plugin-vendor");
    document["source"]["cm-plugin-vendor"]["directory"] =
        toml_edit::value(registry.to_string_lossy().into_owned());
    document["net"]["offline"] = toml_edit::value(true);
    if let Some(source) = document["source"].as_table_mut() {
        source.set_implicit(true);
    }
    fs::write(home.join("config.toml"), document.to_string())
}

/// The `.wasm` cargo made for the package's library, from its JSON messages.
fn artifact(stdout: &[u8], package: &str) -> Option<PathBuf> {
    let wanted = package.replace('-', "_");
    String::from_utf8_lossy(stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .filter(|message| {
            message["target"]["name"]
                .as_str()
                .map(|name| name.replace('-', "_"))
                == Some(wanted.clone())
        })
        .filter(|message| {
            message["target"]["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind == "cdylib"))
        })
        .flat_map(|message| {
            message["filenames"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|name| name.as_str().map(PathBuf::from))
                .collect::<Vec<_>>()
        })
        .find(|file| {
            file.extension()
                .is_some_and(|extension| extension == "wasm")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_component_in_cargos_messages() {
        let stdout = br#"{"reason":"compiler-artifact","target":{"name":"serde","kind":["lib"]},"filenames":["/t/libserde.rlib"]}
{"reason":"compiler-artifact","target":{"name":"quota_alerts","kind":["cdylib"]},"filenames":["/t/wasm32-wasip3/release/quota_alerts.wasm"]}
{"reason":"build-finished","success":true}"#;
        assert_eq!(
            artifact(stdout, "quota-alerts"),
            Some(PathBuf::from("/t/wasm32-wasip3/release/quota_alerts.wasm"))
        );
        assert_eq!(artifact(stdout, "other"), None);
    }

    #[test]
    fn the_cargo_home_only_knows_the_vendored_crates() {
        let dir = tempfile::tempdir().expect("dir");
        let registry = dir.path().join("deps \"x\"/cargo");
        write_config(dir.path(), &registry).expect("config");
        let text = fs::read_to_string(dir.path().join("config.toml")).expect("read");
        let parsed: toml_edit::DocumentMut = text.parse().expect("toml");
        assert_eq!(
            parsed["source"]["cm-plugin-vendor"]["directory"].as_str(),
            Some(registry.to_string_lossy().as_ref())
        );
        assert_eq!(
            parsed["source"]["crates-io"]["replace-with"].as_str(),
            Some("cm-plugin-vendor")
        );
        assert_eq!(parsed["net"]["offline"].as_bool(), Some(true));
    }

    #[test]
    fn remaps_every_path() {
        let paths: Vec<PathBuf> = ["/h", "/s", "/r", "/t", "/src"]
            .iter()
            .map(PathBuf::from)
            .collect();
        let refs: Vec<&PathBuf> = paths.iter().collect();
        let flags = rustflags(&refs);
        let flags = flags.to_string_lossy();
        let parts: Vec<&str> = flags.split('\u{1f}').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0], "--remap-path-prefix=/h=/cm-plugin/cargo-home");
        assert_eq!(parts[4], "--remap-path-prefix=/src=/cm-plugin/source");
    }
}
