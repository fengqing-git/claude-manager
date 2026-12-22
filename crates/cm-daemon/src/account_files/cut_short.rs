//! Deletions an earlier daemon did not get to the end of, in the data folder: the files of an
//! account that the database still has go back from the trash. What it had in a place follows
//! once that is there (`super::leftovers`).

use std::io;
use std::path::{Path, PathBuf};

use cm_model::InstanceId;

use super::trash;
use crate::errors::Chain;
use crate::folder_move::rename_when_free;

/// In the folder of every account that has a disk. It is erased before everything else, so a
/// trashed folder that has it is of an account the database never forgot.
const RECORD: &str = "instance.json";

/// Puts what `accounts`, all that the database has, have in `trash_dir` back into `instances`.
/// Blocking. Answers what could not go back, which must not be erased.
pub(crate) fn undo_cut_short(
    trash_dir: &Path,
    instances: &Path,
    accounts: &[InstanceId],
) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(trash_dir) else {
        return Vec::new();
    };
    let mut kept = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let named = entry.file_name().to_str().and_then(trash::account_of);
        let Some(id) = named.filter(|id| accounts.contains(id)) else {
            continue;
        };
        let trashed = entry.path();
        // A disk that a move left here has none.
        let has_record = matches!(trash::is_folder(&trashed), Ok(true))
            && trashed.join(RECORD).try_exists().unwrap_or(true);
        if !has_record {
            continue;
        }
        match put_back(&trashed, &instances.join(id.to_string())) {
            Ok(()) => {
                tracing::info!(instance = %id, "put back the files of an account that was not deleted after all");
            }
            Err(error) => {
                tracing::warn!(instance = %id, folder = %trashed.display(), error = %Chain(&error), "an account's files stay in the trash");
                kept.push(trashed);
            }
        }
    }
    kept
}

fn put_back(trashed: &Path, folder: &Path) -> io::Result<()> {
    if trash::is_folder(folder)? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the account has a folder again",
        ));
    }
    rename_when_free(trashed, folder)
}

/// Erases the folder of an account that the database no longer has. Blocking.
pub(super) fn erase_own(trashed: &Path) {
    let _ = std::fs::remove_file(trashed.join(RECORD));
    crate::handlers::instances::erase(trashed);
}

#[cfg(test)]
#[path = "cut_short_tests.rs"]
mod tests;
