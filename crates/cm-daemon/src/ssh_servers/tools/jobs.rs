//! Background jobs: a command left running on a pooled connection, its recent output kept
//! for `job_read`. Ending a job — by `job_signal`, the connection ending, or the account
//! losing the server — signals its whole process group on the server (on Windows, ends its
//! process tree).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use cm_model::SshServerId;
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, mpsc, watch};
use tokio_util::sync::CancellationToken;

use super::arguments::{self, JobRead, JobSignal, JobStart, JobWrite, short};
use super::launch::{self, Leader};
use super::marker::{Marker, Seen};
use super::output::Window;
use super::run::{end_group, signal_group};
use super::{Authorized, Session};
use crate::ssh_servers::activity::{Kind, Registered};
use crate::ssh_servers::{SshServers, errors};

/// Output kept per job.
const KEPT: usize = 8 * 1024 * 1024;
/// Bytes one `job_read` returns at most.
const MAX_READ: usize = 30_000;
/// Finished jobs kept for reading, per connection.
const MAX_FINISHED: usize = 64;
const DEFAULT_WAIT_MS: u64 = 0;

#[derive(Default)]
pub(super) struct Jobs {
    next: AtomicU64,
    jobs: Mutex<BTreeMap<u64, Arc<Job>>>,
}

pub(super) struct Job {
    id: String,
    server: SshServerId,
    server_name: String,
    input: cm_ssh::ProcessInput,
    state: Mutex<State>,
    changes: watch::Sender<u64>,
    started: Instant,
    /// Cancelled when the job must end; the pump keeps it listed until then.
    cancel: CancellationToken,
}

struct State {
    output: Window,
    /// From the marker, for the platform the job started on.
    leader: Option<Leader>,
    exit: Option<cm_ssh::Exit>,
    /// Why the daemon ended it, if it did.
    ended: Option<&'static str>,
    elapsed: Option<Duration>,
}

impl Jobs {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, Arc<Job>>> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, id: &str) -> Result<Arc<Job>, String> {
        arguments::id(id, "job")?;
        self.lock()
            .values()
            .find(|job| job.id == id)
            .cloned()
            .ok_or_else(|| format!("there is no job {} on this connection", short(id)))
    }

    /// Ends every running job, as the connection closes.
    pub(super) fn end_all(&self) {
        for job in self.lock().values() {
            job.cancel.cancel();
        }
    }

    fn add(&self, number: u64, job: Arc<Job>) {
        let mut jobs = self.lock();
        jobs.insert(number, job);
        let finished: Vec<u64> = jobs
            .iter()
            .filter(|(_, job)| job.state().exit.is_some())
            .map(|(number, _)| *number)
            .collect();
        for number in finished
            .iter()
            .take(finished.len().saturating_sub(MAX_FINISHED))
        {
            jobs.remove(number);
        }
    }
}

impl Job {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.changes
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    fn summary(&self) -> Value {
        let state = self.state();
        let mut summary = json!({
            "job": self.id,
            "server": self.server_name,
            "state": if state.exit.is_some() { "exited" } else { "running" },
            "output_bytes": state.output.end(),
            "elapsed_ms": u64::try_from(state.elapsed.unwrap_or_else(|| self.started.elapsed()).as_millis()).unwrap_or(u64::MAX),
        });
        match &state.exit {
            Some(cm_ssh::Exit::Code(code)) => summary["exit_code"] = json!(code),
            Some(cm_ssh::Exit::Signal(signal)) => summary["signal"] = json!(signal),
            Some(cm_ssh::Exit::Unknown) => summary["exit_code"] = Value::Null,
            None => {}
        }
        if let Some(ended) = state.ended {
            summary["ended_by"] = json!(ended);
        }
        summary
    }
}

pub(super) async fn start(
    session: &Session,
    arguments: JobStart,
    server: &mut String,
) -> Result<Value, String> {
    arguments::command(&arguments.command)?;
    if let Some(cwd) = &arguments.cwd {
        arguments::path(cwd, "cwd")?;
    }
    let authorized = session.authorize(&arguments.server).await?;
    authorized.name().clone_into(server);
    let permit = session.limits.job()?;
    let connection = session
        .servers
        .connection(&authorized.record, &authorized.servers)
        .await
        .map_err(|failure| failure.text(authorized.name()))?;
    let pty = arguments.pty.then(|| cm_ssh::Pty {
        term: "xterm-256color".to_owned(),
        cols: 200,
        rows: 50,
    });
    let platform = connection.platform();
    let launch = launch::launch(
        platform,
        &arguments.command,
        arguments.cwd.as_deref(),
        pty.is_some(),
    )?;
    let process = connection
        .spawn(&launch.line, pty)
        .await
        .map_err(|error| errors::text(&error, authorized.name()))?;
    if !launch.stdin.is_empty() {
        process
            .input
            .write(launch.stdin)
            .await
            .map_err(|error| errors::text(&error, authorized.name()))?;
    }
    let number = session.jobs.next.fetch_add(1, Ordering::Relaxed) + 1;
    let registered = session.servers.work.register(
        authorized.record.id,
        Some(session.instance),
        Kind::Job,
        None,
    );
    let job = Arc::new(Job {
        id: format!("j{number}"),
        server: authorized.record.id,
        server_name: authorized.record.name.clone(),
        input: process.input,
        state: Mutex::new(State {
            output: Window::new(KEPT),
            leader: None,
            exit: None,
            ended: None,
            elapsed: None,
        }),
        changes: watch::Sender::new(0),
        started: Instant::now(),
        cancel: registered.cancelled().clone(),
    });
    session.jobs.add(number, Arc::clone(&job));
    tokio::spawn(pump(
        Arc::clone(&job),
        process.output,
        Arc::clone(&session.servers),
        authorized,
        (registered, permit),
        platform,
    ));
    let mut answer = json!({"job": job.id, "server": job.server_name, "state": "running"});
    if let Some(shell) = launch::shell_note(platform) {
        answer["shell"] = json!(shell);
    }
    Ok(answer)
}

/// Keeps the job's output until it exits, or ends it when it must end.
async fn pump(
    job: Arc<Job>,
    mut output: mpsc::Receiver<cm_ssh::ProcessEvent>,
    servers: Arc<SshServers>,
    authorized: Authorized,
    held: (Registered, OwnedSemaphorePermit),
    platform: cm_ssh::Platform,
) {
    let mut marker = Marker::new(platform);
    let exit = loop {
        let event = tokio::select! {
            () = job.cancel.cancelled() => {
                let leader = job.state().leader;
                if let Some(leader) = leader {
                    end_group(&servers, &authorized, leader).await;
                } else {
                    job.input.close().await;
                }
                let mut state = job.state();
                state.ended = Some("Claude Manager (the connection ended or the server is no longer available)");
                break cm_ssh::Exit::Unknown;
            }
            event = output.recv() => event,
        };
        let mut state = job.state();
        match event {
            Some(cm_ssh::ProcessEvent::Stdout(bytes)) => match marker.feed(&bytes) {
                Seen::Waiting => {}
                Seen::Done { leader, output } => {
                    state.leader = leader;
                    state.output.push(&output);
                }
                Seen::Passed => state.output.push(&bytes),
            },
            Some(cm_ssh::ProcessEvent::Stderr(bytes)) => state.output.push(&bytes),
            Some(cm_ssh::ProcessEvent::Exit(exit)) => {
                if let Seen::Done { output, .. } = marker.give_up() {
                    state.output.push(&output);
                }
                break exit;
            }
            None => break cm_ssh::Exit::Unknown,
        }
        drop(state);
        job.changed();
    };
    {
        let mut state = job.state();
        state.exit = Some(exit);
        state.elapsed = Some(job.started.elapsed());
    }
    job.changed();
    // A job that ended no longer counts, though its output stays readable.
    drop(held);
}

pub(super) async fn read(
    session: &Session,
    arguments: JobRead,
    server: &mut String,
) -> Result<Value, String> {
    let job = session.jobs.find(&arguments.job)?;
    session.authorize_id(job.server).await?;
    job.server_name.clone_into(server);
    let offset = arguments.offset.unwrap_or(0);
    let wait = arguments::wait(arguments.wait_ms, DEFAULT_WAIT_MS);
    let mut changes = job.changes.subscribe();
    let is_waiting = |job: &Job| {
        let state = job.state();
        state.exit.is_none() && state.output.end() <= offset
    };
    if !wait.is_zero() && is_waiting(&job) {
        let _ = tokio::time::timeout(wait, async {
            while is_waiting(&job) {
                if changes.changed().await.is_err() {
                    return;
                }
            }
        })
        .await;
    }
    let slice = job.state().output.read(offset, MAX_READ);
    let mut answer = job.summary();
    let end = job.state().output.end();
    answer["output"] = json!(slice.text);
    answer["offset"] = json!(slice.offset);
    answer["next_offset"] = json!(slice.next);
    if slice.dropped > 0 {
        answer["dropped_bytes"] = json!(slice.dropped);
    }
    if slice.next < end {
        answer["more"] = json!(true);
    }
    Ok(answer)
}

pub(super) async fn write(
    session: &Session,
    arguments: JobWrite,
    server: &mut String,
) -> Result<Value, String> {
    let job = session.jobs.find(&arguments.job)?;
    session.authorize_id(job.server).await?;
    job.server_name.clone_into(server);
    arguments::stdin(&arguments.data)?;
    if job.state().exit.is_some() {
        return Err(format!("job {} has exited", job.id));
    }
    if !arguments.data.is_empty() {
        job.input
            .write(Bytes::from(arguments.data))
            .await
            .map_err(|error| errors::text(&error, &job.server_name))?;
    }
    if arguments.close_stdin {
        job.input
            .eof()
            .await
            .map_err(|error| errors::text(&error, &job.server_name))?;
    }
    Ok(job.summary())
}

pub(super) async fn signal(
    session: &Session,
    arguments: JobSignal,
    server: &mut String,
) -> Result<Value, String> {
    let job = session.jobs.find(&arguments.job)?;
    let authorized = session.authorize_id(job.server).await?;
    job.server_name.clone_into(server);
    let (leader, is_running) = {
        let state = job.state();
        (state.leader, state.exit.is_none())
    };
    if !is_running {
        return Ok(job.summary());
    }
    let name = arguments.signal.name();
    let sent = match leader {
        Some(leader) => signal_group(&session.servers, &authorized, leader, name).await,
        // Without its pid, the server's own signal request is all there is.
        None => job
            .input
            .signal(name)
            .await
            .map_err(|error| errors::text(&error, &job.server_name)),
    };
    // Give a job that takes the signal a moment to report its end.
    let mut changes = job.changes.subscribe();
    let _ = tokio::time::timeout(Duration::from_millis(500), async {
        while job.state().exit.is_none() {
            if changes.changed().await.is_err() {
                return;
            }
        }
    })
    .await;
    // A job that ended meanwhile leaves nothing to signal: that is no failure.
    match sent {
        Err(error) if job.state().exit.is_none() => Err(error),
        _ => Ok(job.summary()),
    }
}

pub(super) fn list(session: &Session) -> Value {
    let jobs: Vec<Value> = session
        .jobs
        .lock()
        .values()
        .map(|job| job.summary())
        .collect();
    json!({"jobs": jobs})
}
