//! What a command found and made. The same report is printed for people or, with `--json`, as
//! one JSON object of a fixed shape (docs/plugins.md lists its fields).

use std::path::PathBuf;

use serde::Serialize;

use crate::lang::Lang;
use crate::messages;
use crate::toolchain::{PINNED, Pinned};

/// The version of the JSON shape; it changes only when a field changes meaning or goes away.
pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The store would refuse the plugin, or it cannot be built.
    Error,
    /// Worth fixing; nothing is refused for it.
    Warning,
    /// A setting cm-plugin does not use; said so that nobody relies on it.
    Ignored,
}

/// One thing found about a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub code: &'static str,
    pub severity: Severity,
    /// The file it is about, by its path in the plugin's folder.
    pub file: Option<String>,
    /// Where in `cm-plugin.json`, as a JSON Pointer: the store's `path` for the same problem.
    pub path: Option<String>,
    pub line: Option<usize>,
    /// What the message says besides the code, by name.
    pub args: Vec<(&'static str, String)>,
}

impl Finding {
    pub fn new(code: &'static str, severity: Severity) -> Self {
        Self {
            code,
            severity,
            file: None,
            path: None,
            line: None,
            args: Vec::new(),
        }
    }

    pub fn error(code: &'static str) -> Self {
        Self::new(code, Severity::Error)
    }

    pub fn file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn line(mut self, line: usize) -> Self {
        self.line = Some(line);
        self
    }

    pub fn arg(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.args.push((name, value.into()));
        self
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn message(&self, lang: Lang) -> String {
        messages::finding(self, lang)
    }
}

/// A file a command made, with what is needed to tell it from any other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    /// `component` (plugin.wasm), `package` (the store package), `source` (the source zip) or
    /// `dependencies` (what `fetch` put in a folder).
    pub kind: &'static str,
    pub file: PathBuf,
    pub size: u64,
    pub sha256: String,
    /// For zips, every file in them: path, size and SHA-256, in the byte order of the paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<Entry>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// The plugin a report is about, once its manifest could be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plugin {
    pub slug: String,
    pub version: String,
    pub kind: &'static str,
    pub language: &'static str,
}

/// The SDK a source carries in `cm-sdk/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SdkInfo {
    /// The SDK content hash: see `sdk::content_hash`.
    pub hash: String,
    pub files: usize,
    /// The packages of the SDK it holds, by their path in `cm-sdk/`.
    pub packages: Vec<String>,
}

/// The versions of the tools a run used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Used {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rustc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cargo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub npm: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typescript: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jco: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub componentize_qjs: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Toolchain {
    pub pinned: Pinned,
    pub used: Used,
}

/// Why a command stopped short, when it is not the plugin's findings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub finding: Finding,
    /// The end of what the failing tool wrote.
    pub log: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Done.
    Ok,
    /// The plugin has to change: exit code 1.
    Problems,
    /// cm-plugin could not do its work here (a tool is missing, a file cannot be written, the
    /// network failed): exit code 3.
    Error,
}

impl Outcome {
    pub fn exit_code(self) -> i32 {
        match self {
            Self::Ok => 0,
            Self::Problems => 1,
            Self::Error => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Report {
    pub command: &'static str,
    pub folder: PathBuf,
    pub plugin: Option<Plugin>,
    pub sdk: Option<SdkInfo>,
    pub used: Used,
    pub findings: Vec<Finding>,
    /// Left out of the source zip: build output, dependencies and compiled files.
    pub left_out: Vec<String>,
    pub artifacts: Vec<Artifact>,
    pub failure: Option<Failure>,
    /// Whether the failure is the plugin's (exit 1) or the environment's (exit 3).
    pub failure_is_plugins: bool,
}

impl Report {
    pub fn new(command: &'static str, folder: PathBuf) -> Self {
        Self {
            command,
            folder,
            plugin: None,
            sdk: None,
            used: Used::default(),
            findings: Vec::new(),
            left_out: Vec::new(),
            artifacts: Vec::new(),
            failure: None,
            failure_is_plugins: false,
        }
    }

    pub fn errors(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.severity == Severity::Error)
            .count()
    }

    pub fn outcome(&self) -> Outcome {
        match &self.failure {
            Some(_) if self.failure_is_plugins => Outcome::Problems,
            Some(_) => Outcome::Error,
            None if self.errors() > 0 => Outcome::Problems,
            None => Outcome::Ok,
        }
    }

    /// Stops the command for a reason that is the plugin's.
    pub fn fail_plugin(&mut self, finding: Finding, log: Option<String>) {
        self.failure = Some(Failure { finding, log });
        self.failure_is_plugins = true;
    }

    /// Stops the command for a reason that is not the plugin's.
    pub fn fail(&mut self, finding: Finding, log: Option<String>) {
        self.failure = Some(Failure { finding, log });
        self.failure_is_plugins = false;
    }

    pub fn toolchain(&self) -> Toolchain {
        Toolchain {
            pinned: PINNED,
            used: self.used.clone(),
        }
    }

    pub fn to_json(&self, lang: Lang) -> serde_json::Value {
        let finding = |finding: &Finding| {
            serde_json::json!({
                "code": finding.code,
                "severity": finding.severity,
                "file": finding.file,
                "path": finding.path,
                "line": finding.line,
                "message": finding.message(lang),
            })
        };
        let outcome = self.outcome();
        serde_json::json!({
            "format": FORMAT,
            "cmPlugin": env!("CARGO_PKG_VERSION"),
            "command": self.command,
            "ok": outcome == Outcome::Ok,
            "outcome": outcome,
            "exitCode": outcome.exit_code(),
            "folder": self.folder,
            "plugin": self.plugin,
            "sdk": self.sdk,
            "toolchain": self.toolchain(),
            "problems": self.findings.iter().map(finding).collect::<Vec<_>>(),
            "leftOut": self.left_out,
            "artifacts": self.artifacts,
            "error": self.failure.as_ref().map(|failure| {
                let mut error = finding(&failure.finding);
                error["log"] = serde_json::json!(failure.log);
                error
            }),
        })
    }
}
