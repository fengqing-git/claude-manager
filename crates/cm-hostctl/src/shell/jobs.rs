//! Background jobs: started now, read, fed and stopped later.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::ChildStdin;
use tokio::sync::Notify;

use super::command::{Priority, interrupt_tree, is_alive, kill_tree, shell_command, spawn_shell};
use super::detached::{DetachedStore, read_log};
use super::log::{Chunk, OutputLog};
use super::processes::Processes;
use super::run::Exit;
use crate::build_slots::Slot;

#[derive(Debug, thiserror::Error)]
pub(crate) enum JobError {
    #[error("no job `{0}`; job_list shows the jobs")]
    NotFound(String),
    #[error("job `{0}` does not take input (it is detached, or its input was closed)")]
    NoInput(String),
    #[error("detached jobs need Claude Manager's state folder, which this connection lacks")]
    NoStateFolder,
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JobState {
    Running,
    Exited(Exit),
    /// A detached job that is gone; its exit status is not known.
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobSignal {
    Interrupt,
    Terminate,
    Kill,
}

#[derive(Debug, Clone)]
pub(crate) struct JobSummary {
    pub(crate) id: String,
    pub(crate) pid: u32,
    pub(crate) command: String,
    pub(crate) state: JobState,
    /// Seconds since the Unix epoch.
    pub(crate) started: u64,
    pub(crate) is_detached: bool,
}

pub(crate) struct JobRead {
    pub(crate) chunk: Chunk,
    pub(crate) state: JobState,
}

pub(crate) struct StartRequest {
    pub(crate) script: String,
    pub(crate) cwd: PathBuf,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) is_detached: bool,
    pub(crate) priority: Priority,
    /// Held until the job's shell exits; detached jobs take none.
    pub(crate) slot: Option<Slot>,
}

struct Job {
    pid: u32,
    command: String,
    started: u64,
    log: Arc<Mutex<OutputLog>>,
    state: Arc<Mutex<JobState>>,
    changed: Arc<Notify>,
    stdin: Arc<tokio::sync::Mutex<Option<ChildStdin>>>,
}

#[derive(Default)]
struct Inner {
    next: u32,
    jobs: BTreeMap<u32, Arc<Job>>,
    /// Where this connection last read each job, by id.
    cursors: HashMap<String, u64>,
}

pub(crate) struct Jobs {
    inner: Mutex<Inner>,
    processes: Processes,
    detached: Option<DetachedStore>,
}

impl Jobs {
    pub(crate) fn new(processes: Processes, detached: Option<DetachedStore>) -> Self {
        Self {
            inner: Mutex::default(),
            processes,
            detached,
        }
    }

    pub(crate) async fn start(&self, request: StartRequest) -> Result<JobSummary, JobError> {
        if request.is_detached {
            let store = self.detached.as_ref().ok_or(JobError::NoStateFolder)?;
            let entry = store.start(
                &request.script,
                &request.cwd,
                &request.env,
                request.priority,
            )?;
            return Ok(JobSummary {
                id: format!("d{}", entry.pid),
                pid: entry.pid,
                command: entry.command,
                state: JobState::Running,
                started: entry.started,
                is_detached: true,
            });
        }
        let job = self.spawn(request)?;
        let summary = summary(&self.register(Arc::clone(&job)), &job);
        Ok(summary)
    }

    fn spawn(&self, request: StartRequest) -> Result<Arc<Job>, JobError> {
        let mut command = shell_command(&request.script, request.priority);
        command
            .current_dir(&request.cwd)
            .envs(request.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        command.process_group(0);
        let mut child = spawn_shell(&mut command, request.priority)?;
        let slot = request.slot;
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("the command exited before it started"))?;
        let tracked = self.processes.track(pid);
        let job = Arc::new(Job {
            pid,
            command: request.script,
            started: now(),
            log: Arc::default(),
            state: Arc::new(Mutex::new(JobState::Running)),
            changed: Arc::default(),
            stdin: Arc::new(tokio::sync::Mutex::new(child.stdin.take())),
        });
        for pipe in [
            child.stdout.take().map(boxed),
            child.stderr.take().map(boxed),
        ]
        .into_iter()
        .flatten()
        {
            tokio::spawn(collect(
                pipe,
                Arc::clone(&job.log),
                Arc::clone(&job.changed),
            ));
        }
        let state = Arc::clone(&job.state);
        let changed = Arc::clone(&job.changed);
        tokio::spawn(async move {
            let exit = match child.wait().await {
                Ok(status) => match status.code() {
                    Some(code) => Exit::Code(code),
                    None => signal_of(status),
                },
                Err(_) => Exit::Code(-1),
            };
            // The build is over (ended, stopped or killed): the next one may start.
            drop(slot);
            // What it started in its group stops with the connection.
            tracked.keep();
            *state.lock().unwrap_or_else(PoisonError::into_inner) = JobState::Exited(exit);
            changed.notify_waiters();
        });
        Ok(job)
    }

    fn register(&self, job: Arc<Job>) -> String {
        let mut inner = self.lock();
        inner.next += 1;
        let number = inner.next;
        inner.jobs.insert(number, job);
        format!("j{number}")
    }

    /// Output from `offset`, or from where this connection last read; waits up to `wait`
    /// for something new while the job runs.
    pub(crate) async fn read(
        &self,
        id: &str,
        offset: Option<u64>,
        max_bytes: usize,
        wait: Duration,
    ) -> Result<JobRead, JobError> {
        let from = offset.unwrap_or_else(|| self.lock().cursors.get(id).copied().unwrap_or(0));
        let read = match parse_id(id) {
            Some(JobId::Session(number)) => {
                let job = self
                    .lock()
                    .jobs
                    .get(&number)
                    .cloned()
                    .ok_or_else(|| JobError::NotFound(id.to_owned()))?;
                read_session(&job, from, max_bytes, wait).await
            }
            Some(JobId::Detached(pid)) => {
                let entry = self
                    .detached
                    .as_ref()
                    .and_then(|store| store.find(pid))
                    .ok_or_else(|| JobError::NotFound(id.to_owned()))?;
                let deadline = tokio::time::Instant::now() + wait;
                loop {
                    let chunk = read_log(&entry.log, from, max_bytes)?;
                    let state = detached_state(pid);
                    if !chunk.text.is_empty()
                        || state != JobState::Running
                        || tokio::time::Instant::now() >= deadline
                    {
                        break JobRead { chunk, state };
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
            None => return Err(JobError::NotFound(id.to_owned())),
        };
        self.lock().cursors.insert(id.to_owned(), read.chunk.next);
        Ok(read)
    }

    pub(crate) async fn write(
        &self,
        id: &str,
        text: Option<&str>,
        should_close: bool,
    ) -> Result<(), JobError> {
        let Some(JobId::Session(number)) = parse_id(id) else {
            return Err(JobError::NoInput(id.to_owned()));
        };
        let job = self
            .lock()
            .jobs
            .get(&number)
            .cloned()
            .ok_or_else(|| JobError::NotFound(id.to_owned()))?;
        let mut stdin = job.stdin.lock().await;
        let pipe = stdin
            .as_mut()
            .ok_or_else(|| JobError::NoInput(id.to_owned()))?;
        if let Some(text) = text {
            pipe.write_all(text.as_bytes()).await?;
            pipe.flush().await?;
        }
        if should_close {
            *stdin = None;
        }
        Ok(())
    }

    pub(crate) fn signal(&self, id: &str, signal: JobSignal) -> Result<(), JobError> {
        let pid = match parse_id(id) {
            Some(JobId::Session(number)) => self.lock().jobs.get(&number).map(|job| job.pid),
            Some(JobId::Detached(pid)) => self
                .detached
                .as_ref()
                .and_then(|store| store.find(pid))
                .map(|entry| entry.pid),
            None => None,
        }
        .ok_or_else(|| JobError::NotFound(id.to_owned()))?;
        match signal {
            JobSignal::Interrupt => interrupt_tree(pid),
            JobSignal::Terminate => kill_tree(pid, false),
            JobSignal::Kill => kill_tree(pid, true),
        }
        Ok(())
    }

    pub(crate) fn list(&self) -> Vec<JobSummary> {
        let mut summaries: Vec<JobSummary> = self
            .lock()
            .jobs
            .iter()
            .map(|(number, job)| summary(&format!("j{number}"), job))
            .collect();
        if let Some(store) = &self.detached {
            summaries.extend(store.list().into_iter().map(|entry| JobSummary {
                id: format!("d{}", entry.pid),
                pid: entry.pid,
                command: entry.command,
                state: detached_state(entry.pid),
                started: entry.started,
                is_detached: true,
            }));
        }
        summaries
    }

    pub(crate) fn running_count(&self) -> usize {
        self.list()
            .iter()
            .filter(|job| job.state == JobState::Running)
            .count()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

enum JobId {
    Session(u32),
    Detached(u32),
}

fn parse_id(id: &str) -> Option<JobId> {
    if let Some(number) = id.strip_prefix('j') {
        return number.parse().ok().map(JobId::Session);
    }
    id.strip_prefix('d')?.parse().ok().map(JobId::Detached)
}

fn summary(id: &str, job: &Job) -> JobSummary {
    JobSummary {
        id: id.to_owned(),
        pid: job.pid,
        command: job.command.clone(),
        state: job
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
        started: job.started,
        is_detached: false,
    }
}

async fn read_session(job: &Job, from: u64, max_bytes: usize, wait: Duration) -> JobRead {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let changed = job.changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        let chunk = job
            .log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .read(from, max_bytes);
        let state = job
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if !chunk.text.is_empty() || state != JobState::Running {
            return JobRead { chunk, state };
        }
        if tokio::time::timeout_at(deadline, changed).await.is_err() {
            return JobRead { chunk, state };
        }
    }
}

fn detached_state(pid: u32) -> JobState {
    if is_alive(pid) {
        JobState::Running
    } else {
        JobState::Ended
    }
}

fn boxed(pipe: impl AsyncRead + Unpin + Send + 'static) -> Box<dyn AsyncRead + Unpin + Send> {
    Box::new(pipe)
}

async fn collect(
    mut pipe: Box<dyn AsyncRead + Unpin + Send>,
    log: Arc<Mutex<OutputLog>>,
    changed: Arc<Notify>,
) {
    let mut buffer = vec![0; 16 * 1024];
    while let Ok(count) = pipe.read(&mut buffer).await {
        if count == 0 {
            break;
        }
        log.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(&buffer[..count]);
        changed.notify_waiters();
    }
}

fn signal_of(status: std::process::ExitStatus) -> Exit {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Exit::Signal(signal);
        }
    }
    let _ = status;
    Exit::Code(-1)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn jobs() -> Jobs {
        Jobs::new(Processes::default(), None)
    }

    fn start(script: &str) -> StartRequest {
        StartRequest {
            script: script.to_owned(),
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            is_detached: false,
            priority: Priority::Normal,
            slot: None,
        }
    }

    #[tokio::test]
    async fn a_job_holds_its_build_slot_until_it_ends() {
        use crate::build_slots::{BuildSlots, SlotError};

        let folder = tempfile::tempdir().unwrap();
        let slots = BuildSlots::new(folder.path().to_owned(), "A".to_owned());
        let _other = slots.take().await.unwrap();
        let jobs = jobs();
        jobs.start(StartRequest {
            priority: Priority::Low,
            slot: Some(slots.take().await.unwrap()),
            ..start("sleep 30")
        })
        .await
        .unwrap();
        assert!(matches!(
            slots.clone().waiting(Duration::ZERO).take().await,
            Err(SlotError::Busy { .. })
        ));
        jobs.signal("j1", JobSignal::Kill).unwrap();
        assert!(slots.waiting(Duration::from_secs(5)).take().await.is_ok());
    }

    #[tokio::test]
    async fn reads_new_output_as_it_arrives_and_the_exit_code() {
        let jobs = jobs();
        let job = jobs
            .start(start("echo one; sleep 0.3; echo two; exit 4"))
            .await
            .unwrap();
        assert_eq!(job.id, "j1");
        let first = jobs
            .read("j1", None, 1024, Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(first.chunk.text, "one\n");
        let mut rest = String::new();
        let state = loop {
            let read = jobs
                .read("j1", None, 1024, Duration::from_secs(5))
                .await
                .unwrap();
            rest.push_str(&read.chunk.text);
            if read.state != JobState::Running && read.chunk.text.is_empty() {
                break read.state;
            }
        };
        assert_eq!(rest, "two\n");
        assert_eq!(state, JobState::Exited(Exit::Code(4)));
    }

    #[tokio::test]
    async fn takes_input_and_stops_on_request() {
        let jobs = jobs();
        jobs.start(start("cat")).await.unwrap();
        jobs.write("j1", Some("hello\n"), false).await.unwrap();
        let read = jobs
            .read("j1", None, 1024, Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(read.chunk.text, "hello\n");
        jobs.signal("j1", JobSignal::Terminate).unwrap();
        let read = jobs
            .read("j1", None, 1024, Duration::from_secs(5))
            .await
            .unwrap();
        assert!(matches!(read.state, JobState::Exited(_)));
        assert!(matches!(
            jobs.write("d1", Some("x"), false).await,
            Err(JobError::NoInput(_))
        ));
    }

    #[tokio::test]
    async fn stops_everything_with_the_connection() {
        let processes = Processes::default();
        let jobs = Jobs::new(processes.clone(), None);
        let job = jobs.start(start("sleep 30")).await.unwrap();
        processes.stop_all();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!is_alive(job.pid));
        assert!(matches!(
            jobs.start(StartRequest {
                is_detached: true,
                ..start("true")
            })
            .await,
            Err(JobError::NoStateFolder)
        ));
    }
}
