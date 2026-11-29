//! One run of a task, from its start until it reports, pauses, is cancelled or goes quiet
//! for too long (`watchdog`): what both kinds of helper share. An account works in its Linux
//! (`account.rs`); an agent on this computer (`agents/run.rs`).

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{TeamJobItem, TeamJobState, TeamSpeaker};
use tokio::sync::watch;
use tokio::time::Instant;

use super::Team;
use super::board::Wish;
use super::git::{Git, Outcome};
use super::live::images::Image;
use super::note::Note;
pub(super) use super::task::{Doer, Task};
use super::{account, cause};

pub(super) enum Start {
    /// A new task: its text, and the commit or branch the worktree starts from.
    Fresh { task: String, base: String },
    /// A message in the task's conversation.
    Again {
        message: String,
        from: TeamSpeaker,
        images: Vec<Image>,
        /// The user's messages it carries, already in the transcript.
        carried: Vec<String>,
    },
}

/// How a run ended.
pub(super) struct Ended {
    pub(super) state: TeamJobState,
    pub(super) note: Option<Note>,
    pub(super) report: Option<String>,
    pub(super) outcome: Option<Outcome>,
    /// The message the run was to send, when it ended before the helper got it.
    pub(super) pending: Option<String>,
}

impl Ended {
    pub(super) fn new(state: TeamJobState, note: Note) -> Self {
        Self {
            state,
            note: Some(note),
            report: None,
            outcome: None,
            pending: None,
        }
    }

    pub(super) fn cancelled() -> Self {
        Self {
            state: TeamJobState::Cancelled,
            note: None,
            report: None,
            outcome: None,
            pending: None,
        }
    }
}

/// How long getting a run going may take from its start: the helper's Linux up (it may be
/// booting, or installing packages for its first time), the program opened. The worktree
/// has limits of its own (`worktrees.rs`). Not a limit on the task: once its program runs,
/// only going quiet ends it.
pub(super) const SETUP_LIMIT: Duration = Duration::from_secs(30 * 60);

/// When a run ended, on both clocks: what a check after it takes is not the run's.
#[derive(Debug, Clone, Copy)]
pub(super) struct RanUntil {
    pub(super) at: jiff::Timestamp,
    pub(super) instant: Instant,
}

impl RanUntil {
    pub(super) fn now() -> Self {
        Self {
            at: jiff::Timestamp::now(),
            instant: Instant::now(),
        }
    }
}

/// Why a run stops before the helper reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    Cancel,
    Shutdown,
}

pub(super) async fn run(
    team: Arc<Team>,
    id: String,
    start: Start,
    mut wish: watch::Receiver<Wish>,
) {
    let ended = match super::task::load(&team, &id).await {
        Ok(task) => {
            let run = Run::new(start);
            team.record_start(&id, &run).await;
            match task.doer {
                Doer::Account(_) => account::drive(&team, &id, task, run, &mut wish).await,
                Doer::Agent(_) => super::agents::run::drive(&team, &id, task, run, &mut wish).await,
            }
        }
        Err(ended) => *ended,
    };
    team.revoke_task_tools(&id);
    let ran_until = RanUntil::now();
    // The project's check (驗收指令) runs before the run's end is told; it has its own times.
    match team.check_run(&id, &ended, &mut wish).await {
        Some(checked) => team.finish_checked(&id, ended, checked, ran_until).await,
        None => team.finish_at(&id, ended, None, ran_until).await,
    }
    team.after_run(&id).await;
    team.kick();
}

impl super::Team {
    /// The message a run starts with, in the transcript; the user's own are there already.
    async fn record_start(&self, id: &str, run: &Run) {
        if run.carried.is_empty() {
            self.record(
                id,
                [TeamJobItem::Message {
                    from: run.from,
                    text: super::live::bound::text(&run.input, super::live::bound::MAX_TEXT),
                    images: run.images.iter().map(|image| image.view.clone()).collect(),
                    id: None,
                }],
            );
        } else {
            self.carry(id, &run.carried);
        }
        self.flush_live(id).await;
    }
}

/// What a run was started with, and how it ends when it ends early.
pub(super) struct Run {
    pub(super) input: String,
    /// The commit or branch a new task starts from; `None` when it goes on.
    pub(super) requested_base: Option<String>,
    /// When getting it going has taken too long ([`SETUP_LIMIT`]).
    setup_until: Instant,
    /// A message the helper never got waits for the next resume or reply.
    unsent: Option<String>,
    pub(super) from: TeamSpeaker,
    /// Images that go with `input`.
    pub(super) images: Vec<Image>,
    pub(super) carried: Vec<String>,
}

impl Run {
    fn new(start: Start) -> Self {
        let (input, requested_base, from, images, carried) = match start {
            Start::Fresh { task, base } => (
                task,
                Some(base),
                TeamSpeaker::Leader,
                Vec::new(),
                Vec::new(),
            ),
            Start::Again {
                message,
                from,
                images,
                carried,
            } => (message, None, from, images, carried),
        };
        let unsent = requested_base.is_none().then(|| input.clone());
        Self {
            input,
            requested_base,
            setup_until: Instant::now() + SETUP_LIMIT,
            unsent,
            from,
            images,
            carried,
        }
    }

    pub(super) fn is_fresh(&self) -> bool {
        self.requested_base.is_some()
    }

    /// Before the helper got the message: it stays for the next run.
    pub(super) fn early(&self, mut ended: Ended) -> Ended {
        if ended.state != TeamJobState::Cancelled {
            ended.pending = self.unsent.clone();
        }
        ended
    }

    pub(super) fn stopped(&self, stop: Stop) -> Ended {
        match stop {
            Stop::Cancel => Ended::cancelled(),
            Stop::Shutdown => {
                let (state, note) = super::lifecycle::interrupted(!self.is_fresh());
                self.early(Ended::new(state, note))
            }
        }
    }

    pub(super) fn paused(&self) -> Ended {
        self.early(Ended::new(TeamJobState::Paused, Note::PausedBeforeStart))
    }
}

pub(super) fn guest(path: &std::path::Path) -> Result<String, String> {
    cm_instance::guest_path(path)
        .ok_or_else(|| "the worktree's path cannot be reached from the sandbox".into())
}

/// A new task works from now on.
pub(super) async fn working(team: &Team, id: &str) {
    team.change(id, true, |entry| {
        entry.job.state = TeamJobState::Working;
        entry.running_since = Some(Instant::now());
    })
    .await;
}

/// Reads what the branch holds once the helper reported. A stop or cancel now skips reading
/// the branch rather than losing the report.
pub(super) async fn read_branch(
    id: &str,
    git: &Git<'_>,
    task: &Task,
    base: &str,
    wish: &mut watch::Receiver<Wish>,
    ended: &mut Ended,
) {
    if ended.report.is_none() {
        return;
    }
    let reading = git.outcome(&task.worktree, base, &task.branch, true);
    // Each git command has its own time limit (`git.rs`).
    match guarded(reading, wish, true).await {
        Ok(Ok(outcome)) => ended.outcome = Some(outcome),
        Ok(Err(problem)) => {
            tracing::info!(job = id, "could not read what the branch holds");
            if ended.state == TeamJobState::Done {
                let note = cause::of_git(&problem).unwrap_or(Note::BranchUnread { problem });
                ended.note = Some(note);
            }
        }
        Err(_) => {}
    }
}

pub(super) enum Guard {
    Stop(Stop),
    Pause,
}

/// Runs a step of getting `run` going unless the task is cancelled, paused or stopped first;
/// past [`SETUP_LIMIT`] the step fails, saying so.
pub(super) async fn preparing<T>(
    work: impl Future<Output = Result<T, String>>,
    wish: &mut watch::Receiver<Wish>,
    run: &Run,
    is_fresh: bool,
) -> Result<Result<T, String>, Guard> {
    let bounded = tokio::time::timeout_at(run.setup_until, work);
    let done = guarded(bounded, wish, is_fresh).await?;
    Ok(done.unwrap_or_else(|_| {
        Err(format!(
            "getting the run going took longer than {} minutes",
            SETUP_LIMIT.as_secs() / 60
        ))
    }))
}

/// Runs `work` unless the task is cancelled, paused or stopped first. A new task cannot
/// pause before it works.
pub(super) async fn guarded<T>(
    work: impl Future<Output = T>,
    wish: &mut watch::Receiver<Wish>,
    is_fresh: bool,
) -> Result<T, Guard> {
    let mut work = std::pin::pin!(work);
    loop {
        let wished = *wish.borrow_and_update();
        match wished {
            Wish::Cancel => return Err(Guard::Stop(Stop::Cancel)),
            Wish::Shutdown => return Err(Guard::Stop(Stop::Shutdown)),
            Wish::Pause if !is_fresh => return Err(Guard::Pause),
            Wish::Pause | Wish::Run => {}
        }
        tokio::select! {
            output = &mut work => return Ok(output),
            changed = wish.changed() => if changed.is_err() {
                return Err(Guard::Stop(Stop::Cancel));
            },
        }
    }
}
