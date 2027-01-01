//! What is kept of conversations on this computer (`crate::chat::agy::kept`), as far as agy goes on
//! with them elsewhere: how much of one the copy has, and when that of one goes which agy has no
//! more. That stays for a while, for agy may have it again, as where its files were out of reach.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use cm_conversations::is_uuid;

use crate::chat::agy::kept;

/// Under the account's folder, as `kept` has them.
const COPIES: &str = "agy-conversations";
const PAST: &str = "past.jsonl";
/// In the folder of each: the stamp agy's own files had as the copy was made.
const STAMP: &str = "stamp";
/// In the folder of one that is too long to be kept: the stamp it had then.
const TOO_LONG: &str = "too-long";
/// In the folder of one that agy has no more: written when that was seen.
const UNLISTED: &str = "unlisted";
const UNLISTED_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// `None` for what no conversation is called.
fn folder_of(account: &Path, conversation: &str) -> Option<PathBuf> {
    let name = is_uuid(conversation).then(|| conversation.to_ascii_lowercase())?;
    Some(account.join(COPIES).join(name))
}

/// When the copy was last written, and how long it is; `None` where there is none. Blocking, as
/// all else here.
pub(crate) fn written(account: &Path, conversation: &str) -> Option<(SystemTime, u64)> {
    let past = folder_of(account, conversation)?.join(PAST);
    let found = std::fs::metadata(past).ok()?;
    Some((found.modified().ok()?, found.len()))
}

/// That at which all that agy had is in the copy; without one there is nothing it could be of.
pub(super) fn whole_at(account: &Path, conversation: &str) -> Option<String> {
    kept::past(account, conversation)?;
    stamp(account, conversation)
}

/// That which the copy was made at.
fn stamp(account: &Path, conversation: &str) -> Option<String> {
    std::fs::read_to_string(folder_of(account, conversation)?.join(STAMP)).ok()
}

pub(super) fn note_stamp(account: &Path, conversation: &str, stamp: &str) -> io::Result<()> {
    match folder_of(account, conversation) {
        Some(folder) => std::fs::write(folder.join(STAMP), stamp),
        None => Ok(()),
    }
}

/// That at which it was too long to be kept.
pub(super) fn too_long(account: &Path, conversation: &str) -> Option<String> {
    std::fs::read_to_string(folder_of(account, conversation)?.join(TOO_LONG)).ok()
}

pub(super) fn note_too_long(account: &Path, conversation: &str, stamp: &str) -> io::Result<()> {
    let Some(folder) = folder_of(account, conversation) else {
        return Ok(());
    };
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join(TOO_LONG), stamp)
}

/// Whether there is anything in it to read that nobody read when it had this stamp.
pub(super) fn is_new(account: &Path, conversation: &str, stamp: &str) -> bool {
    let has_read = |at: Option<String>| at.as_deref() == Some(stamp);
    !has_read(self::stamp(account, conversation)) && !has_read(too_long(account, conversation))
}

/// `there` are all that agy has of the account's.
pub(super) fn settle(account: &Path, there: &HashSet<String>, now: SystemTime) -> io::Result<()> {
    let folders = match std::fs::read_dir(account.join(COPIES)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        folders => folders?,
    };
    for folder in folders {
        let folder = folder?;
        let name = folder.file_name();
        let Some(name) = name.to_str().filter(|name| is_uuid(name)) else {
            continue;
        };
        let mark = folder.path().join(UNLISTED);
        let since = std::fs::metadata(&mark)
            .and_then(|mark| mark.modified())
            .ok();
        match since {
            Some(_) if there.contains(name) => std::fs::remove_file(mark)?,
            None if !there.contains(name) => std::fs::write(mark, "")?,
            Some(since)
                if now
                    .duration_since(since)
                    .is_ok_and(|age| age >= UNLISTED_FOR) =>
            {
                kept::remove(account, name)?;
            }
            Some(_) | None => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const ONE: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    const OTHER: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    fn copy(account: &Path, name: &str) -> PathBuf {
        account.join(COPIES).join(name)
    }

    #[test]
    fn one_that_agy_has_no_more_stays_for_a_month() {
        let account = tempfile::tempdir().unwrap();
        let account = account.path();
        for name in [ONE, OTHER, "not a conversation"] {
            std::fs::create_dir_all(copy(account, name).join("images")).unwrap();
        }
        let there = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let now = SystemTime::now();
        let later = now + UNLISTED_FOR + Duration::from_secs(60);
        settle(account, &there(&[OTHER]), now).unwrap();
        settle(account, &there(&[OTHER]), now).unwrap();
        assert!(copy(account, ONE).exists());
        // It was there again meanwhile, so the month begins anew.
        settle(account, &there(&[ONE, OTHER]), later).unwrap();
        settle(account, &there(&[OTHER]), later).unwrap();
        assert!(copy(account, ONE).exists());
        settle(account, &there(&[OTHER]), later).unwrap();
        assert!(!copy(account, ONE).exists());
        assert!(copy(account, OTHER).exists() && copy(account, "not a conversation").exists());
    }

    #[test]
    fn one_that_is_too_long_is_not_new_until_somebody_goes_on_with_it() {
        let account = tempfile::tempdir().unwrap();
        let account = account.path();
        assert!(is_new(account, ONE, "1.2/"));
        note_too_long(account, ONE, "1.2/").unwrap();
        assert!(!is_new(account, ONE, "1.2/") && is_new(account, ONE, "3.4/"));
        assert_eq!(written(account, ONE), None);
        note_stamp(account, ONE, "3.4/").unwrap();
        assert_eq!(whole_at(account, ONE), None);
        assert!(!is_new(account, ONE, "3.4/") && is_new(account, OTHER, "1.2/"));
    }
}
