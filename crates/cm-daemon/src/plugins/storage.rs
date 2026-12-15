//! A plugin's own keys and files in its data folder, which only the daemon touches: keys in
//! one SQLite file, files under `files/`, and together no more than the plugin's quota.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cm_plugin_channel::ApiError;
use rusqlite::{Connection, OptionalExtension, params};

use super::grant::Tier;

const MIB: u64 = 1024 * 1024;
pub(crate) const MAX_KEY_BYTES: usize = 512;
pub(crate) const MAX_VALUE_BYTES: usize = MIB as usize;
pub(crate) const MAX_FILE_BYTES: usize = 10 * MIB as usize;
const MAX_SEGMENTS: usize = 8;
const MAX_PATH_BYTES: usize = 255;
const MAX_SEGMENT_CHARS: usize = 100;
const KEYS_FILE: &str = "kv.sqlite3";
const FILES: &str = "files";

/// How much a plugin of `tier` may keep; `None` for no limit.
fn quota(tier: Tier) -> Option<u64> {
    match tier {
        Tier::Regular => Some(100 * MIB),
        Tier::Partner => Some(500 * MIB),
        Tier::Official => None,
    }
}

#[derive(Debug)]
struct Inner {
    root: PathBuf,
    keys: Option<Connection>,
    /// Bytes of keys, values and files, counted once and then kept up to date.
    usage: Option<u64>,
}

/// One plugin's storage.
#[derive(Debug, Clone)]
pub(crate) struct Storage {
    inner: Arc<Mutex<Inner>>,
    quota: Option<u64>,
}

fn failed(error: impl std::fmt::Display) -> ApiError {
    tracing::warn!(%error, "a plugin's storage failed");
    ApiError::internal("the plugin's storage failed")
}

fn full(limit: u64) -> ApiError {
    ApiError::denied("the plugin's storage is full")
        .with_app_code("storage_full")
        .with_param("limit", limit.to_string())
}

pub(crate) fn check_key(key: &str) -> Result<(), ApiError> {
    if key.is_empty() || key.len() > MAX_KEY_BYTES {
        return Err(ApiError::invalid(format!(
            "a key has 1 to {MAX_KEY_BYTES} bytes"
        )));
    }
    Ok(())
}

pub(crate) fn check_value(value: &str) -> Result<(), ApiError> {
    if value.len() > MAX_VALUE_BYTES {
        return Err(ApiError::invalid("a value has at most 1 MiB").with_app_code("too_large"));
    }
    Ok(())
}

/// The segments of `path`, if it is one a plugin may use.
pub(crate) fn check_path(path: &str) -> Result<Vec<&str>, ApiError> {
    let segments: Vec<&str> = path.split('/').collect();
    let fits = path.len() <= MAX_PATH_BYTES
        && segments.len() <= MAX_SEGMENTS
        && segments.iter().all(|segment| {
            !segment.is_empty()
                && segment.len() <= MAX_SEGMENT_CHARS
                && !segment.starts_with('.')
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        });
    if fits {
        Ok(segments)
    } else {
        Err(ApiError::invalid(
            "a path has at most 8 segments and 255 bytes; each segment 1 to 100 of A-Z, a-z, \
             0-9, '.', '_', '-', not starting with '.'",
        ))
    }
}

impl Storage {
    pub(crate) fn new(root: PathBuf, tier: Tier) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                root,
                keys: None,
                usage: None,
            })),
            quota: quota(tier),
        }
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Inner, Option<u64>) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let inner = Arc::clone(&self.inner);
        let quota = self.quota;
        tokio::task::spawn_blocking(move || {
            let mut inner = inner.lock().unwrap_or_else(PoisonError::into_inner);
            work(&mut inner, quota)
        })
        .await
        .map_err(failed)?
    }

    pub(crate) async fn get(&self, key: String) -> Result<Option<String>, ApiError> {
        check_key(&key)?;
        self.run(move |inner, _| {
            let value: Option<Vec<u8>> = inner
                .keys()?
                .query_row(
                    "SELECT value FROM kv WHERE key = ?1",
                    params![key.as_bytes()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(failed)?;
            value
                .map(|value| String::from_utf8(value).map_err(failed))
                .transpose()
        })
        .await
    }

    pub(crate) async fn set(&self, key: String, value: String) -> Result<(), ApiError> {
        check_key(&key)?;
        check_value(&value)?;
        self.run(move |inner, quota| {
            let old = inner.value_len(&key)?;
            let new = (key.len() + value.len()) as u64;
            inner.make_room(old.map_or(0, |old| old + key.len() as u64), new, quota)?;
            inner
                .keys()?
                .execute(
                    "INSERT OR REPLACE INTO kv (key, value) VALUES (?1, ?2)",
                    params![key.as_bytes(), value.as_bytes()],
                )
                .map_err(failed)?;
            inner.settle(old.map_or(0, |old| old + key.len() as u64), new);
            Ok(())
        })
        .await
    }

    pub(crate) async fn delete(&self, key: String) -> Result<(), ApiError> {
        check_key(&key)?;
        self.run(move |inner, _| {
            let Some(old) = inner.value_len(&key)? else {
                return Ok(());
            };
            inner
                .keys()?
                .execute("DELETE FROM kv WHERE key = ?1", params![key.as_bytes()])
                .map_err(failed)?;
            inner.settle(old + key.len() as u64, 0);
            Ok(())
        })
        .await
    }

    /// The keys that start with `prefix`, in the order of their bytes.
    pub(crate) async fn keys(&self, prefix: String) -> Result<Vec<String>, ApiError> {
        self.run(move |inner, _| {
            let keys = inner.keys()?;
            let mut query = keys
                .prepare("SELECT key FROM kv WHERE substr(key, 1, ?1) = ?2 ORDER BY key")
                .map_err(failed)?;
            let rows = query
                .query_map(
                    params![
                        i64::try_from(prefix.len()).unwrap_or(i64::MAX),
                        prefix.as_bytes()
                    ],
                    |row| row.get::<_, Vec<u8>>(0),
                )
                .map_err(failed)?;
            rows.map(|key| {
                key.map_err(failed)
                    .and_then(|key| String::from_utf8(key).map_err(failed))
            })
            .collect()
        })
        .await
    }

    pub(crate) async fn read_file(&self, path: String) -> Result<Vec<u8>, ApiError> {
        check_path(&path)?;
        self.run(move |inner, _| {
            let missing = || ApiError::not_found(format!("there is no file {path}"));
            let Some(target) = inner.file_path(&path)? else {
                return Err(missing());
            };
            match fs::symlink_metadata(&target) {
                Ok(metadata) if metadata.is_file() => fs::read(&target).map_err(failed),
                Ok(_) => Err(missing()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Err(missing()),
                Err(error) => Err(failed(error)),
            }
        })
        .await
    }

    pub(crate) async fn write_file(&self, path: String, bytes: Vec<u8>) -> Result<(), ApiError> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(ApiError::invalid("a file has at most 10 MiB").with_app_code("too_large"));
        }
        let segments: Vec<String> = check_path(&path)?.into_iter().map(str::to_owned).collect();
        self.run(move |inner, quota| {
            let folder = inner.folder_for(&segments)?;
            let target = folder.join(segments.last().map_or("", String::as_str));
            let old = match fs::symlink_metadata(&target) {
                Ok(metadata) if metadata.is_file() => metadata.len(),
                Ok(_) => return Err(ApiError::invalid(format!("{path} is not a file"))),
                Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
                Err(error) => return Err(failed(error)),
            };
            let new = bytes.len() as u64;
            inner.make_room(old, new, quota)?;
            let mut staged = tempfile::Builder::new()
                .prefix(".write-")
                .suffix(".tmp")
                .tempfile_in(&folder)
                .map_err(failed)?;
            staged.write_all(&bytes).map_err(failed)?;
            staged.as_file().sync_all().map_err(failed)?;
            staged
                .persist(&target)
                .map_err(|error| failed(error.error))?;
            inner.settle(old, new);
            Ok(())
        })
        .await
    }

    pub(crate) async fn delete_file(&self, path: String) -> Result<(), ApiError> {
        check_path(&path)?;
        self.run(move |inner, _| {
            let Some(target) = inner.file_path(&path)? else {
                return Ok(());
            };
            let old = match fs::symlink_metadata(&target) {
                Ok(metadata) if metadata.is_file() => metadata.len(),
                Ok(_) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(failed(error)),
            };
            fs::remove_file(&target).map_err(failed)?;
            inner.settle(old, 0);
            Ok(())
        })
        .await
    }

    /// Every file with its size, by path.
    pub(crate) async fn files(&self) -> Result<Vec<(String, u64)>, ApiError> {
        self.run(|inner, _| {
            let mut found = Vec::new();
            list(&inner.root.join(FILES), "", 0, &mut found).map_err(failed)?;
            found.sort();
            Ok(found)
        })
        .await
    }
}

impl Inner {
    /// Where `path` is; `None` when something other than a folder is on the way to it, such
    /// as a link, which is never followed.
    fn file_path(&self, path: &str) -> Result<Option<PathBuf>, ApiError> {
        let segments = check_path(path)?;
        let mut target = self.root.join(FILES);
        let last = segments.len().saturating_sub(1);
        for (index, segment) in segments.into_iter().enumerate() {
            target.push(segment);
            match fs::symlink_metadata(&target) {
                Ok(metadata) if metadata.is_symlink() => return Ok(None),
                Ok(metadata) if index < last && !metadata.is_dir() => return Ok(None),
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(failed(error)),
            }
        }
        Ok(Some(target))
    }

    fn keys(&mut self) -> Result<&Connection, ApiError> {
        if self.keys.is_none() {
            fs::create_dir_all(&self.root).map_err(failed)?;
            let connection = Connection::open(self.root.join(KEYS_FILE)).map_err(failed)?;
            connection
                .execute_batch(
                    "PRAGMA busy_timeout = 5000;
                     CREATE TABLE IF NOT EXISTS kv (key BLOB PRIMARY KEY, value BLOB NOT NULL);",
                )
                .map_err(failed)?;
            self.keys = Some(connection);
        }
        self.keys
            .as_ref()
            .ok_or_else(|| ApiError::internal("the plugin's storage failed"))
    }

    /// The bytes of the value under `key`, if there is one.
    fn value_len(&mut self, key: &str) -> Result<Option<u64>, ApiError> {
        self.keys()?
            .query_row(
                "SELECT length(value) FROM kv WHERE key = ?1",
                params![key.as_bytes()],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map(|length| length.map(|length| length.max(0).unsigned_abs()))
            .map_err(failed)
    }

    fn usage(&mut self) -> Result<u64, ApiError> {
        if let Some(usage) = self.usage {
            return Ok(usage);
        }
        let keys: i64 = self
            .keys()?
            .query_row(
                "SELECT COALESCE(SUM(length(key) + length(value)), 0) FROM kv",
                [],
                |row| row.get(0),
            )
            .map_err(failed)?;
        let mut files = Vec::new();
        list(&self.root.join(FILES), "", 0, &mut files).map_err(failed)?;
        let usage = keys.max(0).unsigned_abs() + files.iter().map(|(_, size)| size).sum::<u64>();
        self.usage = Some(usage);
        Ok(usage)
    }

    /// Refuses replacing `old` bytes by `new` ones when that would pass `quota`.
    fn make_room(&mut self, old: u64, new: u64, quota: Option<u64>) -> Result<(), ApiError> {
        let Some(limit) = quota else {
            return Ok(());
        };
        if new > old && self.usage()?.saturating_sub(old) + new > limit {
            return Err(full(limit));
        }
        Ok(())
    }

    fn settle(&mut self, old: u64, new: u64) {
        if let Some(usage) = self.usage.as_mut() {
            *usage = usage.saturating_sub(old) + new;
        }
    }

    /// The folder for a file at `segments`, made if missing, with no link or file on the way.
    fn folder_for(&self, segments: &[String]) -> Result<PathBuf, ApiError> {
        let mut folder = self.root.join(FILES);
        fs::create_dir_all(&folder).map_err(failed)?;
        for segment in &segments[..segments.len().saturating_sub(1)] {
            folder.push(segment);
            match fs::symlink_metadata(&folder) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => {
                    return Err(ApiError::invalid(format!(
                        "{segment} is a file, not a folder"
                    )));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir(&folder).map_err(failed)?;
                }
                Err(error) => return Err(failed(error)),
            }
        }
        Ok(folder)
    }
}

fn list(
    folder: &Path,
    prefix: &str,
    depth: usize,
    found: &mut Vec<(String, u64)>,
) -> io::Result<()> {
    if depth >= MAX_SEGMENTS {
        return Ok(());
    }
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(&entry.path(), &path, depth + 1, found)?;
        } else if kind.is_file() {
            found.push((path, entry.metadata()?.len()));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
