//! Settles the database writes a browser was ended in the middle of, before it starts again.
//!
//! The browser refuses to start while a database it checks for account data has a journal with
//! content, and only a browser ended mid-write leaves one. Nothing else would ever settle that
//! journal, because the browser that would is the one that refuses to start, so the account's
//! browser would stay unavailable for good. This settles it as SQLite does on the next open, while
//! the account's browser is closed:
//!
//! - a hot journal (synced before the database file changed) is rolled back by SQLite itself;
//! - a journal whose header is still zero was never synced, so the database file was never
//!   touched; SQLite ignores it and the next write overwrites it, so it is removed.
//!
//! Both happen under the database's write lock, so a database a running browser holds is left
//! untouched.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

const JOURNAL_SUFFIX: &str = "-journal";
/// SQLite's journal magic, written only once the journal is synced.
const JOURNAL_MAGIC_LEN: usize = 8;

/// Settles the journals left beside the databases the browser checks, and returns how many.
pub(super) fn recover(profile: &Path) -> usize {
    let mut settled = 0;
    for directory in database_directories(profile) {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(database) = name
                .to_str()
                .and_then(|name| name.strip_suffix(JOURNAL_SUFFIX))
                .filter(|database| !database.is_empty())
            else {
                continue;
            };
            match settle(&directory.join(database), &entry.path()) {
                Ok(true) => {
                    settled += 1;
                    tracing::info!(database, "settled a browser database left half written");
                }
                Ok(false) => {}
                Err(error) => tracing::warn!(
                    database,
                    %error,
                    "could not settle a browser database left half written"
                ),
            }
        }
    }
    settled
}

/// The folders where the browser's pre-start check reads databases.
fn database_directories(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for profile in folders(root).into_iter().filter(|path| is_profile(path)) {
        found.push(profile.join("Network"));
        for extension in folders(&profile.join("Storage").join("ext")) {
            for partition in folders(&extension) {
                found.push(partition.join("Network"));
                found.push(partition);
            }
        }
        found.push(profile);
    }
    found
}

fn folders(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

fn is_profile(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    matches!(name, "Default" | "System Profile" | "Guest Profile")
        || name
            .strip_prefix("Profile ")
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Returns whether a journal with content was settled.
fn settle(database: &Path, journal: &Path) -> io::Result<bool> {
    if !plain_file(journal)?.is_some_and(|length| length > 0)
        || !plain_file(database)?.is_some_and(|length| length > 0)
    {
        return Ok(false);
    }
    let connection = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(io::Error::other)?;
    connection
        .busy_timeout(Duration::ZERO)
        .map_err(io::Error::other)?;
    // The write lock comes after the shared lock, where SQLite plays a hot journal back; it fails
    // while anything else is writing the database.
    connection
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(io::Error::other)?;
    let settled = remove_unsynced(journal);
    let ended = connection.execute_batch("ROLLBACK");
    connection
        .close()
        .map_err(|(_, error)| io::Error::other(error))?;
    ended.map_err(io::Error::other)?;
    settled
}

/// Removes what is left of a journal SQLite does not play back. Called under the write lock.
fn remove_unsynced(journal: &Path) -> io::Result<bool> {
    let mut header = Vec::with_capacity(JOURNAL_MAGIC_LEN);
    match File::open(journal) {
        Ok(file) => {
            file.take(JOURNAL_MAGIC_LEN as u64)
                .read_to_end(&mut header)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
    }
    if header.is_empty() {
        return Ok(true);
    }
    if header.iter().any(|byte| *byte != 0) {
        return Ok(false);
    }
    fs::remove_file(journal)?;
    Ok(true)
}

/// The length of a regular file, not a link; on Unix also owned by this user under one name only
/// (on Windows the profile folder's own access check covers that). `None` for anything else.
fn plain_file(path: &Path) -> io::Result<Option<u64>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.file_type().is_file() {
        return Ok(None);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.uid() != nix::unistd::geteuid().as_raw() || metadata.nlink() != 1 {
            return Ok(None);
        }
    }
    Ok(Some(metadata.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: i64 = 400;

    fn old_value(id: i64) -> String {
        format!("old-{id:04}-{}", "x".repeat(200))
    }

    fn private_file(path: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        }
        #[cfg(not(unix))]
        let _ = path;
    }

    fn journal_of(database: &Path) -> PathBuf {
        PathBuf::from(format!("{}{JOURNAL_SUFFIX}", database.display()))
    }

    fn filled(path: &Path, setup: &str) -> Connection {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch(&format!(
                "PRAGMA journal_mode=TRUNCATE; {setup}
                 CREATE TABLE cookies (id INTEGER PRIMARY KEY, value TEXT NOT NULL);"
            ))
            .unwrap();
        for id in 0..ROWS {
            connection
                .execute(
                    "INSERT INTO cookies (id, value) VALUES (?1, ?2)",
                    (id, old_value(id)),
                )
                .unwrap();
        }
        connection
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Stage {
        /// Ended while the change was still building: the database file is untouched and the
        /// journal's header is zero.
        Building,
        /// Ended while the change was reaching the database file: the journal is hot.
        Writing,
    }

    impl Stage {
        /// Runs `change`, which opens a transaction, and leaves it at this stage.
        fn reach(self, connection: &Connection, change: &str) {
            connection.execute_batch(change).unwrap();
            if self == Self::Writing {
                // Write the change into the database file as a full cache spills it, syncing the
                // journal first. A small cache_size does not make it spill: the bundled SQLite
                // (SQLITE_ENABLE_MEMORY_MANAGEMENT) shares one page cache across the process, so
                // this connection takes over idle pages of other connections, such as other
                // tests', and can keep the whole database cached.
                connection.cache_flush().unwrap();
            }
        }
    }

    /// SQLite fills in a journal's header only when it syncs the journal.
    fn has_synced_header(journal: &[u8]) -> bool {
        journal[..JOURNAL_MAGIC_LEN].iter().any(|byte| *byte != 0)
    }

    /// Copies a database and its journal while a write is half done, as a browser ended at that
    /// moment leaves them, into `<root>/<relative>`.
    fn crashed_database(root: &Path, relative: &str, stage: Stage) -> PathBuf {
        let source = tempfile::tempdir().unwrap();
        let path = source.path().join("source");
        let connection = filled(&path, "");
        let change = match stage {
            Stage::Building => "BEGIN; UPDATE cookies SET value = 'new-' || id WHERE id = 3;",
            Stage::Writing => {
                "BEGIN; UPDATE cookies SET value = 'new-' || id || '-' || substr(value, 10);"
            }
        };
        stage.reach(&connection, change);
        let target = root.join(relative);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(&path, &target).unwrap();
        fs::copy(journal_of(&path), journal_of(&target)).unwrap();
        connection.execute_batch("ROLLBACK").unwrap();
        private_file(&target);
        private_file(&journal_of(&target));
        let header = fs::read(journal_of(&target)).unwrap();
        assert!(header.len() > JOURNAL_MAGIC_LEN);
        assert_eq!(has_synced_header(&header), stage == Stage::Writing);
        target
    }

    fn values(path: &Path) -> Vec<String> {
        // Read the file as it is, without letting SQLite act on a journal next to it.
        let uri = format!("file:{}?immutable=1", path.display());
        let connection = Connection::open_with_flags(
            uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )
        .unwrap();
        let mut statement = connection
            .prepare("SELECT value FROM cookies ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// A temporary profile under its real path: the daemon passes the browser a canonical profile,
    /// and SQLite refuses a path through a link such as macOS's `/tmp`.
    fn profile() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        (directory, root)
    }

    fn journal_left(database: &Path) -> Option<u64> {
        fs::metadata(journal_of(database))
            .ok()
            .map(|metadata| metadata.len())
    }

    #[test]
    fn settles_databases_the_browser_was_ended_writing() {
        let (_directory, root) = profile();
        let databases = [
            crashed_database(&root, "Default/Cookies", Stage::Writing),
            crashed_database(&root, "Default/Network/Cookies", Stage::Building),
            crashed_database(
                &root,
                "Profile 2/Storage/ext/abcdefghijklmnop/def/Network/Cookies",
                Stage::Writing,
            ),
            crashed_database(&root, "Profile 2/Login Data", Stage::Building),
        ];
        // The hot journal's change already reached the database file.
        assert!(
            values(&databases[0])
                .iter()
                .any(|value| value.starts_with("new-"))
        );

        assert_eq!(recover(&root), databases.len());

        let expected: Vec<_> = (0..ROWS).map(old_value).collect();
        for database in &databases {
            assert!(journal_left(database).is_none_or(|length| length == 0));
            assert_eq!(values(database), expected);
            let connection = Connection::open(database).unwrap();
            let check: String = connection
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .unwrap();
            assert_eq!(check, "ok");
        }
        assert_eq!(recover(&root), 0);
    }

    #[test]
    fn leaves_a_database_that_a_running_browser_is_writing() {
        for (locking, stage) in [
            ("PRAGMA locking_mode=EXCLUSIVE;", Stage::Building),
            ("PRAGMA locking_mode=EXCLUSIVE;", Stage::Writing),
            ("", Stage::Building),
            ("", Stage::Writing),
        ] {
            let (_directory, root) = profile();
            let path = root.join("Default/Cookies");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let browser = filled(&path, locking);
            let change = match stage {
                Stage::Building => "BEGIN; UPDATE cookies SET value = 'new-' || id WHERE id = 7;",
                Stage::Writing => "BEGIN; UPDATE cookies SET value = 'new-' || id;",
            };
            stage.reach(&browser, change);
            let before = fs::read(journal_of(&path)).unwrap();
            assert!(before.len() > JOURNAL_MAGIC_LEN);
            assert_eq!(has_synced_header(&before), stage == Stage::Writing);

            assert_eq!(recover(&root), 0);

            assert_eq!(fs::read(journal_of(&path)).unwrap(), before);
            browser.execute_batch("COMMIT").unwrap();
            let changed: String = browser
                .query_row("SELECT value FROM cookies WHERE id = 7", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(changed, "new-7");
        }
    }

    #[cfg(unix)]
    fn linked_databases(root: &Path) -> Vec<PathBuf> {
        let target = crashed_database(root, "target/Cookies", Stage::Building);
        let link = root.join("Default/Cookies");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        fs::copy(journal_of(&target), journal_of(&link)).unwrap();
        let shared = crashed_database(root, "Default/Login Data", Stage::Building);
        fs::hard_link(&shared, root.join("Login Data copy")).unwrap();
        vec![target, link, shared]
    }

    #[cfg(not(unix))]
    fn linked_databases(_: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    #[test]
    fn skips_links_shared_files_and_folders_outside_the_checked_ones() {
        let (_directory, root) = profile();
        let mut untouched = vec![
            crashed_database(&root, "Default/IndexedDB/Cookies", Stage::Building),
            crashed_database(&root, "Cookies", Stage::Building),
            crashed_database(&root, "Profile x/Cookies", Stage::Writing),
        ];
        untouched.extend(linked_databases(&root));

        assert_eq!(recover(&root), 0);

        for database in &untouched {
            assert!(journal_left(database).is_some_and(|length| length > 0));
        }
    }
}
