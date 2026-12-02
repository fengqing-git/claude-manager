//! Making a `.cmpatch` from the old and the new bundle, both unpacked: the release side.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::Serialize;

use crate::codec::{encode_full, encode_patch, fits_window};
use crate::manifest::{Entry, FORMAT, Kind, MANIFEST_NAME, Manifest, Source, blob_name, fold, hex};
use crate::tree::{Node, file_sha256, open_file, scan};
use crate::{Header, PatchError};

/// Blobs compressed at once; each holds an old and a new file in memory.
const WORKERS: usize = 4;

/// What went into a patch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub entries: usize,
    pub unchanged: usize,
    pub patched: usize,
    pub full: usize,
    /// Files and links of the old bundle the new one lacks.
    pub removed: usize,
    /// Bytes of the `.cmpatch`.
    pub size: u64,
}

/// One file to compress: its path, and whether the old bundle has a file to patch against.
struct Job {
    path: String,
    size: u64,
    is_patch: bool,
}

/// Writes the patch that turns the bundle `old` into the bundle `new` to `out`.
pub fn create(old: &Path, new: &Path, header: &Header, out: &Path) -> Result<Summary, PatchError> {
    let before = scan(old)?;
    let after = scan(new)?;
    let mut entries = Vec::with_capacity(after.len());
    let mut jobs = Vec::new();
    let mut summary = Summary {
        entries: after.len(),
        ..Summary::default()
    };
    for (path, node) in &after {
        entries.push(entry(
            old,
            new,
            path,
            node,
            before.get(path),
            &mut jobs,
            &mut summary,
        )?);
    }
    // Names compare as the file system compares them: a file whose name only changed case
    // or form is not removed.
    let kept: HashSet<String> = after.keys().map(|path| fold(path)).collect();
    let removed = before
        .iter()
        .filter(|(path, node)| !matches!(node, Node::Dir { .. }) && !kept.contains(&fold(path)))
        .map(|(path, _)| path.clone())
        .collect();
    let manifest = Manifest {
        v: FORMAT,
        platform: header.platform.clone(),
        from: header.from.clone(),
        to: header.to.clone(),
        entries,
        removed,
    };
    summary.removed = manifest.removed.len();
    // What the app will refuse is refused here, before anything is written.
    manifest.clone().check()?;
    let work = out.with_extension("cmpatch-blobs");
    remove_quietly(&work);
    fs::create_dir_all(&work).map_err(|error| PatchError::io(&work, error))?;
    let written = compress(old, new, &jobs, &work).and_then(|()| write(&manifest, &work, out));
    remove_quietly(&work);
    summary.size = written?;
    Ok(summary)
}

fn entry(
    old: &Path,
    new: &Path,
    path: &str,
    node: &Node,
    before: Option<&Node>,
    jobs: &mut Vec<Job>,
    summary: &mut Summary,
) -> Result<Entry, PatchError> {
    let mut entry = Entry {
        path: path.to_owned(),
        kind: Kind::Dir,
        mode: None,
        size: None,
        sha256: None,
        target: None,
        source: None,
        blob: None,
    };
    match node {
        Node::Dir { mode } => entry.mode = Some(*mode),
        Node::Symlink { target } => {
            entry.kind = Kind::Symlink;
            entry.target = Some(target.clone());
        }
        Node::File { mode, size } => {
            let (sha256, length) = file_sha256(&new.join(path))?;
            if length != *size {
                return Err(PatchError::Verify {
                    path: path.to_owned(),
                    what: "size",
                });
            }
            entry.kind = Kind::File;
            entry.mode = Some(*mode);
            entry.size = Some(*size);
            entry.sha256 = Some(hex(&sha256));
            let old_size = match before {
                Some(Node::File { size, .. }) => Some(*size),
                _ => None,
            };
            let is_unchanged = old_size == Some(*size) && file_sha256(&old.join(path))?.0 == sha256;
            if is_unchanged {
                entry.source = Some(Source::Unchanged);
                summary.unchanged += 1;
            } else {
                let is_patch = old_size.is_some_and(|old_size| fits_window(old_size, *size));
                entry.source = Some(if is_patch {
                    Source::Patch
                } else {
                    Source::Full
                });
                entry.blob = Some(blob_name(jobs.len()));
                if is_patch {
                    summary.patched += 1;
                } else {
                    summary.full += 1;
                }
                jobs.push(Job {
                    path: path.to_owned(),
                    size: *size,
                    is_patch,
                });
            }
        }
    }
    Ok(entry)
}

/// Compresses every job into `work/<n>.zst`, a few at a time.
fn compress(old: &Path, new: &Path, jobs: &[Job], work: &Path) -> Result<(), PatchError> {
    let next = AtomicUsize::new(0);
    let failure: Mutex<Option<PatchError>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.min(jobs.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(index) else { return };
                    if let Err(error) =
                        compress_one(old, new, job, &work.join(format!("{index}.zst")))
                    {
                        let mut failure = failure.lock().unwrap_or_else(|error| error.into_inner());
                        failure.get_or_insert(error);
                        next.store(jobs.len(), Ordering::Relaxed);
                        return;
                    }
                }
            });
        }
    });
    match failure
        .into_inner()
        .unwrap_or_else(|error| error.into_inner())
    {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn compress_one(old: &Path, new: &Path, job: &Job, blob: &Path) -> Result<(), PatchError> {
    let source = new.join(&job.path);
    let mut input = open_file(&source)?;
    let output = File::create(blob).map_err(|error| PatchError::io(blob, error))?;
    let output = BufWriter::new(output);
    let encoded = if job.is_patch {
        let reference = read_all(&old.join(&job.path))?;
        encode_patch(&reference, &mut input, job.size, output)
    } else {
        encode_full(&mut input, job.size, output)
    };
    encoded.map_err(|error| PatchError::io(&source, error))
}

/// The tar: `manifest.json`, then the blobs in order, with fixed owners, modes and times so the
/// same bundles make the same bytes.
fn write(manifest: &Manifest, work: &Path, out: &Path) -> Result<u64, PatchError> {
    let partial = out.with_extension("cmpatch-part");
    let file = File::create(&partial).map_err(|error| PatchError::io(&partial, error))?;
    let mut builder = tar::Builder::new(BufWriter::new(file));
    let text =
        serde_json::to_vec(manifest).map_err(|error| PatchError::Malformed(error.to_string()))?;
    append(
        &mut builder,
        MANIFEST_NAME,
        text.len() as u64,
        text.as_slice(),
        &partial,
    )?;
    let blobs = manifest
        .entries
        .iter()
        .filter_map(|entry| entry.blob.as_ref());
    for (index, name) in blobs.enumerate() {
        let path = work.join(format!("{index}.zst"));
        let blob = File::open(&path).map_err(|error| PatchError::io(&path, error))?;
        let length = blob
            .metadata()
            .map_err(|error| PatchError::io(&path, error))?
            .len();
        append(&mut builder, name, length, blob, &partial)?;
    }
    let mut writer = builder
        .into_inner()
        .map_err(|error| PatchError::io(&partial, error))?;
    writer
        .flush()
        .map_err(|error| PatchError::io(&partial, error))?;
    let file = writer
        .into_inner()
        .map_err(|error| PatchError::io(&partial, error.into_error()))?;
    file.sync_all()
        .map_err(|error| PatchError::io(&partial, error))?;
    let size = file
        .metadata()
        .map_err(|error| PatchError::io(&partial, error))?
        .len();
    fs::rename(&partial, out).map_err(|error| PatchError::io(out, error))?;
    Ok(size)
}

fn append(
    builder: &mut tar::Builder<impl Write>,
    name: &str,
    size: u64,
    data: impl Read,
    archive: &Path,
) -> Result<(), PatchError> {
    let mut header = tar::Header::new_ustar();
    header.set_size(size);
    header.set_mode(0o644);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    header.set_entry_type(tar::EntryType::Regular);
    builder
        .append_data(&mut header, name, data)
        .map_err(|error| PatchError::io(archive, error))
}

fn read_all(path: &Path) -> Result<Vec<u8>, PatchError> {
    let mut file = open_file(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| PatchError::io(path, error))?;
    Ok(bytes)
}

fn remove_quietly(path: &Path) {
    let _ = fs::remove_dir_all(path);
}
