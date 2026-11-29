//! The machine to this computer. Everything lands under a temporary name and is renamed
//! into place once complete; tar data is unpacked in-process with every safety check.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use bytes::Bytes;

use crate::error::Error;
use crate::sftp::Sftp;
use crate::transfer::file;
use crate::transfer::listing;
use crate::transfer::local_io::temp_name;
use crate::transfer::machine::Machine;
use crate::transfer::probe::{PathInfo, PathKind};
use crate::transfer::quote::{path_word, sftp_path};
use crate::transfer::remote_path;
use crate::transfer::safe_fs::{Cleanup, Kind, Tree};
use crate::transfer::stream::{Sink, Source, blocking_value, pump};
use crate::transfer::tree::{SPLIT_AT, create_command, name_list, split_groups, stream_count};
use crate::transfer::upload::local_split;
use crate::transfer::{CopyOptions, CopyReport, sftp_tree, verify, windows};

pub(crate) async fn download(
    machine: Machine<'_>,
    destination: PathBuf,
    options: &CopyOptions,
) -> Result<CopyReport, Error> {
    let sftp = match machine.has_sftp() {
        true => Some(machine.sftp().await?),
        false => None,
    };
    let info = machine.info(sftp.as_ref(), &machine.path).await?;
    let (_, name) = remote_path::split(&machine.path);
    let name = match name {
        _ if machine.is_windows && windows::is_drive_root(&machine.path) => {
            return Err(Error::unsupported(
                "copy a named file or folder, not a root",
            ));
        }
        "" | "." | ".." | "~" | "/" => {
            return Err(Error::unsupported(
                "copy a named file or folder, not a root",
            ));
        }
        name => name.to_owned(),
    };
    // An existing local folder receives the source inside it; anything else at the
    // destination (nothing, a file, a link) is replaced by the source.
    let destination_path = destination.clone();
    let (tree, target, is_into_folder) = blocking_value(move || {
        let (parent, last) = local_split(&destination_path)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        let parent_tree = Tree::open(&parent)?;
        match parent_tree.lstat(&last)? {
            Some(entry) if entry.kind == Kind::Dir => {
                Ok((parent_tree.subtree(&last, false)?, name, true))
            }
            _ => Ok((parent_tree, last, false)),
        }
    })
    .await?;
    let final_path = if is_into_folder {
        destination.join(&target)
    } else {
        destination.clone()
    };
    match info.kind {
        PathKind::File => {
            download_file(&machine, sftp, info, tree, &target, &final_path, options).await
        }
        PathKind::Dir => download_folder(&machine, sftp, tree, &target, &final_path, options).await,
        PathKind::Missing => Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{} does not exist", machine.path),
        ))),
        PathKind::Other => Err(Error::unsupported(
            "only regular files and folders can be copied",
        )),
    }
}

async fn download_file(
    machine: &Machine<'_>,
    sftp: Option<Sftp>,
    info: PathInfo,
    tree: Tree,
    target: &str,
    final_path: &Path,
    options: &CopyOptions,
) -> Result<CopyReport, Error> {
    let progress = &options.progress;
    progress.total_bytes.store(info.size, Ordering::Relaxed);
    progress.total_files.store(1, Ordering::Relaxed);
    let temp = temp_name(target);
    let temp_for_open = temp.clone();
    let (tree, file, mut cleanup) = blocking_value(move || {
        let file = tree.create_new(&temp_for_open, 0o600)?;
        let cleanup = Cleanup::new(tree.remover(&temp_for_open)?);
        Ok((tree, file, cleanup))
    })
    .await?;
    let (file, method) = match sftp {
        Some(sftp) => {
            let sessions =
                file::sessions(sftp, &machine.connections, info.size, options.parallel).await?;
            let file = file::download(
                &sessions,
                &sftp_path(&machine.path),
                info.size,
                file,
                progress,
            )
            .await?;
            (file, "sftp")
        }
        None => {
            let pumped = pump(
                Source::Command {
                    shell: machine.shell,
                    command: format!("cat -- {}", path_word(&machine.path)),
                    stdin: Bytes::new(),
                },
                Sink::File(file),
                progress,
            )
            .await?;
            let file = pumped.file.ok_or(Error::Closed)?;
            (file, "stream")
        }
    };
    let target_name = target.to_owned();
    blocking_value(move || {
        set_mode(&file, info.mode)?;
        let time = std::time::UNIX_EPOCH
            + std::time::Duration::from_secs(u64::try_from(info.mtime).unwrap_or(0));
        file.set_times(std::fs::FileTimes::new().set_modified(time))?;
        drop(file);
        tree.rename(&temp, &target_name)
    })
    .await?;
    cleanup.disarm();
    progress.files.fetch_add(1, Ordering::Relaxed);
    if options.verify {
        verify::file_matches_local(machine, &machine.path, final_path).await?;
    }
    Ok(CopyReport {
        files: 1,
        directories: 0,
        bytes: info.size,
        elapsed: Default::default(),
        method,
    })
}

async fn download_folder(
    machine: &Machine<'_>,
    sftp: Option<Sftp>,
    tree: Tree,
    target: &str,
    final_path: &Path,
    options: &CopyOptions,
) -> Result<CopyReport, Error> {
    let tools = match (machine.tools().await, &sftp) {
        (Ok(tools), _) => tools,
        // No POSIX shell (a Windows server, say): SFTP alone still works.
        (Err(error), Some(_)) => {
            tracing::debug!(%error, "no usable shell on the server; folders go over SFTP");
            Default::default()
        }
        (Err(error), None) => return Err(error),
    };
    if !tools.tar && sftp.is_none() {
        return Err(Error::unsupported(
            "the machine has no tar to send a folder",
        ));
    }
    let lookup = target.to_owned();
    let (tree, existing) = blocking_value(move || {
        let existing = tree.lstat(&lookup)?;
        Ok((tree, existing))
    })
    .await?;
    // A new folder is unpacked under a temporary name and renamed once complete; into an
    // existing one, each file is replaced on its own.
    let (unpack_into, is_fresh) = match existing.map(|entry| entry.kind) {
        None => (temp_name(target), true),
        Some(Kind::Dir) => (target.to_owned(), false),
        Some(_) => {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} exists and is not a folder", final_path.display()),
            )));
        }
    };
    let entries = if !tools.tar || (options.parallel > 1 && (tools.gnu_find || sftp.is_some())) {
        Some(listing::list(machine, sftp.as_ref(), &machine.path, &tools).await?)
    } else {
        None
    };
    let total: u64 = entries.iter().flatten().map(|entry| entry.size).sum();
    if let Some(entries) = &entries {
        let files = entries
            .iter()
            .filter(|entry| entry.kind == Kind::File)
            .count() as u64;
        options.progress.total_bytes.store(total, Ordering::Relaxed);
        options.progress.total_files.store(files, Ordering::Relaxed);
    }
    let staging = unpack_into.clone();
    let (tree, guard) = blocking_value(move || {
        let guard = if is_fresh {
            tree.create_dirs(&staging)?;
            Some(Cleanup::new(tree.remover(&staging)?))
        } else {
            None
        };
        Ok((tree, guard))
    })
    .await?;
    let mut guard = guard;
    if let (false, Some(sftp), Some(entries)) = (tools.tar, sftp, &entries) {
        let sessions =
            file::sessions(sftp, &machine.connections, u64::MAX, options.parallel).await?;
        let into = tree.subtree(&unpack_into, false)?;
        sftp_tree::download(
            &sessions,
            &sftp_path(&machine.path),
            entries,
            into,
            &options.progress,
        )
        .await?;
        if is_fresh {
            let (from, to) = (unpack_into.clone(), target.to_owned());
            blocking_value(move || tree.rename(&from, &to)).await?;
        }
        if let Some(guard) = guard.as_mut() {
            guard.disarm();
        }
        let files = entries
            .iter()
            .filter(|entry| entry.kind == Kind::File)
            .count() as u64;
        return Ok(CopyReport {
            files,
            directories: entries.len() as u64 - files,
            bytes: total,
            elapsed: Default::default(),
            method: "sftp",
        });
    }
    let groups = match entries {
        Some(entries) if total >= SPLIT_AT => {
            let wanted: Vec<_> = entries
                .into_iter()
                .filter(|entry| matches!(entry.kind, Kind::File | Kind::Dir))
                .collect();
            let shells = machine.shells(stream_count(
                total,
                options.parallel,
                machine.connections.len(),
            ));
            Some((split_groups(wanted, shells.len()), shells))
        }
        _ => None,
    };
    let streams: Vec<(Option<Bytes>, &dyn crate::transfer::Shell)> = match &groups {
        Some((groups, shells)) => groups
            .iter()
            .map(|group| Some(Bytes::from(name_list(group))))
            .zip(shells.iter().copied())
            .collect(),
        None => vec![(None, machine.shell)],
    };
    let mut pumps = Vec::new();
    for (list, shell) in streams {
        let subtree = tree.subtree(&unpack_into, false)?;
        let gzip = options.compress && tools.gzip;
        let command = create_command(&machine.path, list.is_some(), gzip);
        pumps.push(pump(
            Source::Command {
                shell,
                command,
                stdin: list.unwrap_or_default(),
            },
            Sink::Tar {
                tree: subtree,
                gzip,
            },
            &options.progress,
        ));
    }
    let mut files = 0;
    let mut directories = 0;
    let mut bytes = 0;
    for result in futures::future::join_all(pumps).await {
        let unpacked = result?.unpacked.unwrap_or_default();
        files += unpacked.files;
        directories += unpacked.directories;
        bytes += unpacked.bytes;
    }
    if is_fresh {
        let (from, to) = (unpack_into.clone(), target.to_owned());
        blocking_value(move || tree.rename(&from, &to)).await?;
    }
    if let Some(guard) = guard.as_mut() {
        guard.disarm();
    }
    if options.verify {
        verify::folder_matches_local(machine, &machine.path, final_path).await?;
    }
    Ok(CopyReport {
        files,
        directories,
        bytes,
        elapsed: Default::default(),
        method: "tar",
    })
}

#[cfg(unix)]
pub(crate) fn set_mode(file: &std::fs::File, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = match mode & 0o777 {
        0 => 0o644,
        mode => mode,
    };
    file.set_permissions(std::fs::Permissions::from_mode(mode))
}

#[cfg(windows)]
pub(crate) fn set_mode(file: &std::fs::File, mode: u32) -> std::io::Result<()> {
    let mut permissions = file.metadata()?.permissions();
    permissions.set_readonly(mode & 0o200 == 0);
    file.set_permissions(permissions)
}
