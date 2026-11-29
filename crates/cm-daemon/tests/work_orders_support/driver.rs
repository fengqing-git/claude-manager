//! Drives a factory step by step against [`Model`]: after everything the test does, exactly
//! the tasks the rules call for start, on the workers they call for, and nothing else.

use std::collections::HashMap;
use std::time::Duration;

use cm_proto::{TeamJob, TeamJobState, TeamWaitReason, TeamWorkerKind};
use tokio::time::Instant;

use super::model::{Model, Stand, Worker};
use super::worker::Run;
use super::{Factory, session};

/// How long nothing more may start after a pass, before the test goes on.
const QUIET: Duration = Duration::from_millis(500);

pub struct Driver {
    pub factory: Factory,
    pub model: Model,
    /// Runs under way, by task.
    pub runs: HashMap<String, Run>,
    /// Each task's conversation with its worker.
    pub sessions: HashMap<String, String>,
    /// When each run was seen to start, oldest first, with its task.
    pub started: Vec<(Instant, String)>,
    /// A task waited for the starts-per-minute limit at some point.
    pub saw_rate_limit: bool,
    /// What feedback each task was sent back with, by round.
    pub feedback: HashMap<String, Vec<String>>,
}

impl Driver {
    pub fn new(factory: Factory, alpha_cap: usize, beta_cap: usize, codex_cap: usize) -> Self {
        let workers = vec![
            Worker {
                key: factory.alpha.to_string(),
                kind: TeamWorkerKind::Account,
                cap: alpha_cap,
            },
            Worker {
                key: factory.beta.to_string(),
                kind: TeamWorkerKind::Account,
                cap: beta_cap,
            },
            Worker {
                key: factory.codex.clone(),
                kind: TeamWorkerKind::Codex,
                cap: codex_cap,
            },
        ];
        let leader_cap = (alpha_cap + beta_cap + codex_cap).max(4);
        Self {
            factory,
            model: Model {
                stands: HashMap::new(),
                workers,
                leader_cap,
            },
            runs: HashMap::new(),
            sessions: HashMap::new(),
            started: Vec::new(),
            saw_rate_limit: false,
            feedback: HashMap::new(),
        }
    }

    /// Adds tasks the test just created, waiting.
    pub fn queued(&mut self, jobs: &[TeamJob]) {
        for job in jobs {
            self.model
                .stands
                .insert(job.id.clone(), Stand::Waiting { pinned: None });
        }
    }

    /// Checks that what the rules call for starts, and only that; the new runs say their
    /// conversation started. Returns the tasks that started.
    pub async fn settle(&mut self) -> Vec<String> {
        let jobs = self.factory.jobs().await;
        let expected = self.model.predict(&jobs);
        let mut started = Vec::new();
        for (id, worker) in expected {
            let run = self.wait_for_run(&id).await;
            let job = self.factory.job(&id).await;
            let on = job
                .helper
                .map(|helper| helper.to_string())
                .or(job.agent.clone())
                .unwrap_or_default();
            assert_eq!(
                on, worker,
                "{} went to {} rather than the worker the rules pick",
                job.title, job.helper_name
            );
            self.check_first_words(&id, &job, &run).await;
            let session = self
                .sessions
                .entry(id.clone())
                .or_insert_with(session)
                .clone();
            let mut run = run;
            run.start(&session);
            self.started.push((Instant::now(), id.clone()));
            self.model
                .stands
                .insert(id.clone(), Stand::Active { worker });
            self.runs.insert(id.clone(), run);
            started.push(id);
        }
        tokio::time::sleep(QUIET).await;
        let unexpected: Vec<String> = self
            .factory
            .workers
            .unclaimed()
            .iter()
            .map(|run| run.cwd.display().to_string())
            .collect();
        assert!(
            unexpected.is_empty(),
            "runs the rules did not call for: {unexpected:?}"
        );
        self.check_limits().await;
        started
    }

    async fn wait_for_run(&mut self, id: &str) -> Run {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if self
                .factory
                .workers
                .unclaimed()
                .iter()
                .any(|run| run.is_for(id))
            {
                return self.factory.workers.take_job(id).await;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        // Held back longer than a pass takes: only the starts-per-minute limit may do that.
        let job = self.factory.job(id).await;
        if job.state == TeamJobState::Queued || job.state == TeamJobState::ChangesRequested {
            let reason = job.waiting.as_ref().map(|waiting| waiting.reason);
            assert_eq!(
                reason,
                Some(TeamWaitReason::RateLimited),
                "{} did not start: {job:#?}",
                job.title
            );
            self.saw_rate_limit = true;
        }
        self.factory.workers.take_job(id).await
    }

    /// A new task gets the task and its criteria; one sent back continues its conversation
    /// with the feedback.
    async fn check_first_words(&self, id: &str, job: &TeamJob, run: &Run) {
        let rounds = self.feedback.get(id).map_or(0, Vec::len);
        if rounds == 0 {
            assert_eq!(
                run.resumed(),
                None,
                "{} starts a new conversation",
                job.title
            );
            let words = run.heard(&format!("[{}]", job.title)).await;
            assert!(words.contains("## Acceptance criteria"), "{words}");
            return;
        }
        assert_eq!(
            run.resumed(),
            self.sessions.get(id).map(String::as_str),
            "{} continues its own conversation",
            job.title
        );
        let header = format!("[Changes requested by the main account - review {rounds}]");
        let words = run.heard(&header).await;
        let feedback = self.feedback[id].last().unwrap();
        for line in feedback.lines() {
            assert!(words.contains(&format!("> {line}")), "{words}");
        }
    }

    /// Nobody works on more than they may, and the daemon's view of who works on what is the
    /// rules' view.
    pub async fn check_limits(&self) {
        let jobs = self.factory.jobs().await;
        let mut active: Vec<(String, String)> = jobs
            .iter()
            .filter(|job| {
                matches!(
                    job.state,
                    TeamJobState::Starting | TeamJobState::Working | TeamJobState::Pausing
                )
            })
            .map(|job| {
                let on = job
                    .helper
                    .map(|helper| helper.to_string())
                    .or(job.agent.clone())
                    .unwrap_or_default();
                (job.id.clone(), on)
            })
            .collect();
        active.sort();
        let mut modelled: Vec<(String, String)> = self
            .model
            .stands
            .iter()
            .filter_map(|(id, stand)| match stand {
                Stand::Active { worker } => Some((id.clone(), worker.clone())),
                _ => None,
            })
            .collect();
        modelled.sort();
        assert_eq!(active, modelled, "who works on what");
        for worker in &self.model.workers {
            assert!(self.model.active_on(&worker.key) <= worker.cap);
        }
        assert!(active.len() <= self.model.leader_cap);
    }

    /// The worker reports on `id`; with `commit`, it committed a file first. The task waits
    /// for review.
    pub async fn complete(&mut self, id: &str, commit: bool) -> Option<String> {
        let mut run = self.runs.remove(id).expect("a run under way");
        let commit = commit.then(|| {
            let title = format!(
                "Work on {id} round {}",
                self.feedback.get(id).map_or(0, Vec::len)
            );
            self.factory
                .commit_in(&run.cwd, &format!("{id}.txt"), &title)
        });
        let session = self.sessions[id].clone();
        run.report(&session, &format!("## Done\n{id} is done."));
        run.until_ended().await;
        let worker = match self.model.stands.get(id) {
            Some(Stand::Active { worker }) => worker.clone(),
            other => panic!("{id} was not running: {other:?}"),
        };
        self.factory.until_state(id, TeamJobState::Review).await;
        self.model
            .stands
            .insert(id.to_owned(), Stand::Review { worker });
        commit
    }

    pub async fn accept(&mut self, id: &str) {
        let job = self.factory.accept(id, "Merged; the tests pass.").await;
        assert_eq!(job.state, TeamJobState::Done);
        self.model.stands.insert(id.to_owned(), Stand::Done);
    }

    pub async fn send_back(&mut self, id: &str, feedback: &str) {
        let job = self.factory.send_back(id, feedback).await;
        let worker = match self.model.stands.get(id) {
            Some(Stand::Review { worker }) => worker.clone(),
            other => panic!("{id} was not in review: {other:?}"),
        };
        assert!(
            matches!(
                job.state,
                TeamJobState::ChangesRequested | TeamJobState::Starting | TeamJobState::Working
            ),
            "{job:#?}"
        );
        self.feedback
            .entry(id.to_owned())
            .or_default()
            .push(feedback.to_owned());
        self.model.stands.insert(
            id.to_owned(),
            Stand::Waiting {
                pinned: Some(worker),
            },
        );
    }

    /// The task running longest.
    pub fn oldest_running(&self) -> Option<String> {
        self.started
            .iter()
            .map(|(_, id)| id)
            .find(|id| matches!(self.model.stands.get(*id), Some(Stand::Active { .. })))
            .cloned()
    }

    pub fn is_all_done(&self) -> bool {
        self.model
            .stands
            .values()
            .all(|stand| *stand == Stand::Done)
    }
}
