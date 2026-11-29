//! A work-order factory for the scenario tests: a main account (Main) with two helper
//! accounts (Alpha, Beta) and Codex on this computer, all played by the test through
//! [`worker`], over one git repository shared with all three accounts. Calls go through the
//! protocol as JSON, so the tests follow the protocol rather than its Rust types.
#![allow(dead_code)]

pub mod daemon;
pub mod driver;
pub mod model;
pub mod tools;
pub mod worker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_client::Client;
use cm_model::InstanceId;
use cm_platform::MemoryStore;
use cm_proto::method::{self, Method, Unary};
use cm_proto::{ApiError, TeamJob, TeamJobState};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::Instant;

use self::daemon::Daemon;
use self::worker::Workers;
use crate::common::{canonical, project_dir, ready_instance};

/// How long a test waits for a task to get somewhere.
pub const WAIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(25);

macro_rules! methods {
    ($($name:ident => $method:literal,)*) => {
        $(
            struct $name;
            impl Method for $name {
                const NAME: &'static str = $method;
                type Params = Value;
                type Output = Value;
            }
            impl Unary for $name {}
        )*

        /// Calls `method` with JSON parameters.
        pub async fn rpc(client: &Client, method: &str, params: Value) -> Result<Value, ApiError> {
            match method {
                $($method => client.call::<$name>(params).await,)*
                other => panic!("add {other} to the methods the tests call"),
            }
        }
    };
}

methods! {
    TeamCreate => "team.create",
    TeamJobs => "team.jobs",
    TeamUpdate => "team.update",
    TeamMove => "team.move",
    TeamAccept => "team.accept",
    TeamSendBack => "team.sendBack",
    TeamReassign => "team.reassign",
    TeamHistory => "team.history",
    TeamSetFactory => "team.setFactory",
    TeamPause => "team.pause",
    TeamResume => "team.resume",
    TeamRetry => "team.retry",
    TeamCancel => "team.cancel",
    TeamDelete => "team.delete",
    TeamReply => "team.reply",
    TeamReport => "team.report",
    TeamAdopt => "team.adopt",
    TeamWatching => "team.watching",
    TeamAcceptances => "team.acceptances",
    TeamNotifications => "team.notifications",
    TeamGet => "team.get",
    TeamSet => "team.set",
    TeamAnswer => "team.answer",
    TeamProjects => "team.projects",
    TeamSetProject => "team.setProject",
    TeamReviewPolicy => "team.reviewPolicy",
    TeamSetReviewPolicy => "team.setReviewPolicy",
    InstanceStart => "instance.start",
    InstanceStop => "instance.stop",
    InstanceUpdate => "instance.update",
    FolderList => "folder.list",
    FolderSetReadOnly => "folder.setReadOnly",
    TeamsCreate => "teams.create",
    TeamsList => "teams.list",
    TeamsUpdate => "teams.update",
    TeamsUpdateRole => "teams.updateRole",
    TeamsSetMembers => "teams.setMembers",
    TeamsCreateTasks => "teams.createTasks",
    TeamsWorkers => "teams.workers",
    TeamsHoldWorker => "teams.holdWorker",
    TeamsActivity => "teams.activity",
    TeamHandoff => "team.handoff",
    TeamRelated => "team.related",
}

/// Who works, and how much each takes at once.
#[derive(Debug, Clone, Copy)]
pub struct Setup {
    /// Alpha's task limit; `None` is automatic.
    pub alpha: Option<u32>,
    pub beta: Option<u32>,
    /// Codex's concurrency.
    pub codex: u32,
    /// The factory switch when the tasks are created.
    pub factory_running: bool,
    /// What a minute of a worker's rest after failed starts lasts.
    pub rest_unit: Duration,
    /// Whether the user shared the repository with Alpha and Beta too, not only with Main.
    pub shared_with_helpers: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            alpha: Some(2),
            beta: Some(1),
            codex: 1,
            factory_running: true,
            rest_unit: Duration::from_secs(60),
            shared_with_helpers: true,
        }
    }
}

pub struct Factory {
    pub root: TempDir,
    pub daemon: Option<Daemon>,
    pub client: Client,
    pub main: InstanceId,
    pub alpha: InstanceId,
    pub beta: InstanceId,
    /// The Codex agent's id.
    pub codex: String,
    /// The repository, as the daemon names it.
    pub repo: PathBuf,
    _project: TempDir,
    pub workers: Workers,
    rest_unit: Duration,
}

impl Factory {
    pub async fn start(setup: Setup) -> Self {
        init_logging();
        let root = tempfile::Builder::new().prefix("wo").tempdir().unwrap();
        let daemon =
            Daemon::start(root.path(), Arc::new(MemoryStore::new()), setup.rest_unit).await;
        let client = daemon.client().await;
        // The factory hands out new work the old way, which the app no longer can.
        cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
        let codex_program = root.path().join("bin").join("codex");
        let workers = Workers::install(
            &root.path().join("ctl"),
            &[
                &daemon.paths.data_dir().join(cm_daemon::SCRIPTED_CLAUDE),
                &codex_program,
            ],
        );
        let main = ready_instance(&client, "Main").await.instance.id;
        let alpha = ready_instance(&client, "Alpha").await.instance.id;
        let beta = ready_instance(&client, "Beta").await.instance.id;
        for (account, limit) in [(alpha, setup.alpha), (beta, setup.beta)] {
            let change = match limit {
                Some(limit) => json!({"kind": "set", "value": limit}),
                None => json!({"kind": "auto"}),
            };
            rpc(
                &client,
                "instance.update",
                json!({"id": account, "patch": {"taskLimit": change}}),
            )
            .await
            .unwrap();
        }
        let project = project_dir();
        git_init(project.path());
        let repo = canonical(project.path());
        let mut sharers = vec![main.to_string()];
        if setup.shared_with_helpers {
            sharers.extend([alpha.to_string(), beta.to_string()]);
        }
        client
            .call::<method::FolderAdd>(cm_proto::AddFolder {
                path: repo.to_str().unwrap().into(),
                instances: sharers,
                replace: false,
            })
            .await
            .unwrap();
        let agent = client
            .call::<method::TeamAddAgent>(
                serde_json::from_value(json!({
                    "name": "Codex",
                    "kind": "codex",
                    "program": codex_program.to_str().unwrap(),
                    "args": [],
                    "concurrency": setup.codex,
                }))
                .unwrap(),
            )
            .await
            .unwrap();
        rpc(
            &client,
            "team.set",
            json!({"instance": "Main", "enabled": true, "helpers": [alpha, beta], "agents": [agent.id]}),
        )
        .await
        .unwrap();
        let factory = Self {
            root,
            daemon: Some(daemon),
            client,
            main,
            alpha,
            beta,
            codex: agent.id,
            repo,
            _project: project,
            workers,
            rest_unit: setup.rest_unit,
        };
        factory.set_factory(setup.factory_running).await;
        factory
    }

    pub fn daemon(&self) -> &Daemon {
        self.daemon.as_ref().expect("the daemon runs")
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        rpc(&self.client, method, params).await
    }

    /// Calls `method` and expects an answer.
    pub async fn ok(&self, method: &str, params: Value) -> Value {
        match self.call(method, params.clone()).await {
            Ok(answer) => answer,
            Err(error) => panic!("{method} {params} was refused: {error:?}"),
        }
    }

    pub async fn set_factory(&self, running: bool) -> Value {
        self.ok(
            "team.setFactory",
            json!({"instance": "Main", "running": running}),
        )
        .await
    }

    /// Queues `tasks` for Main in the repository.
    pub async fn create(&self, tasks: Value) -> Vec<TeamJob> {
        let created = self
            .ok(
                "team.create",
                json!({"instance": "Main", "folder": self.repo.to_str().unwrap(), "tasks": tasks}),
            )
            .await;
        serde_json::from_value(created).unwrap()
    }

    pub async fn jobs(&self) -> Vec<TeamJob> {
        serde_json::from_value(self.ok("team.jobs", Value::Null).await).unwrap()
    }

    pub async fn job(&self, id: &str) -> TeamJob {
        self.jobs()
            .await
            .into_iter()
            .find(|job| job.id == id)
            .unwrap_or_else(|| panic!("task {id} is gone"))
    }

    /// Waits until task `id` reaches what `reached` checks.
    pub async fn until(&self, id: &str, what: &str, reached: impl Fn(&TeamJob) -> bool) -> TeamJob {
        let deadline = Instant::now() + WAIT;
        loop {
            let job = self.jobs().await.into_iter().find(|job| job.id == id);
            if let Some(job) = job.filter(|job| reached(job)) {
                return job;
            }
            assert!(
                Instant::now() < deadline,
                "task {id} never got {what}: {:#?}",
                self.jobs().await.into_iter().find(|job| job.id == id)
            );
            tokio::time::sleep(POLL).await;
        }
    }

    pub async fn until_state(&self, id: &str, state: TeamJobState) -> TeamJob {
        self.until(id, &format!("{state:?}"), |job| job.state == state)
            .await
    }

    pub async fn history(&self, id: &str) -> Value {
        self.ok("team.history", json!({"job": id})).await
    }

    pub async fn accept(&self, id: &str, note: &str) -> TeamJob {
        serde_json::from_value(
            self.ok("team.accept", json!({"job": id, "note": note}))
                .await,
        )
        .unwrap()
    }

    pub async fn send_back(&self, id: &str, feedback: &str) -> TeamJob {
        serde_json::from_value(
            self.ok("team.sendBack", json!({"job": id, "feedback": feedback}))
                .await,
        )
        .unwrap()
    }

    /// Calls Main's `team` tool `name` as its Claude Code would in `conversation`, working in
    /// the repository; the tool's JSON answer and whether it is an error.
    pub async fn main_tool(
        &self,
        conversation: Option<&str>,
        name: &str,
        arguments: Value,
    ) -> (Value, bool) {
        let answer = cm_daemon::testing::team_tool(
            self.daemon().paths.data_dir(),
            self.main,
            &self.repo,
            conversation,
            name,
            arguments,
        )
        .await
        .expect("the daemon is registered");
        let text = answer["content"][0]["text"].as_str().unwrap_or_default();
        (
            serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned())),
            answer["isError"].as_bool().unwrap_or(false),
        )
    }

    /// Eligibility naming accounts.
    pub fn only(&self, accounts: &[InstanceId]) -> Value {
        json!({"accounts": accounts})
    }

    /// Commits a file in a worktree, as the worker would.
    pub fn commit_in(&self, worktree: &Path, file: &str, message: &str) -> String {
        std::fs::write(worktree.join(file), format!("{message}\n")).unwrap();
        git(worktree, &["add", file]);
        git(worktree, &["commit", "-q", "-m", message]);
        git(worktree, &["rev-parse", "--short", "HEAD"])
    }

    /// Stops the daemon gracefully and starts it again on the same data.
    pub async fn restart(&mut self) {
        let daemon = self.daemon.take().expect("the daemon runs");
        let secrets = daemon.secrets();
        daemon.stop().await;
        let daemon = Daemon::start(self.root.path(), secrets, self.rest_unit).await;
        self.client = daemon.client().await;
        cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
        self.daemon = Some(daemon);
    }

    /// Ends the daemon as a crash would and starts it again on the same data.
    pub async fn crash_and_restart(&mut self) {
        let daemon = self.daemon.take().expect("the daemon runs");
        let secrets = daemon.secrets();
        daemon.crash().await;
        let daemon = Daemon::start(self.root.path(), secrets, self.rest_unit).await;
        self.client = daemon.client().await;
        cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
        self.daemon = Some(daemon);
    }

    pub async fn stop(mut self) {
        if let Some(daemon) = self.daemon.take() {
            daemon.stop().await;
        }
    }
}

impl Drop for Factory {
    /// Nothing the test started outlives it, even when it fails half way.
    fn drop(&mut self) {
        for run in self.workers.all() {
            run.kill();
        }
    }
}

/// A new conversation or session id, as Claude Code and Codex make them.
pub fn session() -> String {
    InstanceId::generate().to_string()
}

/// A task for `team.create`.
pub fn task(title: &str, priority: &str, eligibility: Value, depends_on: &[String]) -> Value {
    let mut task = json!({
        "title": title,
        "task": format!("Do {title}. [{title}]"),
        "criteria": format!("{title} works"),
        "priority": priority,
        "dependsOn": depends_on,
    });
    if !eligibility.is_null() {
        task["eligibility"] = eligibility;
    }
    task
}

/// `T-0007`.
pub fn label(job: &TeamJob) -> String {
    format!("T-{:04}", job.number)
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new("/usr/bin/git");
    command
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir);
    let output = cm_platform::std_child_output(&mut command).unwrap();
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn git_init(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "# Project\n").unwrap();
    git(dir, &["add", "README.md"]);
    git(dir, &["commit", "-q", "-m", "Start"]);
}

/// Daemon logs to the file `WORK_ORDERS_LOG` names, when set.
fn init_logging() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some(path) = std::env::var_os("WORK_ORDERS_LOG") else {
            return;
        };
        let file = std::fs::File::create(path).unwrap();
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new(
                "cm_daemon::team=debug,cm_daemon=info",
            ))
            .with_writer(std::sync::Mutex::new(file))
            .with_ansi(false)
            .try_init();
    });
}
