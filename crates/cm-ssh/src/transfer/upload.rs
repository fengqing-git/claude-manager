//! This computer to the machine.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use bytes::Bytes;

use crate::error::Error;
use crate::sftp::Sftp;
use crate::transfer::file::{self, LocalFile};
use crate::transfer::machine::{Machine, RemoteTreeCleanup, upload_command};
use crate::transfer::probe::PathKind;
use crate::transfer::quote::{path_word, sftp_path};
use crate::transfer::remote_path;
use crate::transfer::safe_fs::{Entry, Kind, Tree};
use crate::transfer::stream::{Sink, Source, blocking_value, pump};
use crate::transfer::tree::{extract_command, move_script, split_groups, stream_count};
use crate::transfer::{CopyOptions, CopyReport, local_io::temp_name, sftp_tree, verify};

pub(crate) async fn upload(
    source: PathBuf,
    machine: Machine<'_>,
    options: &CopyOptions,
) -> Result<CopyReport, Error> {
    let (parent, name) = local_split(&source)?;
    let lookup = name.clone();
    let (parent_tree, entry) = blocking_value(move || {
        let tree = Tree::open(&parent)?;
        let entry = tree.lstat(&lookup)?;
        Ok((tree, entry))
    })
    .await?;
    let Some(entry) = entry else {
        return Err(not_found(&source));
    };
    let sftp = match machine.has_sftp() {
        true => Some(machine.sftp().await?),
        false => None,
    };
    let destination = machine.info(sftp.as_ref(), &machine.path).await?;
    let target = match destination.kind {
        PathKind::Dir => remote_path::join(&machine.path, &name),
        _ => machine.path.clone(),
    };
    match entry.kind {
        Kind::File => {
            let file = UploadFile {
                tree: parent_tree,
                name: &name,
                entry: &entry,
                path: &source,
            };
            upload_file(file, &machine, sftp, &target, options).await
        }
        Kind::Dir => {
            drop(parent_tree);
            upload_folder(&source, &machine, sftp, &target, options).await
        }
        Kind::Symlink | Kind::Other => Err(Error::unsupported(
            "only regular files and folders can be copied",
        )),
    }
}

struct UploadFile<'a> {
    tree: Tree,
    name: &'a str,
    entry: &'a Entry,
    path: &'a Path,
}

async fn upload_file(
    UploadFile {
        tree,
        name,
        entry,
        path: source_path,
    }: UploadFile<'_>,
    machine: &Machine<'_>,
    sftp: Option<Sftp>,
    target: &str,
    options: &CopyOptions,
) -> Result<CopyReport, Error> {
    let progress = &options.progress;
    progress.total_bytes.store(entry.size, Ordering::Relaxed);
    progress.total_files.store(1, Ordering::Relaxed);
    let opened = name.to_owned();
    let file = blocking_value(move || tree.open_read(&opened)).await?;
    let local = LocalFile {
        file,
        size: entry.size,
        mode: entry.mode,
        mtime: entry.mtime,
    };
    let method = match sftp {
        Some(sftp) => {
            let sessions =
                file::sessions(sftp, &machine.connections, entry.size, options.parallel).await?;
            file::upload(local, &sessions, &sftp_path(target), progress).await?;
            "sftp"
        }
        None => {
            let command = upload_command(target, entry.size, entry.mode, entry.mtime);
            pump(
                Source::File(local.file),
                Sink::Command {
                    shell: machine.shell,
                    command,
                    prefix: Bytes::new(),
                },
                progress,
            )
            .await?;
            "stream"
        }
    };
    progress.files.fetch_add(1, Ordering::Relaxed);
    if options.verify {
        verify::file_matches_local(machine, target, source_path).await?;
    }
    Ok(CopyReport {
        files: 1,
        directories: 0,
        bytes: entry.size,
        elapsed: Default::default(),
        method,
    })
}

async fn upload_folder(
    source: &Path,
    machine: &Machine<'_>,
    sftp: Option<Sftp>,
    target: &str,
    options: &CopyOptions,
) -> Result<CopyReport, Error> {
    let root = source.to_path_buf();
    let entries: Vec<Entry> = blocking_value(move || {
        let tree = Tree::open(&root)?;
        Ok(tree
            .walk()?
            .into_iter()
            .filter(|entry| matches!(entry.kind, Kind::File | Kind::Dir))
            .collect())
    })
    .await?;
    let files = entries
        .iter()
        .filter(|entry| entry.kind == Kind::File)
        .count() as u64;
    let directories = entries.len() as u64 - files;
    let bytes: u64 = entries.iter().map(|entry| entry.size).sum();
    options.progress.total_bytes.store(bytes, Ordering::Relaxed);
    options.progress.total_files.store(files, Ordering::Relaxed);
    let existing = machine.info(sftp.as_ref(), target).await?;
    if matches!(existing.kind, PathKind::File | PathKind::Other) {
        return Err(Error::remote(format!(
            "{target} exists and is not a folder"
        )));
    }
    let tools = machine.tools().await;
    let tools = match (tools, &sftp) {
        (Ok(tools), _) => tools,
        // No POSIX shell (a Windows server, say): SFTP alone still works.
        (Err(error), Some(_)) => {
            tracing::debug!(%error, "no usable shell on the server; folders go over SFTP");
            Default::default()
        }
        (Err(error), None) => return Err(error),
    };
    if !tools.tar {
        let Some(sftp) = sftp else {
            return Err(Error::unsupported(
                "the machine has no tar to receive a folder",
            ));
        };
        let sessions =
            file::sessions(sftp, &machine.connections, u64::MAX, options.parallel).await?;
        sftp_tree::upload(
            source,
            &entries,
            &sessions,
            &sftp_path(target),
            &options.progress,
        )
        .await?;
        return Ok(CopyReport {
            files,
            directories,
            bytes,
            elapsed: Default::default(),
            method: "sftp",
        });
    }
    let (parent, name) = remote_path::split(target);
    let staging = match existing.kind {
        PathKind::Missing => remote_path::join(parent, &temp_name(name)),
        PathKind::Dir => remote_path::join(target, &temp_name("")),
        PathKind::File | PathKind::Other => {
            return Err(Error::remote(format!(
                "{target} exists and is not a folder"
            )));
        }
    };
    let mut cleanup = RemoteTreeCleanup::new(machine, &staging);
    let shells = machine.shells(stream_count(
        bytes,
        options.parallel,
        machine.connections.len(),
    ));
    let groups = split_groups(entries.clone(), shells.len());
    let gzip = options.compress && tools.gzip;
    let command = extract_command(&staging, gzip);
    let mut pumps = Vec::new();
    for (group, shell) in groups.into_iter().zip(shells) {
        let root = source.to_path_buf();
        let tree = blocking_value(move || Tree::open(&root)).await?;
        pumps.push(pump(
            Source::Tar {
                tree,
                entries: group,
                gzip,
            },
            Sink::Command {
                shell,
                command: command.clone(),
                prefix: Bytes::new(),
            },
            &options.progress,
        ));
    }
    let results = futures::future::join_all(pumps).await;
    if let Some(Err(error)) = results.into_iter().find(Result::is_err) {
        machine.remove_tree(&staging).await;
        return Err(error);
    }
    let finished = match existing.kind {
        PathKind::Missing => {
            machine
                .script(
                    "[ ! -e \"$2\" ] || { echo \"$2 appeared meanwhile\" >&2; exit 1; }; mv -- \"$1\" \"$2\"",
                    &[path_word(&staging), path_word(target)],
                    Bytes::new(),
                )
                .await
                .map(drop)
        }
        _ => run_move_script(machine, &staging, target, &entries).await,
    };
    if let Err(error) = finished {
        machine.remove_tree(&staging).await;
        return Err(error);
    }
    cleanup.disarm();
    if options.verify {
        verify::folder_matches_local(machine, target, source).await?;
    }
    Ok(CopyReport {
        files,
        directories,
        bytes,
        elapsed: Default::default(),
        method: "tar",
    })
}

pub(crate) async fn run_move_script(
    machine: &Machine<'_>,
    staging: &str,
    target: &str,
    entries: &[Entry],
) -> Result<(), Error> {
    let command = format!("sh -s -- {} {}", path_word(staging), path_word(target));
    crate::transfer::pipe::run(
        machine.shell,
        &command,
        Bytes::from(move_script(entries)),
        64 * 1024,
    )
    .await
    .map(drop)
}

pub(crate) fn local_split(path: &Path) -> Result<(PathBuf, String), Error> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::unsupported("the local path needs a UTF-8 file name"))?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok((parent.to_path_buf(), name.to_owned()))
}

pub(crate) fn not_found(path: &Path) -> Error {
    Error::Io(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        format!("{} does not exist", path.display()),
    ))
}
