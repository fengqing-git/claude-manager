//! `cm-plugin build`: `plugin.wasm` from the staged source, with the dependencies `fetch` put
//! in a folder and never the network, the same way on every computer: the build reads no
//! settings of yours or of the plugin's, and the paths of this computer are written as fixed
//! names into what it makes.

pub mod component;
mod rust;
mod typescript;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::Options;
use crate::check::Checked;
use crate::fetch;
use crate::manifest::Language;
use crate::privacy;
use crate::progress::{Progress, Sources, Started, Step};
use crate::report::{Artifact, Finding, Report};
use crate::zip::sha256;

pub const COMPONENT: &str = "plugin.wasm";
/// In the target folder: the staged source the build works on.
pub const STAGE: &str = "stage";
/// In the target folder: where an online build keeps what it fetched.
pub const DEPS: &str = "deps";

/// The folder builds work in: `--target-dir`, or `target/cm-plugin` in the plugin's folder.
pub fn target_dir(root: &Path, options: &Options) -> PathBuf {
    options
        .target_dir
        .clone()
        .unwrap_or_else(|| root.join("target").join("cm-plugin"))
}

/// Folders where a build is.
pub struct Dirs {
    pub target: PathBuf,
    pub stage: PathBuf,
    pub deps: PathBuf,
}

/// Builds `plugin.wasm`; its path and bytes, or `None` when the report says why not.
pub fn run(
    checked: &Checked,
    options: &Options,
    report: &mut Report,
) -> Option<(PathBuf, Vec<u8>)> {
    let progress = &options.runner.progress;
    let mut steps = Steps {
        progress,
        building: None,
        fetch_failed: false,
    };
    let built = build(checked, options, report, &mut steps);
    if !steps.fetch_failed {
        let started = steps
            .building
            .take()
            .unwrap_or_else(|| progress.start(Step::Build));
        progress.end(started, built.is_some(), report);
    }
    built
}

/// The steps of a build: the download of the dependencies when it needs one, then the build,
/// which starts once they are there so that one step runs at a time. A build that stops before
/// then has started and ended at once; one whose download failed never started.
struct Steps<'a> {
    progress: &'a Progress,
    building: Option<Started>,
    fetch_failed: bool,
}

impl Steps<'_> {
    fn fetch(&mut self, report: &mut Report, work: impl FnOnce(&mut Report) -> bool) -> bool {
        let fetched = self
            .progress
            .step(Step::Fetch, report, work, |fetched| *fetched);
        self.fetch_failed = !fetched;
        fetched
    }

    fn start_build(&mut self) {
        self.building = Some(self.progress.start(Step::Build));
    }
}

fn build(
    checked: &Checked,
    options: &Options,
    report: &mut Report,
    steps: &mut Steps<'_>,
) -> Option<(PathBuf, Vec<u8>)> {
    let (Some(manifest), Some(staged)) = (&checked.manifest, &checked.staged) else {
        return None;
    };
    if manifest.native {
        report.fail_plugin(Finding::error("native_not_supported").path("/native"), None);
        return None;
    }
    let target = target_dir(&checked.root, options);
    if let Err(error) = fs::create_dir_all(&target) {
        report.fail(
            Finding::error("unwritable_folder")
                .arg("folder", target.display().to_string())
                .arg("error", error.to_string()),
            None,
        );
        return None;
    }
    let Ok(target) = fs::canonicalize(&target) else {
        return None;
    };
    let deps = match (&options.vendor, options.offline) {
        (Some(vendor), _) => match fs::canonicalize(vendor) {
            Ok(vendor) => vendor,
            Err(_) => {
                report.fail(
                    Finding::error("vendor_missing").arg("folder", vendor.display().to_string()),
                    None,
                );
                return None;
            }
        },
        (None, _) => target.join(DEPS),
    };
    let ready = fetch::usable(&deps, staged, manifest.language);
    match ready {
        Ok(()) => {}
        Err(finding) if options.offline || options.vendor.is_some() => {
            report.fail(finding, None);
            return None;
        }
        Err(_) => {
            if !steps.fetch(report, |report| {
                fetch::run(checked, &deps, &options.runner, report)
            }) {
                return None;
            }
            report.artifacts.clear();
        }
    }
    steps.start_build();
    let dirs = Dirs {
        stage: target.join(STAGE),
        deps,
        target,
    };
    let keep: &[&str] = match manifest.language {
        Language::Rust => &[],
        Language::TypeScript => &["node_modules"],
    };
    if let Err(error) = staged.sync(&dirs.stage, keep) {
        report.fail(
            Finding::error("unwritable_folder")
                .arg("folder", dirs.stage.display().to_string())
                .arg("error", error.to_string()),
            None,
        );
        return None;
    }
    let output = dirs.target.join(COMPONENT);
    let _ = fs::remove_file(&output);
    let sources = Arc::new(Sources::new(staged, &dirs.stage, &[rust::SOURCE]));
    let runner = &options.runner;
    let built = match manifest.language {
        Language::Rust => rust::build(manifest, &dirs, &output, runner, &sources, report),
        Language::TypeScript => {
            typescript::build(manifest, &dirs, &output, runner, &sources, report)
        }
    };
    if !built {
        return None;
    }
    let bytes = match fs::read(&output) {
        Ok(bytes) => bytes,
        Err(error) => {
            report.fail(
                Finding::error("build_failed").arg("error", error.to_string()),
                None,
            );
            return None;
        }
    };
    report.findings.extend(component::check(&bytes));
    report.findings.extend(privacy::scan(COMPONENT, &bytes));
    report.artifacts.push(Artifact {
        kind: "component",
        file: output.clone(),
        size: bytes.len() as u64,
        sha256: sha256(&bytes),
        files: None,
    });
    Some((output, bytes))
}
