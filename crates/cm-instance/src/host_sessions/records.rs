use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::spec::Project;

pub(super) const MAX_LINE: usize = 16 * 1024 * 1024;
const MAX_RECORDS: usize = 1_000_000;
type Fingerprint = [u8; 32];

#[derive(Debug, Clone, Copy)]
pub(super) enum Rejection {
    Invalid,
    SessionId,
    Scope,
    Incomplete,
    Limit,
    Changed,
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Invalid => "invalid session record",
            Self::SessionId => "inconsistent session identifier",
            Self::Scope => "session project is not authorized",
            Self::Incomplete => "session has an incomplete record",
            Self::Limit => "session resource limit exceeded",
            Self::Changed => "session changed during synchronization",
        })
    }
}
impl std::error::Error for Rejection {}
pub(super) fn rejected(reason: Rejection) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[derive(Default)]
pub(super) struct Index {
    messages: HashSet<(Fingerprint, Fingerprint)>,
    message_keys: HashSet<Fingerprint>,
    metadata: HashMap<Fingerprint, u32>,
    metadata_order: Vec<Fingerprint>,
}
impl Index {
    fn add(&mut self, value: &Value) -> io::Result<()> {
        let digest = fingerprint(value)?;
        if let Some(key) = message_key(value) {
            self.messages.insert((key, digest));
            self.message_keys.insert(key);
        } else {
            *self.metadata.entry(digest).or_default() += 1;
            self.metadata_order.push(digest);
        }
        Ok(())
    }
    fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.metadata.is_empty()
    }
}

pub(super) struct Transcript {
    pub cwd: PathBuf,
    pub index: Index,
}

pub(super) fn scan(
    file: &File,
    id: &str,
    projects: &[Project],
    guest: bool,
    build_index: bool,
    allow_partial: bool,
) -> io::Result<Option<Transcript>> {
    let mut cwd = None;
    let mut identified = false;
    let mut index = Index::default();
    let complete = visit(file, |_, value| {
        let Some(mut value) = value else {
            return Ok(());
        };
        let object = value
            .as_object()
            .ok_or_else(|| rejected(Rejection::Invalid))?;
        if let Some(found) = object.get("sessionId") {
            if found.as_str() != Some(id) {
                return Err(rejected(Rejection::SessionId));
            }
            identified = true;
        }
        if let Some(found) = object.get("cwd") {
            let text = found.as_str().ok_or_else(|| rejected(Rejection::Invalid))?;
            if !valid_absolute(text, guest) {
                return Err(rejected(Rejection::Scope));
            }
            if cwd.is_none() {
                let host = if guest {
                    crate::guest_path::host_path(text)
                } else {
                    Some(PathBuf::from(text))
                }
                .ok_or_else(|| rejected(Rejection::Scope))?;
                if !authorized(&host, projects) {
                    return Err(rejected(Rejection::Scope));
                }
                cwd = Some(host);
            }
        }
        if build_index {
            index.add(&value)?;
        } else if message_key(&value).is_none() {
            super::raw::map_value(&mut value, !guest)?;
            index.add(&value)?;
        }
        Ok(())
    })?;
    if !complete && !allow_partial {
        return Err(rejected(Rejection::Incomplete));
    }
    Ok(cwd
        .filter(|_| identified)
        .map(|cwd| Transcript { cwd, index }))
}

fn valid_absolute(text: &str, guest: bool) -> bool {
    if text.chars().any(char::is_control) {
        return false;
    }
    let linux = text == "/"
        || text.strip_prefix('/').is_some_and(|rest| {
            rest.split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
        });
    linux || (!guest && crate::guest_path::guest_path(Path::new(text)).is_some())
}

pub(super) fn authorized(path: &Path, projects: &[Project]) -> bool {
    let Some(native) = super::paths::native(path) else {
        return false;
    };
    if !projects.iter().any(|project| {
        super::paths::native(&project.path).is_some_and(|root| native.starts_with(root))
            && cm_platform::inspect_folder(&project.path).is_ok_and(|found| {
                Path::new(&found.path) == project.path
                    && found.identity.file_id == project.identity.file_id
                    && (project.identity.birth_ns == 0
                        || found.identity.birth_ns == project.identity.birth_ns)
            })
    }) {
        return false;
    }
    let Ok(found) = cm_platform::inspect_folder(path) else {
        return false;
    };
    super::paths::native(Path::new(&found.path)).is_some_and(|canonical| canonical == native)
}

pub(super) struct Merge {
    pub bytes: u64,
    pub conflicts: bool,
}

pub(super) fn merge(
    source: &File,
    incoming: &Index,
    mut output: &File,
    mut existing: Index,
    guest: bool,
) -> io::Result<Merge> {
    if incoming
        .metadata_order
        .iter()
        .zip(&existing.metadata_order)
        .any(|(source, target)| source != target)
    {
        return Ok(Merge {
            bytes: 0,
            conflicts: true,
        });
    }
    let copy_whole = existing.is_empty();
    let mut occurrences: HashMap<Fingerprint, u32> = HashMap::new();
    let mut result = Merge {
        bytes: 0,
        conflicts: false,
    };
    let complete = visit(source, |raw, value| {
        let Some(mut value) = value else {
            if copy_whole {
                output.write_all(raw)?;
                result.bytes += raw.len() as u64;
            }
            return Ok(());
        };
        let mapped = super::raw::mapped(raw, &mut value, guest)?;
        let digest = fingerprint(&value)?;
        let append = if let Some(key) = message_key(&value) {
            if existing.messages.contains(&(key, digest)) {
                copy_whole
            } else if existing.message_keys.contains(&key) {
                result.conflicts = true;
                false
            } else {
                existing.messages.insert((key, digest));
                true
            }
        } else {
            let occurrence = occurrences.entry(digest).or_default();
            *occurrence += 1;
            *occurrence > existing.metadata.get(&digest).copied().unwrap_or(0)
        };
        if append {
            result.bytes = result.bytes.saturating_add(mapped.len() as u64);
            if result.bytes > super::files::MAX_FILE {
                return Err(rejected(Rejection::Limit));
            }
            output.write_all(&mapped)?;
        }
        Ok(())
    })?;
    if !complete {
        return Err(rejected(Rejection::Incomplete));
    }
    output.sync_data()?;
    Ok(result)
}

fn message_key(value: &Value) -> Option<Fingerprint> {
    let uuid = value.get("uuid")?.as_str()?;
    let mut hasher = Sha256::new();
    hasher.update(
        value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .as_bytes(),
    );
    hasher.update([0]);
    hasher.update(uuid.as_bytes());
    Some(hasher.finalize().into())
}
fn fingerprint(value: &Value) -> io::Result<Fingerprint> {
    struct HashWriter(Sha256);
    impl Write for HashWriter {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.0.update(buffer);
            Ok(buffer.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = HashWriter(Sha256::new());
    serde_json::to_writer(&mut writer, value).map_err(io::Error::other)?;
    Ok(writer.0.finalize().into())
}

fn visit(
    file: &File,
    mut record: impl FnMut(&[u8], Option<Value>) -> io::Result<()>,
) -> io::Result<bool> {
    if file.metadata()?.len() > super::files::MAX_FILE {
        return Err(rejected(Rejection::Limit));
    }
    let mut file = file;
    file.seek(SeekFrom::Start(0))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = Vec::new();
    let mut total = 0_u64;
    let mut count = 0;
    loop {
        line.clear();
        loop {
            let buffer = reader.fill_buf()?;
            if buffer.is_empty() {
                return Ok(line.is_empty());
            }
            let length = buffer
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(buffer.len(), |end| end + 1);
            if line.len().saturating_add(length) > MAX_LINE {
                return Err(rejected(Rejection::Limit));
            }
            line.extend_from_slice(&buffer[..length]);
            reader.consume(length);
            total = total.saturating_add(length as u64);
            if total > super::files::MAX_FILE {
                return Err(rejected(Rejection::Limit));
            }
            if line.last() == Some(&b'\n') {
                break;
            }
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            record(&line, None)?;
            continue;
        }
        count += 1;
        if count > MAX_RECORDS {
            return Err(rejected(Rejection::Limit));
        }
        let value = serde_json::from_slice(&line).map_err(|_| rejected(Rejection::Invalid))?;
        record(&line, Some(value))?;
    }
}

pub(super) fn project_key(path: &str) -> String {
    let replaced: String = path
        .encode_utf16()
        .map(|unit| {
            if unit < 128 && (unit as u8).is_ascii_alphanumeric() {
                unit as u8 as char
            } else {
                '-'
            }
        })
        .collect();
    if replaced.len() <= 200 {
        return replaced;
    }
    let hash = path.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    });
    let mut value = i64::from(hash).unsigned_abs();
    let mut base36 = Vec::new();
    while value > 0 {
        base36.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(value % 36) as usize] as char);
        value /= 36;
    }
    if base36.is_empty() {
        base36.push('0');
    }
    format!(
        "{}-{}",
        &replaced[..200],
        base36.into_iter().rev().collect::<String>()
    )
}
