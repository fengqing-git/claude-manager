//! What an integration branch keeps and tells: the store's rows are the truth, each task shows
//! its merge item (`place.merge`), and clients hear the whole branch (`teams.integration`) and
//! the task (`team.job`) at every change. Also the queue's rules that need no git: which item
//! goes next and when the final checks are due.

use std::collections::HashMap;

use cm_proto::{
    MAX_CHECK_RESULT_OUTPUT_BYTES, MAX_MERGE_NOTE_CHARS, TeamActivityWhat, TeamCheckResult,
    TeamCheckWhen, TeamHistoryEntry, TeamIntegration, TeamIntegrationState, TeamJobState,
    TeamMergeItem, TeamMergeRecord, TeamMergeState, TeamNotificationKind,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::note::Note;
use super::super::roles::activity::Line;
use super::super::stream;
use super::Key;
use crate::teams::integration::{announce, integration_view, stored_integration, stored_item};

/// Most check results an integration keeps (a project lists at most 16).
const MAX_RESULTS: usize = 16;

impl Team {
    /// The integration branch of `key` with its queue, as the store keeps it.
    pub(super) async fn read_integration(
        &self,
        key: &Key,
    ) -> Result<Option<TeamIntegration>, String> {
        let (goal, repository) = (key.goal.clone(), key.repository.clone());
        let read = self
            .store
            .call(move |store| {
                let Some(record) = store.team_integration(&goal, &repository)? else {
                    return Ok(None);
                };
                let items = store.team_merge_items(&goal, &repository)?;
                Ok(Some((record, items)))
            })
            .await
            .map_err(|error| {
                tracing::warn!(goal = key.goal, code = %error.code, "could not read an integration branch");
                "Claude Manager could not read the integration branch".to_owned()
            })?;
        Ok(read.and_then(|(record, items)| integration_view(record, items)))
    }

    /// Keeps `integration` and the items of `changed`, shows those items on their tasks, and
    /// tells every client; false when the store refused (logged: the next pass reads it again).
    pub(super) async fn keep(&self, integration: &mut TeamIntegration, changed: &[&str]) -> bool {
        integration.updated_at = Timestamp::now();
        sort(&mut integration.items);
        let record = stored_integration(integration);
        let items: Vec<_> = integration
            .items
            .iter()
            .filter(|item| changed.contains(&item.job.as_str()))
            .map(|item| stored_item(&integration.goal, &integration.repository, item))
            .collect();
        let kept = self
            .store
            .call(move |store| {
                store.save_team_integration(&record)?;
                for item in &items {
                    store.save_team_merge_item(item)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = &kept {
            tracing::warn!(goal = integration.goal, code = %error.code, "could not keep an integration branch");
        }
        for item in integration
            .items
            .iter()
            .filter(|item| changed.contains(&item.job.as_str()))
        {
            self.show_item(&item.job, Some(item.clone()));
        }
        announce(&self.events, integration.clone());
        kept.is_ok()
    }

    /// Takes `job` out of the queue: its row, and what its task shows.
    pub(super) async fn drop_item(&self, integration: &mut TeamIntegration, job: &str) {
        integration.items.retain(|item| item.job != job);
        let id = job.to_owned();
        let dropped = self
            .store
            .call(move |store| store.delete_team_merge_item(&id))
            .await;
        if let Err(error) = dropped {
            tracing::warn!(job, code = %error.code, "could not take a task out of its merge queue");
        }
        self.show_item(job, None);
        announce(&self.events, integration.clone());
    }

    /// Task `job` shows the merge item the store keeps for it again (none when there is none):
    /// what was shown while it was being queued no longer stands.
    pub(super) async fn show_kept_item(&self, job: &str) {
        let id = job.to_owned();
        let kept = self
            .store
            .call(move |store| store.team_merge_item(&id))
            .await
            .ok()
            .flatten()
            .and_then(crate::teams::integration::item_view);
        self.show_item(job, kept);
    }

    /// What task `job` shows of its merge; clients hear of it.
    pub(super) fn show_item(&self, job: &str, item: Option<TeamMergeItem>) {
        let shown = {
            let mut board = self.board();
            let Some(entry) = board.get_mut(job) else {
                return;
            };
            match entry.job.place.as_mut() {
                Some(place) if place.flow.merge != item => place.flow.merge = item,
                _ => return,
            }
            self.view(entry)
        };
        // Not a change of the task itself: its time stays.
        self.publish(shown);
    }

    /// What task `job` says of its merge: why it stopped (`Some`), or nothing more once it is
    /// merged (`None` clears only that note).
    pub(super) async fn note_merge(&self, job: &str, note: Option<Note>) {
        let differs = self.board().get(job).is_some_and(|entry| match &note {
            Some(_) => entry.note != note,
            None => matches!(entry.note, Some(Note::MergeConflict { .. })),
        });
        if differs {
            self.change(job, true, |entry| entry.note = note).await;
        }
    }

    /// The task's history and the team's feed say what merging it did.
    pub(super) async fn tell_merge(&self, integration: &TeamIntegration, item: &TeamMergeItem) {
        let record = TeamMergeRecord {
            outcome: item.state,
            branch: integration.branch.clone(),
            commit: item.commit.clone(),
            merge_commit: item.merge_commit.clone(),
            conflict_files: item.conflict_files.clone(),
            integration_job: item.integration_job.clone(),
            note: item.note.clone(),
            at: item.at,
        };
        self.add_history(&item.job, TeamHistoryEntry::Merge(record))
            .await;
        let what = match item.state {
            TeamMergeState::Merged => TeamActivityWhat::Merged {
                branch: integration.branch.clone(),
            },
            TeamMergeState::Conflict => TeamActivityWhat::MergeStopped {
                cause: cm_proto::TeamIntegrateCause::Conflict,
                files: u32::try_from(item.conflict_files.len()).unwrap_or(u32::MAX),
            },
            TeamMergeState::CheckFailed => TeamActivityWhat::MergeStopped {
                cause: cm_proto::TeamIntegrateCause::CheckFailed,
                files: 0,
            },
            _ => return,
        };
        self.add_job_activity(&item.job, what).await;
    }

    /// A line of the team's feed about the goal itself.
    pub(super) async fn tell_goal(&self, integration: &TeamIntegration, what: TeamActivityWhat) {
        self.add_activity(
            &integration.team,
            Line {
                role: None,
                job: None,
                goal: Some(integration.goal.clone()),
                worker: None,
                what,
            },
        )
        .await;
    }

    /// News of the integration branch for the goal's 監工, kept with task `about` (whose
    /// conversation is the goal's). Nothing without such a task.
    pub(super) async fn tell_lead(&self, about: Option<&str>, text: &str) {
        match about {
            Some(job) => {
                self.notify(job, TeamNotificationKind::Integration, text)
                    .await;
            }
            None => tracing::info!("integration news with no task to keep it with"),
        }
    }

    /// What the board says of the tasks the queue of `integration` looks at.
    pub(super) fn facts(&self, integration: &TeamIntegration) -> Facts {
        let board = self.board();
        let mut facts = Facts::default();
        for item in &integration.items {
            for job in std::iter::once(&item.job).chain(&item.integration_job) {
                if let Some(entry) = board.get(job) {
                    facts.states.insert(job.clone(), entry.job.state);
                    facts
                        .depends
                        .insert(job.clone(), entry.job.depends_on.clone());
                }
            }
        }
        // Accepted and shown as queued, but not in the queue yet: it is on its way in, so the
        // goal is not done (the final checks wait for it).
        let is_arriving = |entry: &super::super::board::Entry| {
            entry.job.state == TeamJobState::Done
                && entry
                    .job
                    .place
                    .as_ref()
                    .and_then(|place| place.flow.merge.as_ref())
                    .is_some_and(|merge| merge.state.is_pending())
                && !integration
                    .items
                    .iter()
                    .any(|item| item.job == entry.job.id)
        };
        facts.is_open =
            board.entries().any(|entry| {
                entry.job.folder == integration.repository
                    && entry.job.place.as_ref().is_some_and(|place| {
                        place.goal.as_deref() == Some(integration.goal.as_str())
                    })
                    && (!super::super::board::is_finished(entry.job.state) || is_arriving(entry))
            });
        facts
    }
}

/// The board's view of the queue's tasks at one moment.
#[derive(Debug, Default)]
pub(super) struct Facts {
    /// The state of each item's task and of its integration task, when on the board.
    pub(super) states: HashMap<String, TeamJobState>,
    pub(super) depends: HashMap<String, Vec<String>>,
    /// The goal has a task in the repository that has not finished, or that was accepted and
    /// is not in the queue yet.
    pub(super) is_open: bool,
}

/// What the queue does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Work {
    /// The accepted integration task `job` resolves the stopped `item`.
    FastForward {
        item: String,
        job: String,
    },
    Merge(String),
    Final,
}

/// Queue order: accepted first, then by task id.
pub(super) fn sort(items: &mut [TeamMergeItem]) {
    items.sort_by(|a, b| (a.queued_at, &a.job).cmp(&(b.queued_at, &b.job)));
}

/// What the queue does next, without git: an accepted integration task first; nothing more
/// while an item is stopped; then the oldest queued item whose dependencies of this branch
/// are merged; then the final checks once they are due.
pub(super) fn next_work(integration: &TeamIntegration, facts: &Facts) -> Option<Work> {
    let blocking: Vec<&TeamMergeItem> = integration
        .items
        .iter()
        .filter(|item| item.state.is_blocking())
        .collect();
    if !blocking.is_empty() {
        return blocking.into_iter().find_map(|item| {
            let job = item.integration_job.as_ref()?;
            (facts.states.get(job) == Some(&TeamJobState::Done)).then(|| Work::FastForward {
                item: item.job.clone(),
                job: job.clone(),
            })
        });
    }
    let unmerged = |job: &str| {
        integration
            .items
            .iter()
            .any(|item| item.job == job && item.state != TeamMergeState::Merged)
    };
    let next = integration.items.iter().find(|item| {
        item.state == TeamMergeState::Queued
            && facts
                .depends
                .get(&item.job)
                .is_none_or(|depends| !depends.iter().any(|job| unmerged(job)))
    });
    if let Some(item) = next {
        return Some(Work::Merge(item.job.clone()));
    }
    is_final_due(integration, facts.is_open).then_some(Work::Final)
}

/// Every item merged (at least one), nothing of the goal open in the repository, and no
/// final checks yet at `head`; only from `idle` (a branch landed, passed or failed waits for
/// a new merge).
pub(super) fn is_final_due(integration: &TeamIntegration, is_open: bool) -> bool {
    let Some(head) = &integration.head else {
        return false;
    };
    integration.state == TeamIntegrationState::Idle
        && !is_open
        && !integration.items.is_empty()
        && integration
            .items
            .iter()
            .all(|item| item.state == TeamMergeState::Merged)
        && !integration
            .last_check
            .as_ref()
            .is_some_and(|check| check.when == TeamCheckWhen::Final && &check.commit == head)
}

/// A check that holds the work back: it failed or ran out of time. One that did not run (a
/// platform this site cannot serve, the daemon stopping) is not, as for a task's checks.
pub(super) fn is_failure(result: &TeamCheckResult) -> bool {
    matches!(
        result.outcome,
        cm_proto::TeamCheckOutcome::Failed | cm_proto::TeamCheckOutcome::TimedOut
    )
}

/// Text the store keeps as a note: one line, at most [`MAX_MERGE_NOTE_CHARS`].
pub(super) fn note(text: &str) -> String {
    stream::clean(text, MAX_MERGE_NOTE_CHARS)
}

/// The end of each output, and no more results than a project has checks.
pub(super) fn bounded(mut results: Vec<TeamCheckResult>) -> Vec<TeamCheckResult> {
    results.truncate(MAX_RESULTS);
    for result in &mut results {
        result.output = tail(&result.output, MAX_CHECK_RESULT_OUTPUT_BYTES);
    }
    results
}

/// The last `max` bytes of `text`, from a character's start.
pub(super) fn tail(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

/// `0123456789ab`: a commit as people read it.
pub(super) fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use cm_proto::{TeamCheckOutcome, TeamIntegrationCheck, integration_branch};
    use pretty_assertions::assert_eq;

    use super::*;

    fn item(job: &str, second: i64, state: TeamMergeState) -> TeamMergeItem {
        TeamMergeItem {
            job: job.into(),
            state,
            commit: "a".repeat(40),
            queued_at: Timestamp::from_second(second).unwrap(),
            at: Timestamp::from_second(second).unwrap(),
            conflict_files: Vec::new(),
            integration_job: None,
            rounds: 0,
            merge_commit: None,
            note: None,
        }
    }

    fn integration(items: Vec<TeamMergeItem>) -> TeamIntegration {
        TeamIntegration {
            team: "gaaaaa".into(),
            goal: "oaaaaa".into(),
            repository: "/repo".into(),
            branch: integration_branch("oaaaaa"),
            base: "b".repeat(40),
            head: Some("c".repeat(40)),
            work_branch: Some("main".into()),
            synced: None,
            worktree: None,
            state: TeamIntegrationState::Idle,
            problem: None,
            note: None,
            items,
            last_check: None,
            final_rounds: 0,
            landed: None,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    fn facts(depends: &[(&str, &[&str])], states: &[(&str, TeamJobState)]) -> Facts {
        Facts {
            states: states
                .iter()
                .map(|(job, state)| ((*job).to_owned(), *state))
                .collect(),
            depends: depends
                .iter()
                .map(|(job, on)| {
                    (
                        (*job).to_owned(),
                        on.iter().map(|on| (*on).to_owned()).collect(),
                    )
                })
                .collect(),
            is_open: false,
        }
    }

    #[test]
    fn the_first_accepted_goes_first_unless_it_waits_for_a_dependency() {
        let mut items = vec![
            item("t0003", 3, TeamMergeState::Queued),
            item("t0001", 1, TeamMergeState::Queued),
            item("t0002", 2, TeamMergeState::Queued),
        ];
        sort(&mut items);
        let queue = integration(items);
        assert_eq!(
            next_work(&queue, &facts(&[], &[])),
            Some(Work::Merge("t0001".into()))
        );
        // t0001 depends on t0003, accepted later: t0002 goes, then t0003, then t0001.
        let waits = facts(&[("t0001", &["t0003"])], &[]);
        assert_eq!(next_work(&queue, &waits), Some(Work::Merge("t0002".into())));
        let mut later = queue.clone();
        later.items[1].state = TeamMergeState::Merged;
        assert_eq!(next_work(&later, &waits), Some(Work::Merge("t0003".into())));
        later.items[2].state = TeamMergeState::Merged;
        assert_eq!(next_work(&later, &waits), Some(Work::Merge("t0001".into())));
        // A dependency outside the branch does not hold it.
        let outside = facts(&[("t0001", &["t9999"])], &[]);
        assert_eq!(
            next_work(&queue, &outside),
            Some(Work::Merge("t0001".into()))
        );
    }

    #[test]
    fn a_stopped_item_stops_the_queue_until_its_integration_task_is_accepted() {
        let mut stopped = item("t0001", 1, TeamMergeState::Conflict);
        stopped.integration_job = Some("t0009".into());
        let queue = integration(vec![stopped, item("t0002", 2, TeamMergeState::Queued)]);
        let working = facts(&[], &[("t0009", TeamJobState::Working)]);
        assert_eq!(next_work(&queue, &working), None);
        let accepted = facts(&[], &[("t0009", TeamJobState::Done)]);
        assert_eq!(
            next_work(&queue, &accepted),
            Some(Work::FastForward {
                item: "t0001".into(),
                job: "t0009".into()
            })
        );
        // A failed item does not stop the others, but holds the final checks.
        let mut failed = queue.clone();
        failed.items[0].state = TeamMergeState::Failed;
        assert_eq!(
            next_work(&failed, &working),
            Some(Work::Merge("t0002".into()))
        );
        failed.items[1].state = TeamMergeState::Merged;
        assert_eq!(next_work(&failed, &working), None);
    }

    #[test]
    fn the_final_checks_are_due_once_everything_is_merged_and_nothing_is_open() {
        let mut done = integration(vec![item("t0001", 1, TeamMergeState::Merged)]);
        assert!(is_final_due(&done, false));
        assert!(!is_final_due(&done, true), "a task of the goal is open");
        assert!(
            !is_final_due(&integration(Vec::new()), false),
            "nothing merged"
        );
        done.last_check = Some(TeamIntegrationCheck {
            when: TeamCheckWhen::Final,
            commit: "c".repeat(40),
            outcome: TeamCheckOutcome::Passed,
            results: Vec::new(),
            job: None,
            at: Timestamp::UNIX_EPOCH,
        });
        assert!(!is_final_due(&done, false), "checked at this head already");
        done.head = Some("d".repeat(40));
        assert!(is_final_due(&done, false), "the head moved since");
        done.state = TeamIntegrationState::Landed;
        assert!(!is_final_due(&done, false));
    }

    #[test]
    fn outputs_keep_their_end() {
        assert_eq!(tail("abcdef", 3), "def");
        assert_eq!(tail("ab", 3), "ab");
        assert_eq!(tail("aé", 1), "", "never half a character");
        let long = TeamCheckResult {
            id: "default".into(),
            outcome: TeamCheckOutcome::Failed,
            exit_code: Some(1),
            output: "x".repeat(10_000),
            started_at: Timestamp::UNIX_EPOCH,
            ended_at: Timestamp::UNIX_EPOCH,
        };
        let kept = bounded(vec![long; 20]);
        assert_eq!(kept.len(), MAX_RESULTS);
        assert_eq!(kept[0].output.len(), MAX_CHECK_RESULT_OUTPUT_BYTES);
        assert_eq!(short(&"a".repeat(40)), "aaaaaaaaaaaa");
    }
}
