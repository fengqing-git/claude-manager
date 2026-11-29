//! One line per tool call in the account's state folder: which tool, how long, whether it
//! failed. Never arguments or results: they may hold typed text, commands or screenshots.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The log is moved aside past this size, keeping one previous file.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) struct Audit {
    path: PathBuf,
    account: String,
    write: Mutex<()>,
}

impl Audit {
    pub(crate) fn new(state: PathBuf, account: Option<String>) -> Self {
        Self {
            path: state.join("calls.log"),
            account: account.unwrap_or_default(),
            write: Mutex::new(()),
        }
    }

    pub(crate) fn record(&self, tool: &str, elapsed: Duration, is_error: bool) {
        let _write = self
            .write
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if fs::metadata(&self.path).is_ok_and(|metadata| metadata.len() > MAX_BYTES) {
            let _ = fs::rename(&self.path, self.path.with_extension("log.1"));
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let line = format!(
            "{now}\t{}\t{tool}\t{}ms\t{}\n",
            self.account,
            elapsed.as_millis(),
            if is_error { "error" } else { "ok" }
        );
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_one_line_per_call() {
        let folder = tempfile::tempdir().unwrap();
        let audit = Audit::new(folder.path().to_owned(), Some("Test1".into()));
        audit.record("screenshot", Duration::from_millis(42), false);
        audit.record("run", Duration::from_millis(7), true);
        let text = fs::read_to_string(folder.path().join("calls.log")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("\tTest1\tscreenshot\t42ms\tok"));
        assert!(lines[1].ends_with("\trun\t7ms\terror"));
    }
}
