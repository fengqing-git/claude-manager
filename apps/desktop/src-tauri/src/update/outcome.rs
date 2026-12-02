//! What became of the last Windows update. The setup program records each update in
//! `<install>\installer\update-status.txt`; the helper that waits for it copies the result, or
//! why there is none, to `<data>/app-update/result.txt`. The app opened afterwards shows it once
//! and remembers its attempt in `acknowledged`. Both files are `key=value` lines.

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::Path;

use super::UpdateOutcome;

/// Records are a few short lines; anything longer is not one.
const MAX_RECORD: u64 = 64 * 1024;
const MAX_DETAIL: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) attempt: String,
    pub(crate) version: String,
    pub(crate) result: String,
    pub(crate) stage: String,
    /// Whether files in the installation folder had begun to change.
    pub(crate) changed: bool,
    pub(crate) detail: String,
}

pub(crate) fn parse(text: &str) -> Option<Record> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let fields: HashMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    let attempt = *fields.get("attempt")?;
    let is_attempt = !attempt.is_empty()
        && attempt.len() <= 64
        && attempt.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let version = *fields.get("version")?;
    let is_version = !version.is_empty()
        && version.len() <= 32
        && version
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.');
    let result = *fields.get("result")?;
    if !is_attempt || !is_version || !matches!(result, "running" | "ok" | "failed") {
        return None;
    }
    let stage = fields.get("stage").copied().unwrap_or_default();
    if stage.len() > 32
        || !stage
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    {
        return None;
    }
    let detail: String = fields
        .get("detail")
        .copied()
        .unwrap_or_default()
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_DETAIL)
        .collect();
    Some(Record {
        attempt: attempt.to_owned(),
        version: version.to_owned(),
        result: result.to_owned(),
        stage: stage.to_owned(),
        changed: fields.get("changed") == Some(&"1"),
        detail,
    })
}

const RESULT: &str = "result.txt";
const ACKNOWLEDGED: &str = "acknowledged";
/// The attempts remembered as shown; older ones can't come back, their records being replaced.
const MAX_ACKNOWLEDGED: usize = 16;

/// The outcome of the last update to show, from the helper's records in `records` and the setup
/// program's `status`, once: it is acknowledged as it is returned, together with every other
/// finished attempt read here, so an older record never shows after a newer one.
pub(crate) fn take(records: &Path, status: &Path, current: &str) -> Option<UpdateOutcome> {
    let helper = read(&records.join(RESULT)).and_then(|text| parse(&text));
    let installer = read(status).and_then(|text| parse(&text));
    let acknowledged: Vec<String> = read(&records.join(ACKNOWLEDGED))
        .map(|text| text.lines().map(|line| line.trim().to_owned()).collect())
        .unwrap_or_default();
    let finished: Vec<String> = [&helper, &installer]
        .into_iter()
        .flatten()
        .filter(|record| record.result != "running")
        .map(|record| record.attempt.clone())
        .collect();
    let (attempt, outcome) = decide(helper, installer, &acknowledged, current)?;
    let mut remembered = acknowledged;
    for seen in finished.into_iter().chain([attempt]) {
        if !remembered.contains(&seen) {
            remembered.push(seen);
        }
    }
    let keep = remembered.len().saturating_sub(MAX_ACKNOWLEDGED);
    if let Err(error) = acknowledge(records, &remembered[keep..]) {
        tracing::warn!(%error, "could not note that the update's outcome was shown");
    }
    Some(outcome)
}

/// The record at `path`, when there is a readable one.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn read_record(path: &Path) -> Option<Record> {
    read(path).and_then(|text| parse(&text))
}

/// Notes `attempt` as shown: the app dealt with how it ended while it still ran.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn acknowledge_attempt(records: &Path, attempt: &str) -> io::Result<()> {
    let mut remembered: Vec<String> = read(&records.join(ACKNOWLEDGED))
        .map(|text| text.lines().map(|line| line.trim().to_owned()).collect())
        .unwrap_or_default();
    remembered.retain(|seen| !seen.is_empty() && seen != attempt);
    remembered.push(attempt.to_owned());
    let keep = remembered.len().saturating_sub(MAX_ACKNOWLEDGED);
    acknowledge(records, &remembered[keep..])
}

/// A record's text; the setup program writes in the system's code page, so not always UTF-8.
fn read(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_RECORD)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn acknowledge(records: &Path, attempts: &[String]) -> io::Result<()> {
    cm_platform::create_private_dir(records).map_err(io::Error::other)?;
    let temporary = records.join(format!(".{ACKNOWLEDGED}.{}", std::process::id()));
    std::fs::write(&temporary, attempts.join("\n") + "\n")?;
    std::fs::rename(&temporary, records.join(ACKNOWLEDGED))
}

/// What to show, and the attempt to acknowledge: the helper's record first, as it saw the whole
/// attempt; then the setup program's own, for updates an older app started without the helper.
/// A setup program still `running` is not over yet, so it shows nothing.
pub(crate) fn decide(
    helper: Option<Record>,
    installer: Option<Record>,
    acknowledged: &[String],
    current: &str,
) -> Option<(String, UpdateOutcome)> {
    [helper, installer]
        .into_iter()
        .flatten()
        .filter(|record| !acknowledged.contains(&record.attempt))
        .find_map(|record| {
            let outcome = match record.result.as_str() {
                "ok" if record.version == current => UpdateOutcome::Updated {
                    version: record.version,
                },
                "failed" => UpdateOutcome::Failed {
                    version: record.version,
                    stage: record.stage,
                    changed: record.changed,
                    detail: record.detail,
                },
                _ => return None,
            };
            Some((record.attempt, outcome))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(attempt: &str, version: &str, result: &str) -> Record {
        Record {
            attempt: attempt.to_owned(),
            version: version.to_owned(),
            result: result.to_owned(),
            stage: String::new(),
            changed: false,
            detail: String::new(),
        }
    }

    #[test]
    fn reads_what_the_setup_program_writes() {
        let text = "attempt=20261117083015\r\nversion=0.1.32\r\nresult=failed\r\nstage=in_use\r\n\
                    changed=0\r\ndetail=cm-daemon.exe, xray.exe\r\n";
        assert_eq!(
            parse(text),
            Some(Record {
                stage: "in_use".to_owned(),
                detail: "cm-daemon.exe, xray.exe".to_owned(),
                ..record("20261117083015", "0.1.32", "failed")
            })
        );
    }

    #[test]
    fn reads_powershell_utf8_with_its_byte_order_mark() {
        let text = "\u{feff}attempt=ab12\r\nversion=0.1.32\r\nresult=ok\r\nstage=\r\nchanged=1\r\ndetail=\r\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.result, "ok");
        assert!(parsed.changed);
    }

    #[test]
    fn refuses_records_that_are_not_ones() {
        for text in [
            "",
            "version=0.1.32\nresult=ok",
            "attempt=a b\nversion=0.1.32\nresult=ok",
            "attempt=ab\nversion=0.1.32;x\nresult=ok",
            "attempt=ab\nversion=0.1.32\nresult=maybe",
            "attempt=ab\nversion=0.1.32\nresult=failed\nstage=../x",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn drops_control_characters_and_bounds_the_detail() {
        let long = "x".repeat(2000);
        let text = format!("attempt=ab\nversion=1.0.0\nresult=failed\ndetail=a\u{1b}[31m{long}");
        let detail = parse(&text).unwrap().detail;
        assert!(detail.starts_with("a[31m"));
        assert_eq!(detail.chars().count(), MAX_DETAIL);
    }

    #[test]
    fn an_update_to_this_version_says_so_once() {
        let installed = Some(record("a1", "0.1.32", "ok"));
        assert_eq!(
            decide(installed.clone(), None, &[], "0.1.32"),
            Some((
                "a1".to_owned(),
                UpdateOutcome::Updated {
                    version: "0.1.32".to_owned()
                }
            ))
        );
        assert_eq!(decide(installed, None, &["a1".to_owned()], "0.1.32"), None);
    }

    #[test]
    fn an_older_apps_update_is_read_from_the_setup_programs_record() {
        let installer = Some(record("20261117", "0.1.32", "ok"));
        assert!(matches!(
            decide(None, installer, &["previous".to_owned()], "0.1.32"),
            Some((_, UpdateOutcome::Updated { .. }))
        ));
    }

    #[test]
    fn the_helpers_record_comes_first() {
        let helper = Some(Record {
            stage: "timeout".to_owned(),
            ..record("a2", "0.1.32", "failed")
        });
        let installer = Some(record("a2", "0.1.32", "running"));
        let (attempt, outcome) = decide(helper, installer, &[], "0.1.31").unwrap();
        assert_eq!(attempt, "a2");
        assert!(matches!(outcome, UpdateOutcome::Failed { stage, .. } if stage == "timeout"));
    }

    #[test]
    fn nothing_shows_while_the_setup_program_runs_or_for_another_version() {
        assert_eq!(
            decide(None, Some(record("a3", "0.1.32", "running")), &[], "0.1.31"),
            None
        );
        assert_eq!(
            decide(None, Some(record("a3", "0.1.32", "ok")), &[], "0.1.31"),
            None
        );
    }

    #[test]
    fn an_outcome_shows_once_across_launches() {
        let folder = tempfile::tempdir().unwrap();
        let records = folder.path().join("app-update");
        let status = folder.path().join("update-status.txt");
        std::fs::write(
            &status,
            b"attempt=a5\r\nversion=0.1.32\r\nresult=failed\r\nstage=in_use\r\nchanged=0\r\ndetail=x\xe9.exe\r\n",
        )
        .unwrap();
        assert!(matches!(
            take(&records, &status, "0.1.31"),
            Some(UpdateOutcome::Failed { stage, .. }) if stage == "in_use"
        ));
        assert_eq!(take(&records, &status, "0.1.31"), None);
        std::fs::write(
            records.join(RESULT),
            "\u{feff}attempt=a6\r\nversion=0.1.32\r\nresult=ok\r\nstage=\r\nchanged=1\r\ndetail=\r\n",
        )
        .unwrap();
        assert_eq!(
            take(&records, &status, "0.1.32"),
            Some(UpdateOutcome::Updated {
                version: "0.1.32".to_owned()
            })
        );
        assert_eq!(take(&records, &status, "0.1.32"), None);
    }

    #[test]
    fn an_attempt_the_app_dealt_with_never_shows() {
        let folder = tempfile::tempdir().unwrap();
        let records = folder.path().join("app-update");
        let status = folder.path().join("update-status.txt");
        std::fs::write(
            &status,
            "attempt=a7\r\nversion=0.1.56\r\nresult=failed\r\nstage=patch\r\nchanged=0\r\ndetail=\r\n",
        )
        .unwrap();
        assert_eq!(read_record(&status).unwrap().stage, "patch");
        acknowledge_attempt(&records, "a7").unwrap();
        acknowledge_attempt(&records, "a7").unwrap();
        assert_eq!(take(&records, &status, "0.1.55"), None);
        let remembered = std::fs::read_to_string(records.join(ACKNOWLEDGED)).unwrap();
        assert_eq!(remembered.lines().filter(|line| *line == "a7").count(), 1);
    }

    #[test]
    fn outcomes_are_tagged_for_the_interface() {
        let failed = UpdateOutcome::Failed {
            version: "0.1.32".to_owned(),
            stage: "in_use".to_owned(),
            changed: false,
            detail: "xray.exe".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(failed).unwrap(),
            serde_json::json!({
                "kind": "failed", "version": "0.1.32", "stage": "in_use", "changed": false,
                "detail": "xray.exe"
            })
        );
    }
}
