//! Sync: list both sides once, send only what differs as tar streams (split over parallel
//! streams when large), then delete extras if asked.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Instant;

use bytes::Bytes;

use crate::error::Error;
use crate::transfer::glob::Excludes;
use crate::transfer::local_io::temp_name;
use crate::transfer::machine::{Machine, RemoteTreeCleanup};
use crate::transfer::probe::PathKind;
use crate::transfer::quote::sh;
use crate::transfer::quote::{path_word, sftp_path};
use crate::transfer::remote_path::join;
use crate::transfer::safe_fs::{Entry, Kind, Tree};
use crate::transfer::stream::{Sink, Source, blocking_value, pump};
use crate::transfer::sync_plan::{Plan, plan, same_size_and_time};
use crate::transfer::sync_sides::{RemoteSide, delete_local, hash_local, list_local};
use crate::transfer::tree::{
    create_command, extract_and_move_script, extract_command, name_list, split_groups, stream_count,
};
use crate::transfer::upload::run_move_script;
use crate::transfer::{Endpoint, Shell, SyncOptions, SyncReport, machine, sftp_tree};

const MAX_PLANNED: usize = 200;
/// Largest unpack-and-move script sent inline with the data.
const MAX_INLINE_SCRIPT: usize = 64 * 1024;

pub(crate) async fn sync(
    source: Endpoint<'_>,
    destination: Endpoint<'_>,
    options: &SyncOptions,
) -> Result<SyncReport, Error> {
    let started = Instant::now();
    let excludes = Excludes::new(&options.exclude);
    let mut report = match (source, destination) {
        (Endpoint::Local(root), Endpoint::Machine { shell, sftp, path }) => {
            let machine = machine(shell, sftp, path);
            let mut remote = RemoteSide::open(&machine).await?;
            let (local, there) =
                tokio::join!(list_local(root.clone(), true), remote.list(&machine));
            let (local, there) = (local?, there?);
            let (root_ref, machine_ref, remote_ref) = (&root, &machine, &remote);
            let plan = decide(local, there, &excludes, options, move |paths| async move {
                let (ours, theirs) = tokio::join!(
                    hash_local(root_ref.clone(), paths.clone()),
                    remote_ref.hash(machine_ref, paths)
                );
                Ok((ours?, theirs?))
            })
            .await?;
            if !options.dry_run {
                send_up(&root, &machine, &remote, &plan, options).await?;
                remote.delete(&machine, &plan.delete).await?;
            }
            plan_report(&plan, options)
        }
        (Endpoint::Machine { shell, sftp, path }, Endpoint::Local(root)) => {
            let machine = machine(shell, sftp, path);
            let mut remote = RemoteSide::open(&machine).await?;
            if remote.kind != PathKind::Dir {
                return Err(not_a_folder(&machine.path));
            }
            let (there, local) =
                tokio::join!(remote.list(&machine), list_local(root.clone(), false));
            let (there, local) = (there?, local?);
            let (root_ref, machine_ref, remote_ref) = (&root, &machine, &remote);
            let plan = decide(there, local, &excludes, options, move |paths| async move {
                let (theirs, ours) = tokio::join!(
                    remote_ref.hash(machine_ref, paths.clone()),
                    hash_local(root_ref.clone(), paths)
                );
                Ok((theirs?, ours?))
            })
            .await?;
            if !options.dry_run {
                send_down(&machine, &remote, &root, &plan, options).await?;
                delete_local(root, plan.delete.clone()).await?;
            }
            plan_report(&plan, options)
        }
        (
            Endpoint::Machine { shell, sftp, path },
            Endpoint::Machine {
                shell: to_shell,
                sftp: to_sftp,
                path: to_path,
            },
        ) => {
            let from = machine(shell, sftp, path);
            let to = machine(to_shell, to_sftp, to_path);
            if from.is_windows || to.is_windows {
                return Err(Error::unsupported(
                    "a Windows server cannot be synced with a Linux path outside the shared folders; sync through a shared folder",
                ));
            }
            let (from_side, to_side) = tokio::join!(RemoteSide::open(&from), RemoteSide::open(&to));
            let (mut from_side, mut to_side) = (from_side?, to_side?);
            if from_side.kind != PathKind::Dir {
                return Err(not_a_folder(&from.path));
            }
            let (there, here) = tokio::join!(from_side.list(&from), to_side.list(&to));
            let (from_ref, to_ref, from_side_ref, to_side_ref) = (&from, &to, &from_side, &to_side);
            let plan = decide(there?, here?, &excludes, options, move |paths| async move {
                let (a, b) = tokio::join!(
                    from_side_ref.hash(from_ref, paths.clone()),
                    to_side_ref.hash(to_ref, paths)
                );
                Ok((a?, b?))
            })
            .await?;
            if !options.dry_run {
                relay(&from, &to, &to_side, &plan, options).await?;
                to_side.delete(&to, &plan.delete).await?;
            }
            plan_report(&plan, options)
        }
        (Endpoint::Local(_), Endpoint::Local(_)) => {
            return Err(Error::unsupported("syncing two local paths"));
        }
    };
    report.elapsed = started.elapsed();
    Ok(report)
}

async fn decide<F, Fut>(
    source: Vec<Entry>,
    destination: Vec<Entry>,
    excludes: &Excludes,
    options: &SyncOptions,
    hash: F,
) -> Result<Plan, Error>
where
    F: FnOnce(Vec<String>) -> Fut,
    Fut: Future<Output = Result<(HashMap<String, String>, HashMap<String, String>), Error>>,
{
    let decided = if options.checksum {
        let sizes: HashMap<&str, u64> = destination
            .iter()
            .filter(|entry| entry.kind == Kind::File)
            .map(|entry| (entry.path.as_str(), entry.size))
            .collect();
        let candidates: Vec<String> = source
            .iter()
            .filter(|entry| {
                entry.kind == Kind::File && sizes.get(entry.path.as_str()) == Some(&entry.size)
            })
            .map(|entry| entry.path.clone())
            .collect();
        let (ours, theirs) = hash(candidates).await?;
        plan(source, destination, excludes, options.delete, |a, b| {
            ours.get(&a.path)
                .is_some_and(|hash| theirs.get(&b.path) == Some(hash))
        })
    } else {
        plan(
            source,
            destination,
            excludes,
            options.delete,
            same_size_and_time,
        )
    };
    let plan = decided.map_err(Error::remote)?;
    options
        .progress
        .total_bytes
        .store(plan.bytes, Ordering::Relaxed);
    options
        .progress
        .total_files
        .store(plan.copied_files(), Ordering::Relaxed);
    Ok(plan)
}

fn plan_report(plan: &Plan, options: &SyncOptions) -> SyncReport {
    SyncReport {
        copied: plan.copied_files(),
        deleted: plan.delete.len() as u64,
        unchanged: plan.unchanged,
        bytes: plan.bytes,
        elapsed: Default::default(),
        planned: if options.dry_run {
            plan.describe(MAX_PLANNED)
        } else {
            Vec::new()
        },
    }
}

/// Local changes up into `machine.path`: tar streams into a staging folder there, then
/// one move into place.
async fn send_up(
    root: &Path,
    machine: &Machine<'_>,
    remote: &RemoteSide,
    plan: &Plan,
    options: &SyncOptions,
) -> Result<(), Error> {
    if plan.copy.is_empty() {
        return Ok(());
    }
    if !remote.tools.tar {
        let Some(sftp) = remote.sftp() else {
            return Err(Error::unsupported(
                "the machine has no tar to receive files",
            ));
        };
        let sessions = std::slice::from_ref(sftp);
        let target = sftp_path(&machine.path);
        return sftp_tree::upload(root, &plan.copy, sessions, &target, &options.progress).await;
    }
    // The staging folder sits inside the destination, so creating it creates both.
    let staging = join(&machine.path, &temp_name(""));
    let mut cleanup = RemoteTreeCleanup::new(machine, &staging);
    let (groups, shells) = groups(plan, options, machine);
    let script = extract_and_move_script(&plan.copy);
    if groups.len() == 1 && script.len() <= MAX_INLINE_SCRIPT {
        // One stream unpacks and moves into place in the same command.
        let opened = root.to_path_buf();
        let tree = blocking_value(move || Tree::open(&opened)).await?;
        let sent = pump(
            Source::Tar {
                tree,
                entries: plan.copy.clone(),
                gzip: false,
            },
            Sink::Command {
                shell: shells[0],
                command: sh(&script, &[path_word(&staging), path_word(&machine.path)]),
                prefix: Bytes::new(),
            },
            &options.progress,
        )
        .await;
        if let Err(error) = sent {
            machine.remove_tree(&staging).await;
            return Err(error);
        }
        cleanup.disarm();
        return Ok(());
    }
    let mut pumps = Vec::new();
    for (group, shell) in groups.into_iter().zip(shells) {
        let opened = root.to_path_buf();
        let tree = blocking_value(move || Tree::open(&opened)).await?;
        pumps.push(pump(
            Source::Tar {
                tree,
                entries: group,
                gzip: false,
            },
            Sink::Command {
                shell,
                command: extract_command(&staging, false),
                prefix: Bytes::new(),
            },
            &options.progress,
        ));
    }
    let results = futures::future::join_all(pumps).await;
    let moved = match results.into_iter().find(Result::is_err) {
        Some(Err(error)) => Err(error),
        _ => run_move_script(machine, &staging, &machine.path, &plan.copy).await,
    };
    if let Err(error) = moved {
        machine.remove_tree(&staging).await;
        return Err(error);
    }
    cleanup.disarm();
    Ok(())
}

/// Changes down into the local `root`: listed tar streams unpacked in-process, each file
/// replacing the old one atomically.
async fn send_down(
    machine: &Machine<'_>,
    remote: &RemoteSide,
    root: &Path,
    plan: &Plan,
    options: &SyncOptions,
) -> Result<(), Error> {
    if plan.copy.is_empty() {
        return Ok(());
    }
    if !remote.tools.tar {
        let Some(sftp) = remote.sftp() else {
            return Err(Error::unsupported("the machine has no tar to send files"));
        };
        let opened = root.to_path_buf();
        let tree = blocking_value(move || {
            std::fs::create_dir_all(&opened)?;
            Tree::open(&opened)
        })
        .await?;
        let source = sftp_path(&machine.path);
        let sessions = std::slice::from_ref(sftp);
        return sftp_tree::download(sessions, &source, &plan.copy, tree, &options.progress).await;
    }
    let opened = root.to_path_buf();
    blocking_value(move || std::fs::create_dir_all(&opened)).await?;
    let (groups, shells) = groups(plan, options, machine);
    let mut pumps = Vec::new();
    for (group, shell) in groups.into_iter().zip(shells) {
        let opened = root.to_path_buf();
        let tree = blocking_value(move || Tree::open(&opened)).await?;
        pumps.push(pump(
            Source::Command {
                shell,
                command: create_command(&machine.path, true, false),
                stdin: Bytes::from(name_list(&group)),
            },
            Sink::Tar { tree, gzip: false },
            &options.progress,
        ));
    }
    for result in futures::future::join_all(pumps).await {
        result?;
    }
    Ok(())
}

async fn relay(
    from: &Machine<'_>,
    to: &Machine<'_>,
    to_side: &RemoteSide,
    plan: &Plan,
    options: &SyncOptions,
) -> Result<(), Error> {
    if plan.copy.is_empty() {
        return Ok(());
    }
    if to_side.kind == PathKind::Missing {
        to.script("mkdir -p -- \"$1\"", &[path_word(&to.path)], Bytes::new())
            .await?;
    }
    let staging = join(&to.path, &temp_name(""));
    let mut cleanup = RemoteTreeCleanup::new(to, &staging);
    let sent = pump(
        Source::Command {
            shell: from.shell,
            command: create_command(&from.path, true, false),
            stdin: Bytes::from(name_list(&plan.copy)),
        },
        Sink::Command {
            shell: to.shell,
            command: extract_command(&staging, false),
            prefix: Bytes::new(),
        },
        &options.progress,
    )
    .await;
    let moved = match sent {
        Ok(_) => run_move_script(to, &staging, &to.path, &plan.copy).await,
        Err(error) => Err(error),
    };
    if let Err(error) = moved {
        to.remove_tree(&staging).await;
        return Err(error);
    }
    cleanup.disarm();
    Ok(())
}

/// The changed entries in groups, one per stream, with the shell each stream runs on.
fn groups<'a>(
    plan: &Plan,
    options: &SyncOptions,
    machine: &'a Machine<'_>,
) -> (Vec<Vec<Entry>>, Vec<&'a dyn Shell>) {
    let shells = machine.shells(stream_count(
        plan.bytes,
        options.parallel,
        machine.connections.len(),
    ));
    (split_groups(plan.copy.clone(), shells.len()), shells)
}

pub(crate) fn not_a_folder(path: &str) -> Error {
    Error::remote(format!("{path} is not a folder"))
}
