//! cm-plugin checks, builds and packs a Claude Manager plugin the way the store takes it. The
//! same commands run on a developer's computer, in the app's developer mode and where the store
//! builds plugins, so what passes in one place passes in the others.
//!
//! Each command returns a [`Report`]: what it found and made, which `cm-plugin` prints for
//! people or, with `--json`, as JSON. With `--progress` it also says what it is doing while it
//! works ([`progress`]).

pub mod account;
pub mod build;
pub mod check;
pub mod deps;
pub mod fetch;
pub mod folder;
pub mod lang;
pub mod manifest;
pub mod messages;
pub mod pack;
pub mod png;
pub mod privacy;
pub mod process;
pub mod progress;
pub mod report;
pub mod sdk;
pub mod source;
pub mod stage;
pub mod svg;
pub mod text;
pub mod toolchain;
pub mod zip;

use std::path::{Path, PathBuf};

pub use lang::Lang;
pub use process::{Runner, Spawn};
pub use progress::Progress;
pub use report::{Outcome, Report};

use check::Checked;
use progress::Step;

/// What the commands take besides the plugin's folder.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The plugin SDK, for plugins that reach its packages by a path (see [`sdk`]).
    pub sdk: Option<PathBuf>,
    /// Where builds work and leave `plugin.wasm`: `target/cm-plugin` in the plugin's folder.
    pub target_dir: Option<PathBuf>,
    /// Dependencies `fetch` put in a folder: the build takes them and never the network.
    pub vendor: Option<PathBuf>,
    /// Never use the network: the dependencies must already be in `vendor` or the target folder.
    pub offline: bool,
    /// Where `pack` and `source` write their zip: the target folder.
    pub out: Option<PathBuf>,
    /// The person's home folder, which `source` never zips: the system's when left out.
    pub home: Option<PathBuf>,
    /// The largest source zip, below the store's own limit ([`folder::MAX_SOURCE_ZIP`]).
    pub max_source_bytes: Option<u64>,
    /// Runs the tools; its [`Progress`] is where the steps go too.
    pub runner: Runner,
}

/// `path` as it will be once it exists: its nearest existing folder resolved, the rest added.
fn resolved(path: &Path) -> Option<PathBuf> {
    let absolute = std::env::current_dir().ok()?.join(path);
    let mut rest = Vec::new();
    let mut existing = absolute.as_path();
    loop {
        if let Ok(found) = std::fs::canonicalize(existing) {
            return Some(rest.iter().rev().fold(found, |path, name| path.join(name)));
        }
        rest.push(existing.file_name()?.to_owned());
        existing = existing.parent()?;
    }
}

/// The folders cm-plugin writes in, which are never part of the plugin.
fn skipped(folder: &Path, options: &Options, more: Option<&Path>) -> Vec<PathBuf> {
    let default = folder.join("target").join("cm-plugin");
    [
        Some(options.target_dir.as_deref().unwrap_or(&default)),
        options.out.as_deref(),
        options.vendor.as_deref(),
        more,
    ]
    .into_iter()
    .flatten()
    .filter_map(resolved)
    .collect()
}

/// The check every command starts with, as its first step.
fn run_check(
    folder: &Path,
    options: &Options,
    skip: &[PathBuf],
    report: &mut Report,
) -> Option<Checked> {
    options.runner.progress.step(
        Step::Check,
        report,
        |report| check::run(folder, options, skip, report),
        Option::is_some,
    )
}

/// Checks the plugin in `folder`.
pub fn check(folder: &Path, options: &Options) -> Report {
    let mut report = Report::new("check", folder.to_path_buf());
    let _ = run_check(
        folder,
        options,
        &skipped(folder, options, None),
        &mut report,
    );
    report
}

/// Downloads the plugin's dependencies into `into`.
pub fn fetch(folder: &Path, into: &Path, options: &Options) -> Report {
    let mut report = Report::new("fetch", folder.to_path_buf());
    let skip = skipped(folder, options, Some(into));
    let Some(checked) = run_check(folder, options, &skip, &mut report) else {
        return report;
    };
    if report.errors() == 0 {
        options.runner.progress.step(
            Step::Fetch,
            &mut report,
            |report| fetch::run(&checked, into, &options.runner, report),
            |fetched| *fetched,
        );
    }
    report
}

/// Builds `plugin.wasm`.
pub fn build(folder: &Path, options: &Options) -> Report {
    let mut report = Report::new("build", folder.to_path_buf());
    let Some(checked) = run_check(
        folder,
        options,
        &skipped(folder, options, None),
        &mut report,
    ) else {
        return report;
    };
    if report.errors() == 0 {
        let _ = build::run(&checked, options, &mut report);
    }
    report
}

/// Checks, builds and packs the plugin into its store package.
pub fn pack(folder: &Path, options: &Options) -> Report {
    let mut report = Report::new("pack", folder.to_path_buf());
    let Some(checked) = run_check(
        folder,
        options,
        &skipped(folder, options, None),
        &mut report,
    ) else {
        return report;
    };
    if report.errors() > 0 {
        return report;
    }
    let Some((_, component)) = build::run(&checked, options, &mut report) else {
        return report;
    };
    if report.errors() > 0 {
        return report;
    }
    let out = options
        .out
        .clone()
        .unwrap_or_else(|| build::target_dir(&checked.root, options));
    options.runner.progress.step(
        Step::Pack,
        &mut report,
        |report| pack::run(&checked, &component, &out, report),
        |packed| *packed,
    );
    report
}

/// Checks the plugin and zips its source for submitting: never of a folder that is no
/// plugin's, nor while one of its files looks like a secret.
pub fn source(folder: &Path, options: &Options) -> Report {
    let mut report = Report::new("source", folder.to_path_buf());
    if let Some(reason) = source::unsendable(folder, options.home.as_deref()) {
        report.fail_plugin(source::unsendable_finding(folder, reason), None);
        return report;
    }
    let Some(checked) = run_check(
        folder,
        options,
        &skipped(folder, options, None),
        &mut report,
    ) else {
        return report;
    };
    source::secret_findings(&checked, &mut report);
    if report.errors() == 0 {
        let out = options
            .out
            .clone()
            .unwrap_or_else(|| build::target_dir(&checked.root, options));
        let max_bytes = options.max_source_bytes.unwrap_or(folder::MAX_SOURCE_ZIP);
        options.runner.progress.step(
            Step::Pack,
            &mut report,
            |report| source::run(&checked, &out, max_bytes, report),
            |zipped| *zipped,
        );
    }
    report
}
