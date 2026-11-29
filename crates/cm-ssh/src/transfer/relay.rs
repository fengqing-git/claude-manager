//! Machine to machine (the account's Linux and a server): the bytes stream straight from
//! one command into the other. A Windows server takes part in single files only.

use std::sync::atomic::Ordering;

use bytes::Bytes;

use crate::error::Error;
use crate::transfer::listing;
use crate::transfer::local_io::temp_name;
use crate::transfer::machine::{Machine, RemoteTreeCleanup, upload_command};
use crate::transfer::probe::{PathInfo, PathKind};
use crate::transfer::quote::path_word;
use crate::transfer::remote_path;
use crate::transfer::stream::{Sink, Source, pump};
use crate::transfer::tree::{create_command, extract_command};
use crate::transfer::upload::run_move_script;
use crate::transfer::windows::{self, Script};
use crate::transfer::{CopyOptions, CopyReport};

pub(crate) async fn relay(
    source: Machine<'_>,
    destination: Machine<'_>,
    options: &CopyOptions,
) -> Result<CopyReport, Error> {
    let source_sftp = match source.has_sftp() {
        true => Some(source.sftp().await?),
        false => None,
    };
    let destination_sftp = match destination.has_sftp() {
        true => Some(destination.sftp().await?),
        false => None,
    };
    let (info, existing) = tokio::join!(
        source.info(source_sftp.as_ref(), &source.path),
        destination.info(destination_sftp.as_ref(), &destination.path)
    );
    let (info, existing) = (info?, existing?);
    let (_, name) = remote_path::split(&source.path);
    let target = match existing.kind {
        PathKind::Dir => remote_path::join(&destination.path, name),
        _ => destination.path.clone(),
    };
    let progress = &options.progress;
    match info.kind {
        PathKind::File => {
            progress.total_bytes.store(info.size, Ordering::Relaxed);
            progress.total_files.store(1, Ordering::Relaxed);
            let (send, receive) = (sender(&source), receiver(&target, &info, &destination));
            pump(
                Source::Command {
                    shell: source.shell,
                    command: send.command,
                    stdin: send.stdin,
                },
                Sink::Command {
                    shell: destination.shell,
                    command: receive.command,
                    prefix: receive.stdin,
                },
                progress,
            )
            .await?;
            progress.files.fetch_add(1, Ordering::Relaxed);
            Ok(CopyReport {
                files: 1,
                directories: 0,
                bytes: info.size,
                elapsed: Default::default(),
                method: "stream",
            })
        }
        PathKind::Dir if source.is_windows || destination.is_windows => Err(Error::unsupported(
            "a folder cannot be copied between a Windows server and a Linux path outside the shared folders; copy it through a shared folder",
        )),
        PathKind::Dir => {
            let (source_tools, destination_tools) =
                tokio::join!(source.tools(), destination.tools());
            let (source_tools, destination_tools) = (source_tools?, destination_tools?);
            if !source_tools.tar || !destination_tools.tar {
                return Err(Error::unsupported(
                    "both machines need tar to copy a folder",
                ));
            }
            let target_info = destination.info(destination_sftp.as_ref(), &target).await?;
            let (parent, target_name) = remote_path::split(&target);
            let staging = match target_info.kind {
                PathKind::Missing => remote_path::join(parent, &temp_name(target_name)),
                PathKind::Dir => remote_path::join(&target, &temp_name("")),
                _ => {
                    return Err(Error::remote(format!(
                        "{target} exists and is not a folder"
                    )));
                }
            };
            let mut cleanup = RemoteTreeCleanup::new(&destination, &staging);
            let gzip = options.compress && source_tools.gzip && destination_tools.gzip;
            let pumped = pump(
                Source::Command {
                    shell: source.shell,
                    command: create_command(&source.path, false, gzip),
                    stdin: Bytes::new(),
                },
                Sink::Command {
                    shell: destination.shell,
                    command: extract_command(&staging, gzip),
                    prefix: Bytes::new(),
                },
                progress,
            )
            .await?;
            let finished = match target_info.kind {
                PathKind::Missing => destination
                    .script(
                        "[ ! -e \"$2\" ] || { echo \"$2 appeared meanwhile\" >&2; exit 1; }; mv -- \"$1\" \"$2\"",
                        &[path_word(&staging), path_word(&target)],
                        Bytes::new(),
                    )
                    .await
                    .map(drop),
                _ => {
                    let entries =
                        listing::list(&source, source_sftp.as_ref(), &source.path, &source_tools).await?;
                    run_move_script(&destination, &staging, &target, &entries).await
                }
            };
            if let Err(error) = finished {
                destination.remove_tree(&staging).await;
                return Err(error);
            }
            cleanup.disarm();
            Ok(CopyReport {
                files: 0,
                directories: 0,
                bytes: pumped.bytes,
                elapsed: Default::default(),
                method: "tar",
            })
        }
        PathKind::Missing => Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{} does not exist", source.path),
        ))),
        PathKind::Other => Err(Error::unsupported(
            "only regular files and folders can be copied",
        )),
    }
}

/// The command writing the source file to its output.
fn sender(source: &Machine<'_>) -> Script {
    if source.is_windows {
        return windows::send_file(&source.path);
    }
    Script {
        command: format!("cat -- {}", path_word(&source.path)),
        stdin: Bytes::new(),
    }
}

/// The command receiving the file at `target` on the destination.
fn receiver(target: &str, info: &PathInfo, destination: &Machine<'_>) -> Script {
    if destination.is_windows {
        let (parent, name) = remote_path::split(target);
        let temp = remote_path::join(parent, &temp_name(name));
        return windows::receive_file(&temp, target, info.size, info.mtime);
    }
    Script {
        command: upload_command(target, info.size, info.mode, info.mtime),
        stdin: Bytes::new(),
    }
}
