use std::fs::{File, FileTimes};
use std::io::{self, Seek, SeekFrom, Write};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Directory, HostSessionSync, HostSessionSyncReport, Stamp, files, records, stamp_file};

const NAME: &str = "custom-title.json";
const LIMIT: u64 = 8192;

#[derive(Clone, PartialEq, Eq)]
struct Version {
    stamp: Stamp,
    digest: [u8; 32],
}

pub(super) struct Title {
    bytes: Vec<u8>,
    title: String,
    version: Version,
}

#[derive(Clone)]
pub(super) struct Baseline {
    host: Version,
    staged: Version,
}

pub(super) fn read(directory: &Directory) -> io::Result<Option<Title>> {
    let file = match directory.open_file(NAME, false) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let before = stamp_file(&file)?;
    let bytes = files::read_small(&file, LIMIT)?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| records::rejected(records::Rejection::Invalid))?;
    let object = value
        .as_object()
        .filter(|object| object.len() == 1)
        .ok_or_else(|| records::rejected(records::Rejection::Invalid))?;
    let title = object
        .get("customTitle")
        .and_then(Value::as_str)
        .ok_or_else(|| records::rejected(records::Rejection::Invalid))?
        .to_owned();
    if title.len() > 4096
        || title
            .chars()
            .any(|character| character <= '\u{1f}' || character == '\u{7f}')
    {
        return Err(records::rejected(records::Rejection::Invalid));
    }
    if before != stamp_file(&file)? {
        return Err(records::rejected(records::Rejection::Changed));
    }
    let digest = Sha256::digest(&bytes).into();
    Ok(Some(Title {
        bytes,
        title,
        version: Version {
            stamp: before,
            digest,
        },
    }))
}

fn child(directory: &Directory, id: &str) -> io::Result<Option<Directory>> {
    match directory.child(id, false) {
        Ok(child) => Ok(Some(child)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_optional(directory: Option<&Directory>) -> io::Result<Option<Title>> {
    directory.map(read).transpose().map(Option::flatten)
}

impl HostSessionSync {
    pub(super) fn sync_titles(
        &mut self,
        source: &Directory,
        target: &Directory,
        id: &str,
        archive: &Directory,
        guest: bool,
        report: &mut HostSessionSyncReport,
    ) -> io::Result<()> {
        let (host_root, staged_root) = if guest {
            (target, source)
        } else {
            (source, target)
        };
        let host_directory = child(host_root, id)?;
        let staged_directory = child(staged_root, id)?;
        let host = read_optional(host_directory.as_ref())?;
        let staged = read_optional(staged_directory.as_ref())?;
        let key = staged_root.path.join(id);
        match (host, staged) {
            (None, None) => {
                self.titles.remove(&key);
                return Ok(());
            }
            (Some(host), None) => {
                let target = staged_root.child(id, true)?;
                let staged = copy_new(&host, &target)?;
                report.titles_imported += 1;
                self.titles.insert(
                    key,
                    Baseline {
                        host: host.version,
                        staged,
                    },
                );
            }
            (None, Some(staged)) => {
                let target = host_root.child(id, true)?;
                let host = copy_new(&staged, &target)?;
                report.titles_exported += 1;
                self.titles.insert(
                    key,
                    Baseline {
                        host,
                        staged: staged.version,
                    },
                );
            }
            (Some(host), Some(staged)) if host.title == staged.title => {
                self.titles.insert(
                    key,
                    Baseline {
                        host: host.version,
                        staged: staged.version,
                    },
                );
                return Ok(());
            }
            (Some(host), Some(staged)) => {
                let baseline = self.titles.get(&key);
                let changed = baseline.map(|baseline| {
                    (
                        baseline.host != host.version,
                        baseline.staged != staged.version,
                    )
                });
                match changed {
                    Some((true, false)) => {
                        let staged = rewrite(
                            &host,
                            &staged,
                            staged_directory.as_ref().expect("present staged title"),
                            archive,
                            id,
                        )?;
                        report.titles_imported += 1;
                        self.titles.insert(
                            key,
                            Baseline {
                                host: host.version,
                                staged,
                            },
                        );
                    }
                    Some((false, true)) => {
                        let host = rewrite(
                            &staged,
                            &host,
                            host_directory.as_ref().expect("present host title"),
                            archive,
                            id,
                        )?;
                        report.titles_exported += 1;
                        self.titles.insert(
                            key,
                            Baseline {
                                host,
                                staged: staged.version,
                            },
                        );
                    }
                    Some((false, false)) => return Ok(()),
                    _ => {
                        preserve(&host, archive, id, "host")?;
                        preserve(&staged, archive, id, "staged")?;
                        report.conflicts += 1;
                        self.titles.insert(
                            key,
                            Baseline {
                                host: host.version,
                                staged: staged.version,
                            },
                        );
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }
}

fn copy_new(source: &Title, directory: &Directory) -> io::Result<Version> {
    let mut file = directory.create_file(NAME)?;
    file.write_all(&source.bytes)?;
    file.sync_data()?;
    if file.metadata()?.len() == source.bytes.len() as u64
        && let Some(modified) = source.version.stamp.modified
    {
        file.set_times(FileTimes::new().set_modified(modified))?;
    }
    written_version(&file, source)
}

fn preserve(title: &Title, archive: &Directory, id: &str, label: &str) -> io::Result<()> {
    let mut file =
        archive.create_file(&format!("{}-{id}-title-{label}.json", uuid::Uuid::new_v4()))?;
    file.write_all(&title.bytes)?;
    file.sync_data()
}

fn verify(file: &File, expected: &Title) -> io::Result<()> {
    if stamp_file(file)? != expected.version.stamp
        || Sha256::digest(files::read_small(file, LIMIT)?).as_slice() != expected.version.digest
    {
        return Err(records::rejected(records::Rejection::Changed));
    }
    Ok(())
}

fn rewrite(
    source: &Title,
    expected: &Title,
    directory: &Directory,
    archive: &Directory,
    id: &str,
) -> io::Result<Version> {
    let mut file = directory.rewrite_file(NAME)?;
    verify(&file, expected)?;
    preserve(expected, archive, id, "before-update")?;
    verify(&file, expected)?;
    file.seek(SeekFrom::Start(0))?;
    file.set_len(0)?;
    file.write_all(&source.bytes)?;
    file.sync_data()?;
    written_version(&file, source)
}

fn written_version(file: &File, source: &Title) -> io::Result<Version> {
    let stamp = stamp_file(file)?;
    let digest: [u8; 32] = Sha256::digest(files::read_small(file, LIMIT)?).into();
    if digest != source.version.digest || stamp != stamp_file(file)? {
        return Err(records::rejected(records::Rejection::Changed));
    }
    Ok(Version { stamp, digest })
}
