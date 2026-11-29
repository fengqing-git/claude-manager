//! One line per tool call in `instances/<account>/ssh/calls.log`: when, which account, which
//! tool, which server, how long, whether it failed. Never commands, paths or output.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cm_model::InstanceId;

/// The log is moved aside past this size, keeping one previous file.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

pub(super) struct Call<'a> {
    pub(super) account: &'a str,
    pub(super) tool: &'a str,
    /// A registered server's name (plain characters only), or `-`.
    pub(super) server: &'a str,
    pub(super) elapsed: Duration,
    pub(super) is_error: bool,
}

/// Blocking.
pub(super) fn record(instances: &Path, instance: InstanceId, call: &Call<'_>) {
    let folder = instances.join(instance.to_string()).join("ssh");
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
    let account: String = call
        .account
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let line = format!(
        "{now}\t{account}\t{}\t{}\t{}ms\t{}\n",
        call.tool,
        call.server,
        call.elapsed.as_millis(),
        if call.is_error { "error" } else { "ok" }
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
        let instance = InstanceId::generate();
        for (tool, server, is_error) in [("run", "prod", false), ("upload", "-", true)] {
            record(
                dir.path(),
                instance,
                &Call {
                    account: "Work\n",
                    tool,
                    server,
                    elapsed: Duration::from_millis(7),
                    is_error,
                },
            );
        }
        let text = fs::read_to_string(dir.path().join(instance.to_string()).join("ssh/calls.log"))
            .unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].ends_with("\tWork \trun\tprod\t7ms\tok"),
            "{}",
            lines[0]
        );
        assert!(lines[1].ends_with("\tupload\t-\t7ms\terror"));
    }
}
