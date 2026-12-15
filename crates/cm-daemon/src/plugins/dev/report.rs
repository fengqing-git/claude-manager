//! What `cm-plugin pack --json --progress` writes (`docs/plugins.md`): one report on standard
//! output when it ends, and events on standard error while it runs. Fields this app does not
//! read are left alone; the formats only grow.

use std::path::{Path, PathBuf};

use cm_proto::{DevBuildStep, DevProblem, DevSeverity};
use serde::Deserialize;

/// The report's `format` this app reads.
const REPORT_FORMAT: u32 = 1;
/// The events' `progress` this app reads.
const PROGRESS_FORMAT: u32 = 1;
/// The most characters of a tool's line kept.
const MAX_LINE_CHARS: usize = 300;
/// The most characters of the tools' last lines kept with a failure.
const MAX_LOG_CHARS: usize = 20_000;
/// The most characters of a message kept.
const MAX_MESSAGE_CHARS: usize = 4000;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    pub(crate) format: u32,
    pub(crate) outcome: Outcome,
    #[serde(default)]
    pub(crate) plugin: Option<ReportPlugin>,
    #[serde(default)]
    pub(crate) problems: Vec<Finding>,
    #[serde(default)]
    pub(crate) artifacts: Vec<Artifact>,
    #[serde(default)]
    pub(crate) error: Option<Failure>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Outcome {
    Ok,
    Problems,
    Error,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ReportPlugin {
    pub(crate) slug: String,
    pub(crate) version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Finding {
    pub(crate) code: String,
    pub(crate) severity: Severity,
    #[serde(default)]
    pub(crate) file: Option<String>,
    #[serde(default)]
    pub(crate) line: Option<u32>,
    #[serde(default)]
    pub(crate) message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Failure {
    pub(crate) code: String,
    #[serde(default)]
    pub(crate) file: Option<String>,
    #[serde(default)]
    pub(crate) line: Option<u32>,
    #[serde(default)]
    pub(crate) message: String,
    #[serde(default)]
    pub(crate) log: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Severity {
    Error,
    Warning,
    Ignored,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Artifact {
    pub(crate) kind: String,
    pub(crate) file: PathBuf,
    pub(crate) size: u64,
    pub(crate) sha256: String,
    #[serde(default)]
    pub(crate) files: Vec<ArtifactFile>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ArtifactFile {
    pub(crate) path: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

impl Report {
    /// Reads the report, if it is one of the format this app knows.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let report: Self = serde_json::from_str(text.trim()).ok()?;
        (report.format == REPORT_FORMAT).then_some(report)
    }

    /// The store package it made.
    pub(crate) fn package(&self) -> Option<&Artifact> {
        self.artifacts
            .iter()
            .find(|artifact| artifact.kind == "package")
    }

    /// Its problems, with their files as whole paths in `folder`.
    pub(crate) fn problems(&self, folder: &Path) -> Vec<DevProblem> {
        self.problems
            .iter()
            .map(|finding| DevProblem {
                code: finding.code.clone(),
                severity: severity(finding.severity),
                message: cut(&finding.message, MAX_MESSAGE_CHARS),
                file: finding.file.as_deref().map(|file| whole(folder, file)),
                line: finding.line,
                column: None,
            })
            .collect()
    }

    /// Why it stopped, and the tools' last lines.
    pub(crate) fn failure(&self, folder: &Path) -> Option<(DevProblem, Option<String>)> {
        let failure = self.error.as_ref()?;
        let problem = DevProblem {
            code: failure.code.clone(),
            severity: DevSeverity::Error,
            message: cut(&failure.message, MAX_MESSAGE_CHARS),
            file: failure.file.as_deref().map(|file| whole(folder, file)),
            line: failure.line,
            column: None,
        };
        let log = failure
            .log
            .as_deref()
            .map(|log| cut_start(log, MAX_LOG_CHARS));
        Some((problem, log))
    }
}

/// One event of `--progress`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Event {
    Start(DevBuildStep),
    End {
        step: DevBuildStep,
        ok: bool,
        millis: u64,
    },
    Line(String),
    Diagnostic(DevProblem),
}

#[derive(Deserialize)]
struct Wire {
    progress: u32,
    step: String,
    event: String,
    #[serde(default)]
    ok: Option<bool>,
    #[serde(default)]
    ms: Option<u64>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    severity: Option<Severity>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    column: Option<u32>,
}

impl Event {
    /// Reads one line of standard error; anything else a tool wrote there is no event.
    pub(crate) fn parse(line: &str, folder: &Path) -> Option<Self> {
        let wire: Wire = serde_json::from_str(line.trim()).ok()?;
        if wire.progress != PROGRESS_FORMAT {
            return None;
        }
        let step = match wire.step.as_str() {
            "check" => DevBuildStep::Check,
            "fetch" => DevBuildStep::Fetch,
            "build" => DevBuildStep::Build,
            "pack" => DevBuildStep::Pack,
            _ => return None,
        };
        match wire.event.as_str() {
            "start" => Some(Self::Start(step)),
            "end" => Some(Self::End {
                step,
                ok: wire.ok.unwrap_or(false),
                millis: wire.ms.unwrap_or(0),
            }),
            "line" => Some(Self::Line(cut(wire.text.as_deref()?, MAX_LINE_CHARS))),
            "diagnostic" => Some(Self::Diagnostic(DevProblem {
                code: "compiler".to_owned(),
                severity: severity(wire.severity.unwrap_or(Severity::Error)),
                message: cut(
                    wire.message.as_deref().unwrap_or_default(),
                    MAX_MESSAGE_CHARS,
                ),
                file: wire.file.as_deref().map(|file| whole(folder, file)),
                line: wire.line,
                column: wire.column,
            })),
            _ => None,
        }
    }
}

fn severity(severity: Severity) -> DevSeverity {
    match severity {
        Severity::Error => DevSeverity::Error,
        Severity::Warning => DevSeverity::Warning,
        Severity::Ignored => DevSeverity::Ignored,
    }
}

/// `file` as a whole path: relative ones are in the plugin's folder.
fn whole(folder: &Path, file: &str) -> String {
    let path = Path::new(file);
    if path.is_absolute() {
        return file.to_owned();
    }
    let mut joined = folder.to_path_buf();
    for part in file.split('/') {
        joined.push(part);
    }
    joined.to_string_lossy().into_owned()
}

/// At most `max` characters of `text`, on one line.
pub(crate) fn cut(text: &str, max: usize) -> String {
    let text = text.trim_end();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut kept: String = text.chars().take(max.saturating_sub(1)).collect();
    kept.push('…');
    kept
}

/// The last `max` characters of `text`.
fn cut_start(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let mut kept = String::from("…");
    kept.extend(text.chars().skip(count - max + 1));
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = "/work/weather";

    #[test]
    fn reads_a_report_that_made_a_package() {
        let report = Report::parse(
            r#"{"format":1,"cmPlugin":"0.1.59","command":"pack","ok":true,"outcome":"ok",
            "exitCode":0,"folder":"/work/weather","plugin":{"slug":"weather","version":"0.1.0",
            "kind":"app","language":"rust"},"sdk":null,"toolchain":{},"problems":[
            {"code":"unknown_field","severity":"ignored","file":"cm-plugin.json","path":"/x",
            "line":3,"message":"not used"}],"leftOut":[],"artifacts":[
            {"kind":"component","file":"/out/plugin.wasm","size":9,"sha256":"a"},
            {"kind":"package","file":"/out/weather-0.1.0.zip","size":12,"sha256":"b",
            "files":[{"path":"cm-plugin.json","size":2,"sha256":"c"}]}],"error":null}"#,
        )
        .unwrap();
        assert_eq!(report.outcome, Outcome::Ok);
        let package = report.package().unwrap();
        assert_eq!(package.file, PathBuf::from("/out/weather-0.1.0.zip"));
        assert_eq!(package.files[0].path, "cm-plugin.json");
        let problems = report.problems(Path::new(FOLDER));
        assert_eq!(problems[0].severity, DevSeverity::Ignored);
        assert_eq!(
            problems[0].file.as_deref(),
            Some(Path::new(FOLDER).join("cm-plugin.json").to_str().unwrap())
        );
        assert!(Report::parse(r#"{"format":2,"outcome":"ok"}"#).is_none());
        assert!(Report::parse("not json").is_none());
    }

    #[test]
    fn reads_why_a_build_failed() {
        let report = Report::parse(
            r#"{"format":1,"outcome":"error","problems":[],"artifacts":[],
            "error":{"code":"rust_missing","severity":"error","file":null,"path":null,
            "line":null,"message":"Rust is not installed","log":"line 1\nline 2"}}"#,
        )
        .unwrap();
        let (problem, log) = report.failure(Path::new(FOLDER)).unwrap();
        assert_eq!(problem.code, "rust_missing");
        assert_eq!(log.as_deref(), Some("line 1\nline 2"));
        assert!(report.package().is_none());
    }

    #[test]
    fn reads_progress_events_and_skips_other_lines() {
        let folder = Path::new(FOLDER);
        assert_eq!(
            Event::parse(r#"{"progress":1,"step":"build","event":"start"}"#, folder),
            Some(Event::Start(DevBuildStep::Build))
        );
        assert_eq!(
            Event::parse(
                r#"{"progress":1,"step":"build","event":"end","ok":true,"ms":1234}"#,
                folder
            ),
            Some(Event::End {
                step: DevBuildStep::Build,
                ok: true,
                millis: 1234
            })
        );
        assert_eq!(
            Event::parse(
                r#"{"progress":1,"step":"fetch","event":"line","text":"   Compiling serde"}"#,
                folder
            ),
            Some(Event::Line("   Compiling serde".to_owned()))
        );
        let Some(Event::Diagnostic(problem)) = Event::parse(
            r#"{"progress":1,"step":"build","event":"diagnostic","severity":"error",
            "message":"mismatched types","file":"src/lib.rs","line":12,"column":5}"#,
            folder,
        ) else {
            panic!("a diagnostic");
        };
        assert_eq!(problem.code, "compiler");
        assert_eq!((problem.line, problem.column), (Some(12), Some(5)));
        assert!(problem.file.unwrap().ends_with("lib.rs"));
        assert_eq!(Event::parse("warning: unused variable", folder), None);
        assert_eq!(
            Event::parse(r#"{"progress":2,"step":"build","event":"start"}"#, folder),
            None
        );
    }

    #[test]
    fn keeps_long_lines_and_logs_short() {
        let line = "x".repeat(500);
        assert_eq!(cut(&line, 10).chars().count(), 10);
        let log = "y".repeat(30_000);
        assert_eq!(
            cut_start(&log, MAX_LOG_CHARS).chars().count(),
            MAX_LOG_CHARS
        );
    }
}
