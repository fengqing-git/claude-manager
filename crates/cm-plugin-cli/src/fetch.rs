//! `cm-plugin fetch`: the dependencies a build needs, downloaded into a folder without running
//! anything of theirs, so that the build can go without the network. Rust: `cargo fetch` and
//! `cargo vendor`; TypeScript: `npm ci --ignore-scripts` into npm's cache.
//!
//! Downloading goes through your own Cargo and npm settings (mirrors, proxies), since whatever
//! comes is checked against the lockfile's checksums. Builds read none of them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::check::Checked;
use crate::folder;
use crate::manifest::Language;
use crate::process::{Echo, Run, Runner, neutral_dir};
use crate::report::{Artifact, Finding, Report};
use crate::sdk::{content_hash, hex};
use crate::stage::Staged;
use crate::toolchain::{self, Missing};

/// What a folder of dependencies holds, written by `fetch`.
pub const MARKER: &str = "cm-plugin-deps.json";
/// `cargo vendor`'s folder of crates.
pub const CARGO: &str = "cargo";
/// npm's cache.
pub const NPM: &str = "npm";
const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub format: u32,
    pub language: String,
    /// SHA-256 of the lockfile the dependencies are for.
    pub lockfile: String,
    /// For npm, the system and processor packages were picked for (`darwin-arm64`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
}

/// The system and processor as npm names them.
pub fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        "x86" => "ia32",
        other => other,
    };
    format!("{os}-{arch}")
}

/// The marker dependencies for the staged source would have.
pub fn wanted(staged: &Staged, language: Language) -> io::Result<Marker> {
    let lockfile = staged.read(language.lockfile())?;
    Ok(Marker {
        format: FORMAT,
        language: language.as_str().to_owned(),
        lockfile: hex(&Sha256::digest(&lockfile)),
        platform: (language == Language::TypeScript).then(platform),
    })
}

/// The marker of a folder of dependencies, if it has one.
pub fn found(dir: &Path) -> Option<Marker> {
    let bytes = fs::read(dir.join(MARKER)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// A finding for a tool that is not there.
pub fn missing(missing: Missing) -> Finding {
    match missing {
        Missing::Rust => Finding::error("rust_missing"),
        Missing::Toolchain => Finding::error("rust_toolchain_missing"),
        Missing::RustVersion { found } => Finding::error("rust_version").arg("found", found),
        Missing::Target => Finding::error("rust_target_missing"),
        Missing::Node => Finding::error("node_missing"),
        Missing::NodeVersion { found } => Finding::error("node_version").arg("found", found),
        Missing::Npm => Finding::error("npm_missing"),
        Missing::NpmVersion { found } => Finding::error("npm_version").arg("found", found),
        Missing::NpmTool { tool, found } => Finding::error("tool_version")
            .arg("name", tool.name)
            .arg("pinned", tool.version)
            .arg("found", found.unwrap_or_default()),
    }
    .arg("rust", toolchain::RUST)
    .arg("target", toolchain::WASM_TARGET)
    .arg("node", toolchain::MIN_NODE.to_string())
    .arg("npm", toolchain::MIN_NPM.to_string())
}

/// Downloads what the staged source needs into `into`. False when it stopped; the report says why.
pub fn run(checked: &Checked, into: &Path, runner: &Runner, report: &mut Report) -> bool {
    let (Some(manifest), Some(staged)) = (&checked.manifest, &checked.staged) else {
        return false;
    };
    let marker = match wanted(staged, manifest.language) {
        Ok(marker) => marker,
        Err(error) => return unreadable(report, lockfile(manifest.language), &error),
    };
    let into = match fs::create_dir_all(into).and_then(|()| fs::canonicalize(into)) {
        Ok(into) => into,
        Err(error) => return unwritable(report, into, &error),
    };
    let temp = std::env::temp_dir();
    let stage = match tempfile::Builder::new()
        .prefix("cm-plugin-fetch-")
        .tempdir()
    {
        Ok(stage) => stage,
        Err(error) => return unwritable(report, &temp, &error),
    };
    // npm takes a folder reached through a link (/var on macOS) for another one.
    let stage_dir = match fs::canonicalize(stage.path()) {
        Ok(dir) => dir,
        Err(error) => return unwritable(report, stage.path(), &error),
    };
    if let Err(error) = staged.sync(&stage_dir, &[]) {
        return unwritable(report, &stage_dir, &error);
    }
    let _ = fs::remove_file(into.join(MARKER));
    let fetched = match manifest.language {
        Language::Rust => cargo(&stage_dir, &into, runner, report),
        Language::TypeScript => npm(&stage_dir, &into, runner, report),
    };
    if !fetched {
        return false;
    }
    let written = serde_json::to_vec_pretty(&marker)
        .map_err(io::Error::other)
        .and_then(|bytes| fs::write(into.join(MARKER), bytes));
    if let Err(error) = written {
        return unwritable(report, &into, &error);
    }
    match folder_artifact(&into) {
        Ok(artifact) => report.artifacts.push(artifact),
        Err(error) => return unreadable(report, &into.display().to_string(), &error),
    }
    true
}

fn lockfile(language: Language) -> &'static str {
    match language {
        Language::Rust => crate::deps::cargo::LOCKFILE,
        Language::TypeScript => crate::deps::npm::LOCKFILE,
    }
}

fn unwritable(report: &mut Report, folder: &Path, error: &io::Error) -> bool {
    report.fail(
        Finding::error("unwritable_folder")
            .arg("folder", folder.display().to_string())
            .arg("error", error.to_string()),
        None,
    );
    false
}

fn unreadable(report: &mut Report, file: &str, error: &io::Error) -> bool {
    report.fail(
        Finding::error("unreadable_file")
            .file(file)
            .arg("error", error.to_string()),
        None,
    );
    false
}

/// The environment variables of yours that Cargo may use to download.
const CARGO_PASSED: [&str; 4] = [
    "CARGO_HOME",
    "CARGO_HTTP_PROXY",
    "CARGO_HTTP_CAINFO",
    "CARGO_REGISTRIES_CRATES_IO_PROTOCOL",
];

fn cargo(stage: &Path, into: &Path, runner: &Runner, report: &mut Report) -> bool {
    let neutral = neutral_dir(stage);
    let rust = match toolchain::rust(runner, &neutral) {
        Ok(rust) => rust,
        Err(error) => {
            report.fail(missing(error), None);
            return false;
        }
    };
    report.used.rustc = Some(rust.rustc.clone());
    report.used.cargo = Some(rust.cargo_version.clone());
    let manifest = stage.join("Cargo.toml");
    let run = |args: Vec<std::ffi::OsString>| {
        let mut run = Run::new(&rust.cargo, &neutral)
            .args(args)
            .echo(Echo::Errors);
        for (key, value) in toolchain::rust_env() {
            run = run.env(key, value);
        }
        for key in CARGO_PASSED {
            if let Some(value) = std::env::var_os(key) {
                run = run.env(key, value);
            }
        }
        runner.run(&run)
    };
    let steps: [(&'static str, Vec<std::ffi::OsString>); 2] = [
        (
            "cargo_fetch_failed",
            vec![
                "fetch".into(),
                "--locked".into(),
                "--manifest-path".into(),
                manifest.clone().into(),
            ],
        ),
        (
            "cargo_vendor_failed",
            vec![
                "vendor".into(),
                "--locked".into(),
                "--versioned-dirs".into(),
                "--respect-source-config".into(),
                "--manifest-path".into(),
                manifest.clone().into(),
                into.join(CARGO).into(),
            ],
        ),
    ];
    for (code, args) in steps {
        match run(args) {
            Ok(output) if output.success() => {}
            Ok(output) => {
                report.fail(Finding::error(code), Some(output.tail(30)));
                return false;
            }
            Err(error) => {
                report.fail(Finding::error(code).arg("error", error.to_string()), None);
                return false;
            }
        }
    }
    true
}

/// The environment variables of yours npm may use to download.
const NPM_PASSED: [&str; 2] = ["npm_config_registry", "npm_config_cafile"];

fn npm(stage: &Path, into: &Path, runner: &Runner, report: &mut Report) -> bool {
    let node = match toolchain::node(runner, stage) {
        Ok(node) => node,
        Err(error) => {
            report.fail(missing(error), None);
            return false;
        }
    };
    report.used.node = Some(node.node_version.clone());
    report.used.npm = Some(node.npm_version.clone());
    let mut run = Run::new(&node.npm, stage)
        .args([
            "ci",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
            "--update-notifier=false",
        ])
        .arg("--loglevel=warn")
        .arg("--prefix")
        .arg(stage)
        .arg("--cache")
        .arg(into.join(NPM))
        .arg("--logs-dir")
        .arg(stage.join("npm-logs"))
        .echo(Echo::All);
    for key in NPM_PASSED {
        if let Some(value) = std::env::var_os(key) {
            run = run.env(key, value);
        }
    }
    match runner.run(&run) {
        Ok(output) if output.success() => true,
        Ok(output) => {
            report.fail(Finding::error("npm_ci_failed"), Some(output.tail(30)));
            false
        }
        Err(error) => {
            report.fail(
                Finding::error("npm_ci_failed").arg("error", error.to_string()),
                None,
            );
            false
        }
    }
}

/// A folder as an artifact: its bytes in all, and the SHA-256 of its files listed as the SDK
/// content hash lists them.
pub fn folder_artifact(dir: &Path) -> io::Result<Artifact> {
    let mut digests: Vec<(String, [u8; 32])> = Vec::new();
    let mut size = 0;
    let mut pending: Vec<(PathBuf, String)> = vec![(dir.to_path_buf(), String::new())];
    while let Some((path, prefix)) = pending.pop() {
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = format!("{prefix}{name}");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push((entry.path(), format!("{relative}/")));
            } else if kind.is_file() {
                let bytes = fs::read(entry.path())?;
                size += bytes.len() as u64;
                digests.push((relative, Sha256::digest(&bytes).into()));
            }
        }
    }
    Ok(Artifact {
        kind: "dependencies",
        file: dir.to_path_buf(),
        size,
        sha256: content_hash(digests.iter().map(|(path, digest)| (path.as_str(), digest))),
        files: None,
    })
}

/// Whether `dir` holds what `fetch` made for the staged source; the finding says why not.
pub fn usable(dir: &Path, staged: &Staged, language: Language) -> Result<(), Finding> {
    let wanted = wanted(staged, language)
        .map_err(|error| Finding::error("unreadable_file").arg("error", error.to_string()))?;
    let folder = dir.display().to_string();
    let Some(found) = found(dir) else {
        return Err(Finding::error("vendor_missing").arg("folder", folder));
    };
    if found.language != wanted.language || found.lockfile != wanted.lockfile {
        return Err(Finding::error("vendor_stale").arg("folder", folder));
    }
    if found.platform != wanted.platform {
        return Err(Finding::error("vendor_platform")
            .arg("folder", folder)
            .arg("found", found.platform.unwrap_or_default())
            .arg("platform", wanted.platform.unwrap_or_default()));
    }
    let inner = match language {
        Language::Rust => CARGO,
        Language::TypeScript => NPM,
    };
    if !folder::on_disk(dir, inner).is_dir() {
        return Err(Finding::error("vendor_missing").arg("folder", dir.display().to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platforms_are_named_as_npm_names_them() {
        let platform = platform();
        assert!(platform.contains('-'), "{platform}");
        assert!(!platform.starts_with("macos") && !platform.contains("aarch64"));
    }

    #[test]
    fn a_folder_of_dependencies_must_match_the_lockfile() {
        let dir = tempfile::tempdir().expect("dir");
        let mut staged = Staged::default();
        staged.files.insert(
            "Cargo.lock".to_owned(),
            crate::stage::Content::Bytes(b"version = 4\n".to_vec()),
        );
        assert_eq!(
            usable(dir.path(), &staged, Language::Rust)
                .expect_err("empty")
                .code,
            "vendor_missing"
        );
        let marker = wanted(&staged, Language::Rust).expect("marker");
        fs::write(
            dir.path().join(MARKER),
            serde_json::to_vec(&marker).expect("json"),
        )
        .expect("write");
        fs::create_dir(dir.path().join(CARGO)).expect("dir");
        assert_eq!(usable(dir.path(), &staged, Language::Rust), Ok(()));
        staged.files.insert(
            "Cargo.lock".to_owned(),
            crate::stage::Content::Bytes(b"version = 3\n".to_vec()),
        );
        assert_eq!(
            usable(dir.path(), &staged, Language::Rust)
                .expect_err("stale")
                .code,
            "vendor_stale"
        );
        let artifact = folder_artifact(dir.path()).expect("artifact");
        assert_eq!(artifact.kind, "dependencies");
        assert!(artifact.size > 0);
    }
}
