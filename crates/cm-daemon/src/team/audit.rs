//! One line per tool call of a main account, in `instances/<leader>/team/calls.log`, as
//! `cm-hostctl` keeps its own: when, which account, which tool, how long, whether it failed.
//! Never arguments or results: they hold the task and the report.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cm_model::InstanceId;

/// The log is moved aside past this size, keeping one previous file.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Blocking.
pub(super) fn record(
    instances: &Path,
    leader: InstanceId,
    account: &str,
    tool: &str,
    elapsed: Duration,
    is_error: bool,
) {
    let folder = super::report::folder(instances, leader);
    if fs::create_dir_all(&folder).is_err() {
        return;
    }
    let path = folder.join("calls.log");
    if fs::metadata(&path).is_ok_and(|metadata| metadata.len() > MAX_BYTES) {
        let _ = fs::rename(&path, path.with_extension("log.1"));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let line = format!(
        "{now}\t{account}\t{tool}\t{}ms\t{}\n",
        elapsed.as_millis(),
        if is_error { "error" } else { "ok" }
    );
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_one_line_per_call_without_content() {
        let dir = tempfile::tempdir().unwrap();
        let leader = InstanceId::generate();
        record(
            dir.path(),
            leader,
            "Main",
            "delegate",
            Duration::from_millis(12),
            false,
        );
        record(
            dir.path(),
            leader,
            "Main",
            "wait",
            Duration::from_millis(3),
            true,
        );
        let text =
            fs::read_to_string(super::super::report::folder(dir.path(), leader).join("calls.log"))
                .unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("\tMain\tdelegate\t12ms\tok"));
        assert!(lines[1].ends_with("\twait\t3ms\terror"));
    }
}
