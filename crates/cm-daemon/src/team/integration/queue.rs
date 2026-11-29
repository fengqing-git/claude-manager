//! One pass over a goal's merge queue (`docs/team-dispatch.md`〈一次合併〉): with the branch's
//! lock held, it tidies what needs no git, then merges one item at a time (dependencies
//! first), fast-forwards to accepted integration tasks, and runs the final checks once they
//! are due. Git only runs when there is something to do, so a quiet branch never starts an
//! account.

use std::path::PathBuf;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{
    MAX_INTEGRATION_ROUNDS, TeamCheckWhen, TeamIntegrateCause, TeamIntegration,
    TeamIntegrationProblem, TeamIntegrationState, TeamJobState, TeamMergeState,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::note::Note;
use super::super::stream;
use super::commands::{Listed, Merged, Repo};
use super::handout::Stopped;
use super::record::{self, Work, short};
use super::site::Checked;
use super::{Key, news};

/// Steps of one pass; a longer queue goes on in the next.
const MAX_STEPS: usize = 64;
/// Times a pass finds the branch moved under it before it leaves it to the next.
const MAX_RACES: u32 = 3;
const MAX_SUBJECT_CHARS: usize = 72;

/// How a step ended.
pub(super) enum Step {
    Done,
    /// The branch moved between reading it and moving it: read it again.
    Raced,
    /// Git or the checks worktree failed: the branch says why; the next pass tries again.
    Halted,
}

impl Team {
    /// Does what the integration branch of `key` has waiting, as far as it can now.
    pub(super) async fn advance(self: &Arc<Self>, key: &Key) {
        let lock = self.integration.lock(key);
        let _held = lock.lock().await;
        let Ok(Some(mut integration)) = self.read_integration(key).await else {
            return;
        };
        let path = PathBuf::from(&key.repository);
        let mut account: Option<InstanceId> = None;
        let mut races = 0;
        for _ in 0..MAX_STEPS {
            self.tidy(&mut integration).await;
            let facts = self.facts(&integration);
            let Some(work) = record::next_work(&integration, &facts) else {
                break;
            };
            let Some(opened) = account else {
                // Picked again for each pass: whoever can change the folder now.
                let Some(opened) = self.open_git(&mut integration).await else {
                    break;
                };
                let repo = Repo {
                    git: self.goal_git(opened, &key.goal),
                    path: &path,
                };
                if !self.read_head(&mut integration, &repo).await {
                    break;
                }
                self.sync(&mut integration, &repo, None).await;
                account = Some(opened);
                continue;
            };
            let repo = Repo {
                git: self.goal_git(opened, &key.goal),
                path: &path,
            };
            let step = match work {
                Work::FastForward { item, job } => {
                    self.fast_forward(&mut integration, &repo, opened, &item, &job)
                        .await
                }
                Work::Merge(job) => self.merge_item(&mut integration, &repo, opened, &job).await,
                Work::Final => self.final_step(&mut integration, opened).await,
            };
            match step {
                Step::Done => {}
                Step::Halted => break,
                Step::Raced => {
                    races += 1;
                    if races > MAX_RACES || !self.read_head(&mut integration, &repo).await {
                        break;
                    }
                }
            }
        }
        self.settle(&mut integration).await;
    }

    /// The branch's state once nothing runs: `conflict` while an item is stopped, else `idle`
    /// after a merge (`passed`, `failed` and `landed` stay until the next merge).
    async fn settle(&self, integration: &mut TeamIntegration) {
        let state = if integration
            .items
            .iter()
            .any(|item| item.state.is_blocking())
        {
            TeamIntegrationState::Conflict
        } else if matches!(
            integration.state,
            TeamIntegrationState::Merging
                | TeamIntegrationState::Checking
                | TeamIntegrationState::Conflict
        ) {
            TeamIntegrationState::Idle
        } else {
            integration.state
        };
        if state != integration.state {
            integration.state = state;
            self.keep(integration, &[]).await;
        }
    }

    /// What needs no git: items of tasks no longer accepted leave the queue (merged ones
    /// stay), and a stopped item whose integration task ended without resolving it waits
    /// without one (監工 hears of it, unless the task failed: that wakes it already).
    async fn tidy(&self, integration: &mut TeamIntegration) {
        let facts = self.facts(integration);
        let gone: Vec<String> = integration
            .items
            .iter()
            .filter(|item| match facts.states.get(&item.job) {
                None => true,
                Some(state) => *state != TeamJobState::Done && item.state != TeamMergeState::Merged,
            })
            .map(|item| item.job.clone())
            .collect();
        for job in &gone {
            tracing::info!(job, "a task left its merge queue: it is no longer accepted");
            self.drop_item(integration, job).await;
        }
        let mut ended = Vec::new();
        for item in &mut integration.items {
            let Some(handed) = item.integration_job.clone() else {
                continue;
            };
            if !item.state.is_blocking() {
                continue;
            }
            let state = facts.states.get(&handed).copied();
            if matches!(
                state,
                None | Some(TeamJobState::Cancelled | TeamJobState::Failed)
            ) {
                item.integration_job = None;
                ended.push((item.job.clone(), state != Some(TeamJobState::Failed)));
            }
        }
        for (job, is_told) in ended {
            self.keep(integration, &[&job]).await;
            if is_told {
                let title = self.title_of(&job);
                self.tell_lead(
                    Some(&job),
                    &news::integration_task_ended(&title, &integration.branch),
                )
                .await;
            }
        }
    }

    fn title_of(&self, job: &str) -> String {
        self.board()
            .get(job)
            .map(|entry| entry.job.title.clone())
            .unwrap_or_default()
    }

    /// Merges queued item `job` into the branch's head.
    async fn merge_item(
        self: &Arc<Self>,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
        account: InstanceId,
        job: &str,
    ) -> Step {
        let Some(head) = integration.head.clone() else {
            return Step::Halted;
        };
        let Some(commit) = item_of(integration, job).map(|item| item.commit.clone()) else {
            return Step::Done;
        };
        integration.state = TeamIntegrationState::Merging;
        set_item(integration, job, |item| {
            item.state = TeamMergeState::Merging
        });
        self.keep(integration, &[job]).await;
        match repo.commit_of(&commit).await {
            Ok(Some(_)) => {}
            Ok(None) => {
                let why = format!(
                    "its commit {} is no longer in the repository",
                    short(&commit)
                );
                self.fail_item(integration, job, &why).await;
                return Step::Done;
            }
            Err(problem) => return self.halt(integration, job, &problem).await,
        }
        match repo.is_ancestor(&commit, &head).await {
            Ok(true) => {
                self.merged(integration, job, &head).await;
                return Step::Done;
            }
            Ok(false) => {}
            Err(problem) => return self.halt(integration, job, &problem).await,
        }
        let tree = match repo.merge_tree(&head, &commit).await {
            Ok(Merged::Clean(tree)) => tree,
            Ok(Merged::Conflict(Listed { files, .. })) => {
                let stopped = Stopped {
                    cause: TeamIntegrateCause::Conflict,
                    files,
                    results: Vec::new(),
                };
                self.stop_item(integration, repo, job, stopped).await;
                return Step::Done;
            }
            Err(problem) => return self.halt(integration, job, &problem).await,
        };
        let (subject, body) = self.message(integration, job, &commit);
        let made = match repo
            .commit_tree(&tree, &head, &commit, &subject, &body)
            .await
        {
            Ok(made) => made,
            Err(problem) => return self.halt(integration, job, &problem).await,
        };
        self.land_on_branch(integration, repo, account, job, &head, &made)
            .await
    }

    /// Item `job`'s stopped merge, done again with integration task `handed`'s branch: a
    /// fast-forward when it holds the branch's head, a merge otherwise (the work branch moved
    /// it meanwhile); a new conflict hands out the next round.
    async fn fast_forward(
        self: &Arc<Self>,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
        account: InstanceId,
        job: &str,
        handed: &str,
    ) -> Step {
        let Some(head) = integration.head.clone() else {
            return Step::Halted;
        };
        let Some(item) = item_of(integration, job).cloned() else {
            return Step::Done;
        };
        let branch = self
            .board()
            .get(handed)
            .map(|entry| entry.job.branch.clone())
            .unwrap_or_default();
        let tip = match repo.branch_commit(&branch).await {
            Ok(Some(tip)) => tip,
            Ok(None) => {
                set_item(integration, job, |item| item.integration_job = None);
                self.keep(integration, &[job]).await;
                let title = self.title_of(job);
                self.tell_lead(
                    Some(job),
                    &news::integration_task_ended(&title, &integration.branch),
                )
                .await;
                return Step::Done;
            }
            Err(problem) => return self.halt_quietly(integration, &problem).await,
        };
        match repo.is_ancestor(&item.commit, &tip).await {
            Ok(true) => {}
            Ok(false) => {
                // Accepted without the work it was to bring in: the next round.
                let stopped = Stopped {
                    cause: TeamIntegrateCause::Conflict,
                    files: item.conflict_files.clone(),
                    results: Vec::new(),
                };
                self.stop_item(integration, repo, job, stopped).await;
                return Step::Done;
            }
            Err(problem) => return self.halt_quietly(integration, &problem).await,
        }
        // The item stays stopped (conflict or failed check) until the branch has it: whatever
        // goes wrong meanwhile leaves it as it truly is.
        integration.state = TeamIntegrationState::Merging;
        self.keep(integration, &[]).await;
        let candidate = match repo.is_ancestor(&head, &tip).await {
            Ok(true) => tip,
            Ok(false) => match repo.merge_tree(&head, &tip).await {
                Ok(Merged::Clean(tree)) => {
                    let (subject, body) = self.message(integration, handed, &tip);
                    match repo.commit_tree(&tree, &head, &tip, &subject, &body).await {
                        Ok(made) => made,
                        Err(problem) => return self.halt(integration, job, &problem).await,
                    }
                }
                Ok(Merged::Conflict(Listed { files, .. })) => {
                    let stopped = Stopped {
                        cause: TeamIntegrateCause::Conflict,
                        files,
                        results: Vec::new(),
                    };
                    self.stop_item(integration, repo, job, stopped).await;
                    return Step::Done;
                }
                Err(problem) => return self.halt(integration, job, &problem).await,
            },
            Err(problem) => return self.halt(integration, job, &problem).await,
        };
        self.land_on_branch(integration, repo, account, job, &head, &candidate)
            .await
    }

    /// Runs the merge checks on `candidate` when the project has some, then moves the branch
    /// from `head` to it.
    async fn land_on_branch(
        self: &Arc<Self>,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
        account: InstanceId,
        job: &str,
        head: &str,
        candidate: &str,
    ) -> Step {
        if self.has_checks(integration, TeamCheckWhen::Merge).await {
            integration.state = TeamIntegrationState::Checking;
            set_item(integration, job, |item| {
                if !item.state.is_blocking() {
                    item.state = TeamMergeState::Checking;
                }
            });
            self.keep(integration, &[job]).await;
        }
        let Some(Checked {
            check, is_passed, ..
        }) = self
            .check_at(
                integration,
                repo,
                account,
                TeamCheckWhen::Merge,
                candidate,
                Some(job),
            )
            .await
        else {
            set_item(integration, job, |item| item.state = back_state(item));
            integration.state = TeamIntegrationState::Idle;
            self.keep(integration, &[job]).await;
            return Step::Halted;
        };
        if !check.results.is_empty() {
            integration.last_check = Some(check.clone());
        }
        if !is_passed {
            let stopped = Stopped {
                cause: TeamIntegrateCause::CheckFailed,
                files: Vec::new(),
                results: check.results,
            };
            self.stop_item(integration, repo, job, stopped).await;
            return Step::Done;
        }
        let branch = integration.branch.clone();
        let reflog = format!("Claude Manager: merge {}", self.branch_of(job));
        match repo.move_branch(&branch, candidate, head, &reflog).await {
            Ok(true) => {
                self.merged(integration, job, candidate).await;
                Step::Done
            }
            Ok(false) => {
                tracing::info!(job, "the integration branch moved meanwhile; merging again");
                set_item(integration, job, |item| item.state = back_state(item));
                self.keep(integration, &[job]).await;
                Step::Raced
            }
            Err(problem) => self.halt(integration, job, &problem).await,
        }
    }

    fn branch_of(&self, job: &str) -> String {
        self.board()
            .get(job)
            .map(|entry| entry.job.branch.clone())
            .unwrap_or_default()
    }

    /// The merge commit's message: the task's title, never its number.
    fn message(&self, integration: &TeamIntegration, job: &str, commit: &str) -> (String, String) {
        let title = stream::clean(&self.title_of(job), MAX_SUBJECT_CHARS);
        let subject = stream::clean(&format!("Merge \"{title}\""), MAX_SUBJECT_CHARS);
        let body = format!(
            "Claude Manager merged {} ({}) into {}.",
            self.branch_of(job),
            short(commit),
            integration.branch
        );
        (subject, body)
    }

    /// Item `job` is on the branch at `at`, which is now its head.
    async fn merged(&self, integration: &mut TeamIntegration, job: &str, at: &str) {
        integration.head = Some(at.to_owned());
        set_item(integration, job, |item| {
            item.state = TeamMergeState::Merged;
            item.merge_commit = Some(at.to_owned());
            item.conflict_files.clear();
            item.note = None;
        });
        integration.state = TeamIntegrationState::Idle;
        self.keep(integration, &[job]).await;
        if let Some(item) = item_of(integration, job).cloned() {
            self.tell_merge(integration, &item).await;
        }
        self.note_merge(job, None).await;
        tracing::info!(
            job,
            goal = integration.goal,
            "merged a task into its goal's integration branch"
        );
        // Tasks that depend on it may start now.
        self.kick();
    }

    /// Git failed for a reason other than a conflict: the item waits for the next pass, and the
    /// branch says why.
    async fn halt(&self, integration: &mut TeamIntegration, job: &str, problem: &str) -> Step {
        tracing::warn!(job, problem, "merging a task stopped on git");
        set_item(integration, job, |item| item.state = back_state(item));
        integration.state = TeamIntegrationState::Idle;
        integration.problem = Some(TeamIntegrationProblem::GitFailed);
        integration.note = Some(record::note(problem));
        self.keep(integration, &[job]).await;
        Step::Halted
    }

    async fn halt_quietly(&self, integration: &mut TeamIntegration, problem: &str) -> Step {
        self.set_problem(
            integration,
            TeamIntegrationProblem::GitFailed,
            Some(record::note(problem)),
        )
        .await;
        Step::Halted
    }

    /// Item `job` cannot be merged as it is: it waits for `teams.retryMerge`.
    async fn fail_item(&self, integration: &mut TeamIntegration, job: &str, why: &str) {
        set_item(integration, job, |item| {
            item.state = TeamMergeState::Failed;
            item.note = Some(record::note(why));
        });
        self.keep(integration, &[job]).await;
        if let Some(item) = item_of(integration, job).cloned() {
            self.tell_merge(integration, &item).await;
        }
        let title = self.title_of(job);
        self.tell_lead(
            Some(job),
            &news::not_merged(&title, &integration.branch, why),
        )
        .await;
    }

    /// Merging item `job` stopped: its next integration task resolves it, unless it had them
    /// all; the queue waits meanwhile.
    async fn stop_item(
        self: &Arc<Self>,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
        job: &str,
        stopped: Stopped,
    ) {
        let rounds = item_of(integration, job).map_or(0, |item| item.rounds);
        if rounds >= MAX_INTEGRATION_ROUNDS {
            set_item(integration, job, |item| {
                item.state = TeamMergeState::Failed;
                item.integration_job = None;
                item.note = Some(record::note(&format!(
                    "{MAX_INTEGRATION_ROUNDS} integration tasks did not get it merged"
                )));
            });
            self.keep(integration, &[job]).await;
            if let Some(item) = item_of(integration, job).cloned() {
                self.tell_merge(integration, &item).await;
            }
            let title = self.title_of(job);
            self.tell_lead(
                Some(job),
                &news::rounds_ran_out(&title, &integration.branch, rounds),
            )
            .await;
            return;
        }
        let state = match stopped.cause {
            TeamIntegrateCause::Conflict => TeamMergeState::Conflict,
            TeamIntegrateCause::CheckFailed => TeamMergeState::CheckFailed,
        };
        set_item(integration, job, |item| {
            item.state = state;
            item.conflict_files.clone_from(&stopped.files);
            item.integration_job = None;
        });
        integration.state = TeamIntegrationState::Conflict;
        self.keep(integration, &[job]).await;
        let check = stopped
            .results
            .iter()
            .find(|result| record::is_failure(result))
            .map(|result| stream::clean(&result.id, 40));
        let handed = self
            .hand_out_integration(integration, repo, job, &stopped)
            .await;
        self.note_merge(
            job,
            Some(Note::MergeConflict {
                files: stopped.files.clone(),
                check,
                integration: handed.as_ref().ok().map(|handed| handed.title.clone()),
            }),
        )
        .await;
        match handed {
            Ok(handed) => {
                tracing::info!(
                    job,
                    integration_job = handed.id,
                    "handed out an integration task"
                );
                set_item(integration, job, |item| {
                    item.integration_job = Some(handed.id.clone());
                    item.rounds = item.rounds.saturating_add(1);
                });
                self.keep(integration, &[job]).await;
            }
            Err(problem) => {
                tracing::warn!(job, problem, "could not hand out an integration task");
                let what = match stopped.cause {
                    TeamIntegrateCause::Conflict => {
                        format!("a conflict in {}", news::files(&stopped.files))
                    }
                    TeamIntegrateCause::CheckFailed => "a merge check failed".to_owned(),
                };
                let title = self.title_of(job);
                self.tell_lead(
                    Some(job),
                    &news::not_handed_out(&title, &integration.branch, &what, &problem),
                )
                .await;
            }
        }
        if let Some(item) = item_of(integration, job).cloned() {
            self.tell_merge(integration, &item).await;
        }
    }
}

/// Where an item goes back to when its merge did not finish: the queue, or, while an
/// integration task resolves it, stopped as it was (conflict or failed check).
fn back_state(item: &cm_proto::TeamMergeItem) -> TeamMergeState {
    if item.state.is_blocking() {
        item.state
    } else {
        TeamMergeState::Queued
    }
}

fn item_of<'a>(integration: &'a TeamIntegration, job: &str) -> Option<&'a cm_proto::TeamMergeItem> {
    integration.items.iter().find(|item| item.job == job)
}

/// Changes item `job`, and when it changed.
fn set_item(
    integration: &mut TeamIntegration,
    job: &str,
    edit: impl FnOnce(&mut cm_proto::TeamMergeItem),
) {
    if let Some(item) = integration.items.iter_mut().find(|item| item.job == job) {
        edit(item);
        item.at = Timestamp::now();
    }
}
