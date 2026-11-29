//! What a browser core check found wrong: which rule failed, and where, as a path inside the
//! core's folder so neither the log nor a report carries the person's folders.

use std::fmt;
use std::io;
use std::path::{Component, Path};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// Files the core's list doesn't name; `more` counts the others after the first.
    Extra { path: String, more: usize },
    /// Listed files that aren't there.
    Missing { path: String, more: usize },
    /// A listed file whose size or SHA-256 differs.
    Mismatch(String),
    /// A file that changed while, or since, it was checked.
    Changed(String),
    /// A link, a reparse point or a file with more than one hard link.
    Link(String),
    /// Neither a plain file nor a folder, a folder nested too deep, or a file others may change.
    Unsupported(String),
    /// The core's file list is not the one the signed inventory names.
    #[cfg_attr(not(windows), allow(dead_code))]
    Inventory,
    /// The core's file list is malformed or asks for what this app doesn't support.
    FileList,
    /// A code signature that doesn't verify.
    #[cfg_attr(
        not(all(target_os = "macos", target_arch = "aarch64")),
        allow(dead_code)
    )]
    Signature(String),
    /// A file or folder the check couldn't read.
    Unreadable { path: String, error: io::ErrorKind },
}

impl Problem {
    pub(crate) fn rule(&self) -> &'static str {
        match self {
            Self::Extra { .. } => "extra",
            Self::Missing { .. } => "missing",
            Self::Mismatch(_) => "mismatch",
            Self::Changed(_) => "changed",
            Self::Link(_) => "link",
            Self::Unsupported(_) => "unsupported",
            Self::Inventory => "inventory",
            Self::FileList => "fileList",
            Self::Signature(_) => "signature",
            Self::Unreadable { .. } => "unreadable",
        }
    }

    pub(crate) fn path(&self) -> Option<&str> {
        match self {
            Self::Extra { path, .. }
            | Self::Missing { path, .. }
            | Self::Mismatch(path)
            | Self::Changed(path)
            | Self::Link(path)
            | Self::Unsupported(path)
            | Self::Signature(path)
            | Self::Unreadable { path, .. } => Some(path),
            Self::Inventory | Self::FileList => None,
        }
    }

    /// Several extra or missing files, sorted: the first named, the rest counted.
    pub(crate) fn extra(names: &[String]) -> Option<Self> {
        let (path, rest) = names.split_first()?;
        Some(Self::Extra {
            path: path.clone(),
            more: rest.len(),
        })
    }

    pub(crate) fn missing(names: &[String]) -> Option<Self> {
        let (path, rest) = names.split_first()?;
        Some(Self::Missing {
            path: path.clone(),
            more: rest.len(),
        })
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, path, more) = match self {
            Self::Extra { path, more } => ("extra file", path.as_str(), *more),
            Self::Missing { path, more } => ("missing file", path.as_str(), *more),
            Self::Mismatch(path) => ("size or SHA-256 differs", path.as_str(), 0),
            Self::Changed(path) => ("changed while or since it was checked", path.as_str(), 0),
            Self::Link(path) => ("a link or a file with several hard links", path.as_str(), 0),
            Self::Unsupported(path) => ("not a plain file or folder", path.as_str(), 0),
            Self::Inventory => {
                return formatter.write_str("the file list differs from the signed inventory");
            }
            Self::FileList => return formatter.write_str("the file list is not usable"),
            Self::Signature(path) => ("code signature does not verify", path.as_str(), 0),
            Self::Unreadable { path, error } => {
                return write!(formatter, "unreadable ({error}): {path}");
            }
        };
        write!(formatter, "{what}: {path}")?;
        if more > 0 {
            write!(formatter, " and {more} more")?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct CoreError(pub(crate) Problem);

impl fmt::Display for CoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid browser assets: {}", self.0)
    }
}

impl std::error::Error for CoreError {}

impl From<Problem> for io::Error {
    /// Missing files keep reading as a missing core.
    fn from(problem: Problem) -> Self {
        let kind = match problem {
            Problem::Missing { .. } => io::ErrorKind::NotFound,
            _ => io::ErrorKind::InvalidData,
        };
        Self::new(kind, CoreError(problem))
    }
}

pub(crate) fn problem(error: &io::Error) -> Option<&Problem> {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<CoreError>())
        .map(|error| &error.0)
}

/// `path` relative to `root`, with `/` between names; only the last name when it is elsewhere.
pub(crate) fn name(root: &Path, path: &Path) -> String {
    let relative = path
        .strip_prefix(root)
        .ok()
        .or_else(|| path.file_name().map(Path::new));
    relative
        .map(|relative| {
            relative
                .components()
                .filter_map(|part| match part {
                    Component::Normal(name) => Some(name.to_string_lossy()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default()
}

/// A failed file system call on `path`, as the problem it shows.
pub(crate) fn at(root: &Path, path: &Path, error: io::Error) -> io::Error {
    if problem(&error).is_some() {
        return error;
    }
    let path = name(root, path);
    match error.kind() {
        io::ErrorKind::NotFound => Problem::Missing { path, more: 0 }.into(),
        error => Problem::Unreadable { path, error }.into(),
    }
}

/// The last failure logged, so a check that keeps failing the same way says so once.
static LOGGED: Mutex<Option<String>> = Mutex::new(None);

/// Logs a failed check unless it failed the same way last time.
pub(crate) fn note_failure(error: &io::Error) {
    let text = error.to_string();
    let mut logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
    if logged.as_deref() != Some(text.as_str()) {
        tracing::warn!(%error, "native browser asset validation failed");
        *logged = Some(text);
    }
}

/// A check passed, so the next failure is news again.
pub(crate) fn note_pass() {
    *LOGGED.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The outcome of a check, for a feedback report.
pub(crate) fn summary(result: &io::Result<()>) -> Value {
    match result {
        Ok(()) => json!({"status": "ok"}),
        Err(error) => {
            let status = if error.kind() == io::ErrorKind::NotFound {
                "missing"
            } else {
                "invalid"
            };
            let mut summary = json!({"status": status, "detail": error.to_string()});
            if let Some(problem) = problem(error) {
                summary["rule"] = json!(problem.rule());
                if let Some(path) = problem.path() {
                    summary["path"] = json!(path);
                }
                if let Problem::Unreadable { error, .. } = problem {
                    summary["osError"] = json!(error.to_string());
                }
            }
            summary
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_names_its_rule_and_its_path_inside_the_core() {
        let root = Path::new("/Users/someone/Claude Manager/browser");
        let error = at(
            root,
            &root.join("locales").join("en-US.pak"),
            io::Error::from(io::ErrorKind::PermissionDenied),
        );
        assert_eq!(
            error.to_string(),
            "invalid browser assets: unreadable (permission denied): locales/en-US.pak"
        );
        let summary = summary(&Err(error));
        assert_eq!(summary["rule"], "unreadable");
        assert_eq!(summary["path"], "locales/en-US.pak");
        assert!(!summary.to_string().contains("someone"));
    }

    #[test]
    fn missing_files_still_read_as_a_missing_core() {
        let names = ["a.dll".to_owned(), "b.dll".to_owned(), "c.dll".to_owned()];
        let error: io::Error = Problem::missing(&names).unwrap().into();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(
            error.to_string(),
            "invalid browser assets: missing file: a.dll and 2 more"
        );
        assert_eq!(summary(&Err(error))["status"], "missing");
        let error: io::Error = Problem::extra(&names[..1]).unwrap().into();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            error.to_string(),
            "invalid browser assets: extra file: a.dll"
        );
    }

    #[test]
    fn a_path_outside_the_core_keeps_only_its_name() {
        assert_eq!(
            name(Path::new("/core"), Path::new("/Users/someone/x.dll")),
            "x.dll"
        );
    }
}
