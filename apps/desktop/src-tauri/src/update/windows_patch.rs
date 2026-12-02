//! Windows patches (`docs/release.md` 〈增量更新〉): the patch is a setup program, started with
//! administrator rights like the whole one, which first writes the changed files beside the
//! installed ones and checks them while this app still runs, and records `stage=staged` in its
//! `update-status.txt`. Only then does the app hand over and quit. A patch that doesn't fit
//! (`stage=patch`) changes nothing: the app installs the whole release instead, right away.
//!
//! A patch gets one try per version: a later attempt at the same version (after one that did not
//! finish, for whatever reason) installs the whole release.

use std::io;
use std::path::Path;

use super::outcome::Record;

/// Where the shell notes the version whose patch it tried, beside the update records.
const TRIED: &str = "patch-tried";

/// What the patch's setup program has said about this attempt so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Progress {
    /// Still checking and writing files, or not started yet.
    Waiting,
    /// The new files are in place beside the installed ones: the app may quit.
    Staged,
    /// The patch doesn't fit this installation; nothing changed.
    PatchFailed { detail: String },
    /// It stopped for a reason a whole release would stop for too.
    Failed {
        stage: String,
        changed: bool,
        detail: String,
    },
    /// It ended without saying how.
    Ended,
}

/// The progress `record` (the setup program's, if any) tells for `attempt`.
pub(crate) fn progress(record: Option<Record>, attempt: &str, has_ended: bool) -> Progress {
    let record = record.filter(|record| record.attempt == attempt);
    match record {
        Some(record) if record.result == "failed" && record.stage == "patch" => {
            Progress::PatchFailed {
                detail: record.detail,
            }
        }
        Some(record) if record.result == "failed" => Progress::Failed {
            stage: record.stage,
            changed: record.changed,
            detail: record.detail,
        },
        Some(record)
            if record.result == "ok"
                || (record.result == "running" && record.stage == "staged") =>
        {
            Progress::Staged
        }
        _ if has_ended => Progress::Ended,
        _ => Progress::Waiting,
    }
}

/// Whether this version's patch was tried before.
pub(crate) fn tried(records: &Path, version: &str) -> bool {
    std::fs::read_to_string(records.join(TRIED)).is_ok_and(|text| text.trim() == version)
}

pub(crate) fn mark_tried(records: &Path, version: &str) -> io::Result<()> {
    cm_platform::create_private_dir(records).map_err(io::Error::other)?;
    let temporary = records.join(format!(".{TRIED}.{}", std::process::id()));
    std::fs::write(&temporary, format!("{version}\n"))?;
    std::fs::rename(&temporary, records.join(TRIED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::outcome::parse;

    fn record(text: &str) -> Option<Record> {
        parse(text)
    }

    #[test]
    fn the_app_quits_only_once_the_files_are_staged() {
        let staged = "attempt=ab12\r\nversion=0.1.56\r\nresult=running\r\nstage=staged\r\nchanged=0\r\ndetail=\r\n";
        assert_eq!(progress(record(staged), "ab12", false), Progress::Staged);
        let running = "attempt=ab12\r\nversion=0.1.56\r\nresult=running\r\nstage=\r\nchanged=0\r\ndetail=\r\n";
        assert_eq!(progress(record(running), "ab12", false), Progress::Waiting);
        assert_eq!(progress(None, "ab12", false), Progress::Waiting);
    }

    #[test]
    fn a_patch_that_does_not_fit_is_told_apart_from_other_failures() {
        let patch = "attempt=ab12\r\nversion=0.1.56\r\nresult=failed\r\nstage=patch\r\nchanged=0\r\ndetail=cm-patch 1\r\n";
        assert_eq!(
            progress(record(patch), "ab12", true),
            Progress::PatchFailed {
                detail: "cm-patch 1".into()
            }
        );
        let folder = "attempt=ab12\r\nversion=0.1.56\r\nresult=failed\r\nstage=folder\r\nchanged=0\r\ndetail=D:\\ reason=link code=900\r\n";
        assert!(matches!(
            progress(record(folder), "ab12", true),
            Progress::Failed { stage, changed: false, .. } if stage == "folder"
        ));
    }

    #[test]
    fn another_attempts_record_says_nothing() {
        let old = "attempt=0099\r\nversion=0.1.55\r\nresult=failed\r\nstage=patch\r\nchanged=0\r\ndetail=\r\n";
        assert_eq!(progress(record(old), "ab12", false), Progress::Waiting);
        assert_eq!(progress(record(old), "ab12", true), Progress::Ended);
    }

    #[test]
    fn a_patch_is_tried_once_per_version() {
        let folder = tempfile::tempdir().unwrap();
        let records = folder.path().join("app-update");
        assert!(!tried(&records, "0.1.56"));
        mark_tried(&records, "0.1.56").unwrap();
        assert!(tried(&records, "0.1.56"));
        assert!(!tried(&records, "0.1.57"));
        mark_tried(&records, "0.1.57").unwrap();
        assert!(!tried(&records, "0.1.56"));
        assert!(tried(&records, "0.1.57"));
    }
}
