//! Diagnostic text the shell gathers on its own, for when the background service does not
//! answer: versions, where things are, what holds the data folder, and the ends of the logs.
//! Everything is masked with `cm_model::redact` before it leaves the shell; the home folder
//! reads `~`, and no email is anyone's own here, so every one is masked.

mod tail;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use cm_client::{DaemonProcess, Paths};
use cm_model::redact::{self, Counts, Known, LOG_LINE_CHARS, Scrubber};
use cm_proto::ApiError;

use crate::link::ConnectionState;

/// Lines kept from the end of each log.
const TAIL_LINES: usize = 200;
/// Each log's part of the text, after masking; the oldest lines go first.
const MAX_LOG_BYTES: usize = 112 * 1024;

/// Everything the text reports, gathered before it is written.
pub(crate) struct Facts {
    pub(crate) app_version: String,
    pub(crate) app_id: String,
    pub(crate) system: String,
    pub(crate) arch: &'static str,
    pub(crate) home: Option<PathBuf>,
    pub(crate) paths: Paths,
    /// Where `gui.log` is: the shell's own log folder.
    pub(crate) gui_log_dir: Option<PathBuf>,
    pub(crate) connection: ConnectionState,
    pub(crate) daemon: Result<Option<DaemonProcess>, ApiError>,
    /// The `cm-daemon` this app starts.
    pub(crate) daemon_program: Option<PathBuf>,
}

/// The masked text. Blocking: it reads the logs.
pub(crate) fn render(facts: &Facts) -> String {
    let mut text = String::new();
    let _ = writeln!(
        text,
        "Claude Manager diagnostics, gathered by the app on its own"
    );
    let _ = writeln!(
        text,
        "Time: {}",
        jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ")
    );
    let _ = writeln!(text, "App: {} ({})", facts.app_version, facts.app_id);
    let _ = writeln!(text, "System: {} {}", facts.system, facts.arch);
    let _ = writeln!(text, "Data folder: {}", facts.paths.data_dir().display());
    let _ = writeln!(text, "Logs folder: {}", facts.paths.log_dir().display());
    let _ = writeln!(text, "Connection: {}", connection(&facts.connection));
    describe_daemon(&mut text, facts);
    let mut logs = Vec::new();
    if let Some(dir) = &facts.gui_log_dir {
        logs.push(dir.join("gui.log"));
    }
    logs.extend(tail::newest_daemon_log(facts.paths.log_dir()));
    let scrubber = Scrubber::new(
        &Known {
            own_email: None,
            homes: facts
                .home
                .iter()
                .map(|home| home.to_string_lossy().into_owned())
                .collect(),
            hidden: Vec::new(),
        },
        LOG_LINE_CHARS,
    );
    let mut counts = Counts::default();
    let mut masked = redact::text(&scrubber, &text, &mut counts);
    for log in logs {
        let name = log
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = writeln!(masked, "\n=== {name} (last {TAIL_LINES} lines) ===");
        match tail::last_lines(&log, TAIL_LINES) {
            Ok(lines) => {
                let section = redact::text(&scrubber, &lines, &mut counts);
                masked.push_str(keep_end(&section, MAX_LOG_BYTES));
                if !section.ends_with('\n') {
                    masked.push('\n');
                }
            }
            Err(error) => {
                let _ = writeln!(masked, "(could not read it: {})", error.kind());
            }
        }
    }
    let _ = writeln!(masked, "\nMasked: {} items", counts.total());
    masked
}

fn connection(state: &ConnectionState) -> String {
    match state {
        ConnectionState::Connecting => "connecting".to_owned(),
        ConnectionState::Connected => "connected".to_owned(),
        ConnectionState::Reconnecting => "reconnecting".to_owned(),
        ConnectionState::WaitingForKeychain => {
            "waiting for the person to allow keychain access".to_owned()
        }
        ConnectionState::Incompatible { daemon_version } => {
            format!("another version of the background service runs ({daemon_version})")
        }
    }
}

fn describe_daemon(text: &mut String, facts: &Facts) {
    let process = match &facts.daemon {
        Ok(Some(process)) => process,
        Ok(None) => {
            let _ = writeln!(text, "Background service: nothing holds the data folder");
            return;
        }
        Err(error) => {
            let _ = writeln!(
                text,
                "Background service: could not be looked up ({})",
                error.code
            );
            return;
        }
    };
    let _ = writeln!(
        text,
        "Background service: pid {}, {}",
        process.pid(),
        process.executable().display()
    );
    let verified = match process.refusal() {
        None => "yes".to_owned(),
        Some(refusal) => format!("no, {refusal}"),
    };
    let _ = writeln!(text, "  Verified as this app's: {verified}");
    let own = facts
        .daemon_program
        .as_deref()
        .and_then(|program| process.runs_program(program));
    let _ = writeln!(
        text,
        "  Runs this app's own program: {}",
        match own {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unknown",
        }
    );
}

/// The end of `text` within `limit` bytes, from the start of a line.
fn keep_end(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut start = text.len() - limit;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    match text[start..].find('\n') {
        Some(line_end) => &text[start + line_end + 1..],
        None => &text[start..],
    }
}

/// The folder that holds every log, as the daemon and `gui.log` use it.
pub(crate) fn log_folder() -> Result<PathBuf, ApiError> {
    let paths = Paths::from_env().map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(paths.log_dir().to_owned())
}

/// Whether `path` is a folder itself, not a link to one.
pub(crate) fn is_plain_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

#[cfg(test)]
mod tests;
