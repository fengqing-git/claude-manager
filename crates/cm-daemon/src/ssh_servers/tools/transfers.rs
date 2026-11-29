//! `upload`, `download`, `sync`, `transfer_wait` and `transfer_cancel`. A transfer runs on a
//! task of its own; the tool waits up to 50 seconds and otherwise returns its progress. Files
//! in the account's shared folders are read and written on this computer directly, the rest
//! through Linux; the server side uses parallel pooled connections.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use super::arguments::{self, Copy, Direction, Sync, TransferTarget, TransferWait, short};
use super::guest_shell::GuestShell;
use super::paths::{self, Access, Place};
use super::{Authorized, Session};
use crate::ssh_servers::activity::Kind;
use crate::ssh_servers::errors;

/// Parallel streams for big files and folders.
const PARALLEL: usize = 4;
/// How long a transfer tool waits before answering with progress.
const FIRST_WAIT_MS: u64 = 50_000;
/// Transfers whose outcome is still to be read, per connection.
const MAX_KEPT: usize = 64;

type Outcome = Option<Result<Value, String>>;

#[derive(Default)]
pub(super) struct Transfers {
    next: AtomicU64,
    transfers: Mutex<BTreeMap<u64, Arc<Transfer>>>,
}

struct Transfer {
    id: String,
    kind: &'static str,
    server: cm_model::SshServerId,
    server_name: String,
    progress: Arc<cm_ssh::Progress>,
    started: Instant,
    outcome: watch::Receiver<Outcome>,
    task: AbortHandle,
}

impl Transfers {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, Arc<Transfer>>> {
        self.transfers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, id: &str) -> Result<(u64, Arc<Transfer>), String> {
        arguments::id(id, "transfer")?;
        self.lock()
            .iter()
            .find(|(_, transfer)| transfer.id == id)
            .map(|(number, transfer)| (*number, Arc::clone(transfer)))
            .ok_or_else(|| format!("there is no transfer {} on this connection", short(id)))
    }

    /// Stops every transfer, as the connection closes.
    pub(super) fn cancel_all(&self) {
        for transfer in std::mem::take(&mut *self.lock()).into_values() {
            transfer.task.abort();
        }
    }
}

/// One side of a transfer, before the shells it needs exist.
enum Side {
    Shared(std::path::PathBuf),
    Linux(String),
    Server(String),
}

pub(super) async fn upload(
    session: &Session,
    arguments: Copy,
    server: &mut String,
) -> Result<Value, String> {
    arguments::path(&arguments.source, "source")?;
    arguments::path(&arguments.destination, "destination")?;
    let authorized = session.authorize(&arguments.server).await?;
    authorized.name().clone_into(server);
    let source = local(session, &arguments.source, Access::Read).await?;
    let destination = Side::Server(arguments.destination);
    let options = cm_ssh::CopyOptions {
        verify: arguments.verify,
        compress: arguments.compress,
        parallel: PARALLEL,
        progress: Arc::default(),
    };
    begin(
        session,
        authorized,
        "upload",
        source,
        destination,
        Job::Copy(options),
    )
    .await
}

pub(super) async fn download(
    session: &Session,
    arguments: Copy,
    server: &mut String,
) -> Result<Value, String> {
    arguments::path(&arguments.source, "source")?;
    arguments::path(&arguments.destination, "destination")?;
    let authorized = session.authorize(&arguments.server).await?;
    authorized.name().clone_into(server);
    let destination = local(session, &arguments.destination, Access::Write).await?;
    let source = Side::Server(arguments.source);
    let options = cm_ssh::CopyOptions {
        verify: arguments.verify,
        compress: arguments.compress,
        parallel: PARALLEL,
        progress: Arc::default(),
    };
    begin(
        session,
        authorized,
        "download",
        source,
        destination,
        Job::Copy(options),
    )
    .await
}

pub(super) async fn sync(
    session: &Session,
    arguments: Sync,
    server: &mut String,
) -> Result<Value, String> {
    arguments::path(&arguments.source, "source")?;
    arguments::path(&arguments.destination, "destination")?;
    arguments::excludes(&arguments.exclude)?;
    let authorized = session.authorize(&arguments.server).await?;
    authorized.name().clone_into(server);
    let (source, destination) = match arguments.direction {
        Direction::Up => (
            local(session, &arguments.source, Access::Read).await?,
            Side::Server(arguments.destination),
        ),
        Direction::Down => (
            Side::Server(arguments.source),
            local(session, &arguments.destination, Access::Write).await?,
        ),
    };
    let options = cm_ssh::SyncOptions {
        delete: arguments.delete,
        checksum: arguments.checksum,
        exclude: arguments.exclude,
        dry_run: arguments.dry_run,
        parallel: PARALLEL,
        progress: Arc::default(),
    };
    begin(
        session,
        authorized,
        "sync",
        source,
        destination,
        Job::Sync(options),
    )
    .await
}

pub(super) async fn wait(
    session: &Session,
    arguments: TransferWait,
    server: &mut String,
) -> Result<Value, String> {
    let (number, transfer) = session.transfers.find(&arguments.transfer)?;
    transfer.server_name.clone_into(server);
    session.authorize_id(transfer.server).await?;
    let wait = arguments::wait(arguments.wait_ms, FIRST_WAIT_MS);
    Ok(answer(session, number, &transfer, wait).await)
}

pub(super) fn cancel(
    session: &Session,
    arguments: TransferTarget,
    server: &mut String,
) -> Result<Value, String> {
    let (number, transfer) = session.transfers.find(&arguments.transfer)?;
    transfer.server_name.clone_into(server);
    transfer.task.abort();
    session.transfers.lock().remove(&number);
    let mut answer = progress(&transfer);
    answer["state"] = json!("cancelled");
    Ok(answer)
}

/// A Linux path, resolved and placed.
async fn local(session: &Session, path: &str, access: Access) -> Result<Side, String> {
    let absolute = paths::absolute(path, &session.cwd)?;
    let instance = session.instance;
    let folders = session
        .servers
        .store
        .call(|store| store.list_folders())
        .await
        .map_err(|_| "Claude Manager could not read its shared folders".to_owned())?;
    let rules = session.servers.folder_rules();
    let placed = tokio::task::spawn_blocking(move || {
        paths::classify(&absolute, &folders, &rules, instance, access)
    })
    .await
    .map_err(|_| "Claude Manager could not check the path".to_owned())??;
    Ok(match placed {
        Place::Shared(path) => Side::Shared(path),
        Place::Linux(path) => Side::Linux(path),
    })
}

enum Job {
    Copy(cm_ssh::CopyOptions),
    Sync(cm_ssh::SyncOptions),
}

async fn begin(
    session: &Session,
    authorized: Authorized,
    kind: &'static str,
    source: Side,
    destination: Side,
    job: Job,
) -> Result<Value, String> {
    let permit = session.limits.transfer()?;
    let name = authorized.name().to_owned();
    // One round of sign-ins opens every connection the transfer runs on in parallel.
    let sftp = session
        .servers
        .connections(&authorized.record, &authorized.servers, PARALLEL)
        .await
        .map_err(|failure| failure.text(&name))?;
    let connection = sftp
        .first()
        .cloned()
        .ok_or_else(|| format!("{name}: no connection could be opened"))?;
    let progress = match &job {
        Job::Copy(options) => Arc::clone(&options.progress),
        Job::Sync(options) => Arc::clone(&options.progress),
    };
    let registered = session.servers.work.register(
        authorized.record.id,
        Some(session.instance),
        Kind::Transfer,
        None,
    );
    let guest = GuestShell::new(Arc::clone(&session.launcher));
    let (finished, outcome) = watch::channel(None);
    let error_name = name.clone();
    let task = tokio::spawn(async move {
        let _permit = permit;
        let source = endpoint(source, &guest, &connection, sftp.clone());
        let destination = endpoint(destination, &guest, &connection, sftp);
        let running = async {
            match &job {
                Job::Copy(options) => cm_ssh::copy(source, destination, options)
                    .await
                    .map(|report| copied(&report)),
                Job::Sync(options) => cm_ssh::sync(source, destination, options)
                    .await
                    .map(|report| synced(&report)),
            }
        };
        let result = tokio::select! {
            () = registered.cancelled().cancelled() => {
                Err(format!("the transfer was stopped: {error_name} is no longer available to this account"))
            }
            result = running => result.map_err(|error| errors::text(&error, &error_name)),
        };
        let _ = finished.send(Some(result));
    });
    let number = session.transfers.next.fetch_add(1, Ordering::Relaxed) + 1;
    let transfer = Arc::new(Transfer {
        id: format!("t{number}"),
        kind,
        server: authorized.record.id,
        server_name: name,
        progress,
        started: Instant::now(),
        outcome,
        task: task.abort_handle(),
    });
    {
        let mut transfers = session.transfers.lock();
        transfers.insert(number, Arc::clone(&transfer));
        while transfers.len() > MAX_KEPT {
            let Some((oldest, _)) = transfers
                .iter()
                .find(|(_, kept)| kept.outcome.borrow().is_some())
                .map(|(number, kept)| (*number, Arc::clone(kept)))
            else {
                break;
            };
            transfers.remove(&oldest);
        }
    }
    Ok(answer(
        session,
        number,
        &transfer,
        Duration::from_millis(FIRST_WAIT_MS),
    )
    .await)
}

fn endpoint<'a>(
    side: Side,
    guest: &'a GuestShell,
    connection: &'a cm_ssh::Connection,
    sftp: Vec<cm_ssh::Connection>,
) -> cm_ssh::Endpoint<'a> {
    match side {
        Side::Shared(path) => cm_ssh::Endpoint::Local(path),
        Side::Linux(path) => cm_ssh::Endpoint::Machine {
            shell: guest,
            sftp: Vec::new(),
            path,
        },
        Side::Server(path) => cm_ssh::Endpoint::Machine {
            shell: connection,
            sftp,
            path,
        },
    }
}

/// The outcome once the transfer is over (it is then forgotten), else its progress.
async fn answer(session: &Session, number: u64, transfer: &Transfer, wait: Duration) -> Value {
    let mut outcome = transfer.outcome.clone();
    let _ = tokio::time::timeout(wait, outcome.wait_for(Option::is_some)).await;
    let finished = outcome.borrow().clone();
    match finished {
        Some(result) => {
            session.transfers.lock().remove(&number);
            let mut answer = match result {
                Ok(report) => report,
                Err(error) => json!({"error": error}),
            };
            answer["transfer"] = json!(transfer.id);
            answer["kind"] = json!(transfer.kind);
            answer["state"] = json!(if answer.get("error").is_some() {
                "failed"
            } else {
                "done"
            });
            answer
        }
        None => {
            let mut answer = progress(transfer);
            answer["state"] = json!("running");
            answer["note"] = json!("still running; call transfer_wait with this transfer id");
            answer
        }
    }
}

fn progress(transfer: &Transfer) -> Value {
    let progress = &transfer.progress;
    json!({
        "transfer": transfer.id,
        "kind": transfer.kind,
        "server": transfer.server_name,
        "bytes": progress.bytes.load(Ordering::Relaxed),
        "total_bytes": progress.total_bytes.load(Ordering::Relaxed),
        "files": progress.files.load(Ordering::Relaxed),
        "total_files": progress.total_files.load(Ordering::Relaxed),
        "elapsed_ms": millis(transfer.started.elapsed()),
    })
}

fn copied(report: &cm_ssh::CopyReport) -> Value {
    json!({
        "files": report.files,
        "directories": report.directories,
        "bytes": report.bytes,
        "elapsed_ms": millis(report.elapsed),
        "method": report.method,
        "mib_per_s": rate(report.bytes, report.elapsed),
    })
}

fn synced(report: &cm_ssh::SyncReport) -> Value {
    let mut answer = json!({
        "copied": report.copied,
        "deleted": report.deleted,
        "unchanged": report.unchanged,
        "bytes": report.bytes,
        "elapsed_ms": millis(report.elapsed),
    });
    if !report.planned.is_empty() {
        answer["planned"] = json!(report.planned);
    }
    answer
}

fn millis(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

/// MiB per second, to one decimal.
fn rate(bytes: u64, elapsed: Duration) -> f64 {
    let seconds = elapsed.as_secs_f64();
    if seconds <= 0.0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)] // Shown rounded to one decimal.
    let mib = bytes as f64 / (1024.0 * 1024.0);
    (mib / seconds * 10.0).round() / 10.0
}
