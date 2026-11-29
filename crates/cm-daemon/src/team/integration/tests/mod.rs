//! The merge queue on real git repositories in temporary folders (`docs/team-dispatch.md`〈測試
//! 計畫〉 A2): a goal of a team whose accounts' "Linux" runs git on this computer, tasks put
//! straight on the board with branches the test commits on, and part B2's `spawn_task` and
//! `run_site_checks` stood in for where the test needs them.
// The test Linux runs git and Mac paths.
#![cfg(unix)]

mod land;
mod local;
mod matrix;
mod queue;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_model::{Folder, FolderId, FolderIdentity, Language};
use cm_proto::{
    TeamCheckOutcome, TeamCheckResult, TeamIntegration, TeamJob, TeamJobPlace, TeamJobState,
    TeamMember, TeamMemberRef, TeamMergeItem, TeamNotification, TeamNotificationKind,
};
use cm_store::{TeamCheckDefRecord, TeamGoalRecord};
use jiff::Timestamp;

use self::local::LocalLinux;
use super::Key;
use crate::team::Team;
use crate::team::board::tests::entry;
use crate::team::roles::pack::tests::{TEAM, role_team};
use crate::team::spawn::SpawnAsk;
use crate::team::tests::{Fixture, fixture};

pub(super) const GOAL: &str = "oabc12";
const WAIT: Duration = Duration::from_secs(30);

/// What a test's `spawn_task` does while the test asks for it: the task goes on the board as
/// part B2 would put it, queued, its branch not made yet.
pub(super) async fn hand(team: &Arc<Team>, ask: &SpawnAsk) -> Option<Result<TeamJob, String>> {
    {
        let mut handed = team.integration.handed.lock().unwrap();
        handed.as_mut()?.push(ask.clone());
    }
    let id = crate::team::naming::job_id(|id| team.board().get(id).is_some())?;
    let mut task = entry(&id, ask.leader, ask.leader, TeamJobState::Queued);
    task.job.title.clone_from(&ask.title);
    task.job.folder.clone_from(&ask.folder);
    task.job.branch = format!("cm/lucky/{id}");
    task.job.helper_name = "Lucky".into();
    task.session = None;
    task.job.place = Some(TeamJobPlace {
        team: ask.team.clone(),
        role: ask.role.clone(),
        goal: ask.goal.clone(),
        progress: None,
        handovers: 0,
        is_legacy: false,
        work: Some(ask.work.clone()),
        placement: None,
        flow: ask.flow.clone(),
    });
    task.base = ask.base.clone().unwrap_or_default();
    task.order.base_ref.clone_from(&ask.base);
    task.order.spec = Some(ask.task.clone());
    task.order.criteria.clone_from(&ask.criteria);
    team.board().insert(task);
    team.save(&id).await;
    Some(team.job(&id).ok_or_else(|| "gone".to_owned()))
}

/// A goal of team `TEAM` over a real repository `work` (branch `main`), shared with Main
/// (監工) and Lucky (coding).
pub(in crate::team::integration) struct Bench {
    pub(super) fixture: Fixture,
    pub(super) team: Arc<Team>,
    pub(super) linux: Arc<LocalLinux>,
    pub(super) repo: PathBuf,
    pub(super) key: Key,
    /// `main`'s first commit.
    pub(super) start: String,
}

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let output = cm_platform::std_child_output(
        std::process::Command::new("/usr/bin/git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null"),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn member(worker: TeamMemberRef, name: &str) -> TeamMember {
    TeamMember {
        worker,
        name: name.into(),
        concurrency: 1,
        running: 0,
        model: None,
        effort: None,
    }
}

impl Bench {
    pub(super) async fn new() -> Self {
        let fixture = fixture().await;
        let repo = fixture.root.join("work");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("README.md"), "# Project\n").unwrap();
        std::fs::write(repo.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "Start"]);
        let start = git(&repo, &["rev-parse", "HEAD"]);
        let (main, helper) = (fixture.main, fixture.helper);
        let shared = repo.clone();
        fixture
            .store
            .call(move |store| {
                let folder = Folder {
                    id: FolderId::generate(),
                    path: shared.display().to_string(),
                    identity: FolderIdentity {
                        file_id: 7,
                        birth_ns: 7,
                    },
                    created_at: Timestamp::UNIX_EPOCH,
                };
                store.create_folder(&folder, &[main, helper], &[])
            })
            .await
            .unwrap();
        let mut team = role_team();
        team.roles[0].members = vec![member(TeamMemberRef::Account(main), "Main")];
        team.roles[1].members = vec![member(TeamMemberRef::Account(helper), "Lucky")];
        fixture.team.put_role_team(team).await;
        let folder = repo.display().to_string();
        fixture
            .store
            .call(move |store| {
                store.save_team_goal(&TeamGoalRecord {
                    id: GOAL.into(),
                    team: TEAM.into(),
                    title: "Ship the editor".into(),
                    folder,
                    session: None,
                    lead: Some(main),
                    state: "running".into(),
                    is_archived: false,
                    lead_changes: "[]".into(),
                    created_at: Timestamp::UNIX_EPOCH,
                    updated_at: Timestamp::UNIX_EPOCH,
                })
            })
            .await
            .unwrap();
        let linux = LocalLinux::new();
        let team = Team::new(
            fixture.store.clone(),
            fixture.events.clone(),
            fixture.instances.clone(),
            Arc::clone(&linux) as Arc<dyn crate::team::Linux>,
            crate::team::testing::computer(&fixture.root),
            Box::new(|| Language::En),
        );
        let key = Key {
            goal: GOAL.into(),
            repository: repo.display().to_string(),
        };
        Self {
            fixture,
            team,
            linux,
            repo,
            key,
            start,
        }
    }

    /// Lets `spawn_task` hand out tasks, which the test reads back.
    pub(super) fn hand_out(&self) {
        *self.team.integration.handed.lock().unwrap() = Some(Vec::new());
    }

    pub(super) fn handed(&self) -> Vec<SpawnAsk> {
        self.team
            .integration
            .handed
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_default()
    }

    pub(super) fn git(&self, args: &[&str]) -> String {
        git(&self.repo, args)
    }

    /// Commits `text` as `file` on `branch` (made from `main`'s first commit when new), in a
    /// worktree of its own outside the repository; the new commit.
    pub(super) fn commit_on(&self, branch: &str, file: &str, text: &str) -> String {
        let worktree = self
            .fixture
            .root
            .join(format!("wt-{}", branch.replace('/', "-")));
        if !worktree.exists() {
            let exists = cm_platform::std_child_output(
                std::process::Command::new("/usr/bin/git")
                    .args(["rev-parse", "--verify", "--quiet"])
                    .arg(format!("refs/heads/{branch}"))
                    .current_dir(&self.repo),
            )
            .unwrap()
            .status
            .success();
            let place = worktree.display().to_string();
            if exists {
                self.git(&["worktree", "add", "-q", &place, branch]);
            } else {
                self.git(&["worktree", "add", "-q", "-b", branch, &place, &self.start]);
            }
        }
        std::fs::write(worktree.join(file), text).unwrap();
        git(&worktree, &["add", file]);
        git(
            &worktree,
            &["commit", "-q", "-m", &format!("Change {file}")],
        );
        git(&worktree, &["rev-parse", "HEAD"])
    }

    /// Commits `text` as `file` on `main`, in the repository folder itself.
    pub(super) fn commit_on_main(&self, file: &str, text: &str) -> String {
        std::fs::write(self.repo.join(file), text).unwrap();
        self.git(&["add", file]);
        self.git(&["commit", "-q", "-m", &format!("Main changes {file}")]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// A task of the goal on the board, `state`, on branch `cm/lucky/<id>` from `start`.
    pub(super) async fn task(
        &self,
        id: &str,
        title: &str,
        depends_on: &[&str],
        state: TeamJobState,
    ) {
        let mut task = entry(id, self.fixture.main, self.fixture.helper, state);
        task.job.title = title.into();
        task.job.folder = self.key.repository.clone();
        task.job.branch = format!("cm/lucky/{id}");
        task.job.helper_name = "Lucky".into();
        task.job.depends_on = depends_on.iter().map(|id| (*id).to_owned()).collect();
        let mut place = crate::team::roles::pack::tests::place(Some("coding"));
        place.goal = Some(GOAL.into());
        task.job.place = Some(place);
        task.base.clone_from(&self.start);
        task.order.base_ref = Some("HEAD".into());
        self.team.board().insert(task);
        self.team.save(id).await;
    }

    /// The task is accepted (as part B2's `accept` would end) and queued.
    pub(super) async fn accept(&self, id: &str) {
        self.team
            .change(id, true, |entry| entry.job.state = TeamJobState::Done)
            .await
            .unwrap();
        self.team.enqueue_merge(id).await;
    }

    pub(super) async fn read(&self) -> Option<TeamIntegration> {
        self.team.read_integration(&self.key).await.unwrap()
    }

    /// The branch once nothing runs on it and `reached` holds.
    pub(super) async fn until(
        &self,
        what: &str,
        reached: impl Fn(&TeamIntegration) -> bool,
    ) -> TeamIntegration {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let is_quiet = self.team.integration.passes().is_empty();
            if is_quiet
                && let Some(integration) = self.read().await
                && reached(&integration)
            {
                return integration;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the integration branch never got {what}: {:#?}",
                self.read().await
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Waits for every pass to end.
    pub(super) async fn quiet(&self) -> TeamIntegration {
        self.until("quiet", |_| true).await
    }

    pub(super) async fn news(&self) -> Vec<TeamNotification> {
        self.team
            .notifications()
            .await
            .into_iter()
            .filter(|note| note.kind == TeamNotificationKind::Integration)
            .collect()
    }

    /// The project's checks: `id` runs at `when`.
    pub(super) async fn checks(&self, defs: Vec<TeamCheckDefRecord>) {
        let folder = self.key.repository.clone();
        self.fixture
            .store
            .call(move |store| store.set_team_check_defs(TEAM, &folder, &defs))
            .await
            .unwrap();
    }

    pub(super) fn branch_head(&self) -> String {
        self.git(&["rev-parse", "refs/heads/cm/goal/oabc12"])
    }
}

/// Item `job`'s state, once it is queued.
pub(super) fn state_of(
    integration: &TeamIntegration,
    job: &str,
) -> Option<cm_proto::TeamMergeState> {
    integration
        .items
        .iter()
        .find(|item| item.job == job)
        .map(|item| item.state)
}

pub(super) fn item<'a>(integration: &'a TeamIntegration, job: &str) -> &'a TeamMergeItem {
    integration
        .items
        .iter()
        .find(|item| item.job == job)
        .unwrap_or_else(|| panic!("{job} is not queued: {integration:#?}"))
}

pub(super) fn check_def(id: &str, merge: bool, last: bool) -> TeamCheckDefRecord {
    TeamCheckDefRecord {
        id: id.into(),
        name: Some(format!("The {id} check")),
        command: format!("just {id}"),
        timeout_minutes: 10,
        platform: None,
        on_task: !merge && !last,
        on_merge: merge,
        on_final: last,
    }
}

pub(super) fn result(id: &str, outcome: TeamCheckOutcome, output: &str) -> TeamCheckResult {
    TeamCheckResult {
        id: id.into(),
        outcome,
        exit_code: Some(if outcome == TeamCheckOutcome::Passed {
            0
        } else {
            1
        }),
        output: output.into(),
        started_at: Timestamp::UNIX_EPOCH,
        ended_at: Timestamp::UNIX_EPOCH,
    }
}
