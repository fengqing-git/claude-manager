//! Digests (`docs/crew.md`): what a task leaves for the conversation that takes it over, and
//! the day's page of a project (`crew.digest`).

mod day;
mod text;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::TeamChangedFile;
use jiff::Timestamp;

use super::Crew;
use super::board::Task;
use super::git::TaskGit;

#[derive(Default)]
pub(super) struct Digests {
    /// How many turns of each task ended: a digest composed for an earlier one is not kept.
    turns: Arc<Mutex<HashMap<String, u64>>>,
}

impl Crew {
    /// A turn of the task ended: keeps what a takeover needs, in the background.
    pub(super) fn save_turn(self: &Arc<Self>, task: &str) {
        let Some(found) = self.state().tasks.get(task).cloned() else {
            return;
        };
        let turns = Arc::clone(&self.digests.turns);
        let turn = {
            let mut turns = turns.lock().unwrap_or_else(PoisonError::into_inner);
            let turn = turns.entry(found.id.clone()).or_default();
            *turn += 1;
            *turn
        };
        let crew = Arc::clone(self);
        self.spawn(async move {
            let Some(body) = crew.compose_digest(&found).await else {
                return;
            };
            let (id, at) = (found.id.clone(), Timestamp::now());
            let saved = crew
                .store
                .call(move |store| {
                    let latest = turns.lock().unwrap_or_else(PoisonError::into_inner);
                    if latest.get(&id) != Some(&turn) {
                        return Ok(());
                    }
                    store.set_crew_task_digest(&id, &body, at)
                })
                .await;
            if let Err(error) = saved {
                tracing::warn!(task = found.id, code = %error.code, "could not keep a digest");
            }
        });
    }

    /// The digest a new conversation of the task starts from, instead of its latest report.
    pub(super) async fn takeover_text(&self, task: &str) -> Option<String> {
        let wanted = task.to_owned();
        let kept = self
            .store
            .call(move |store| store.crew_task_digest(&wanted))
            .await;
        kept.ok().flatten().map(|(body, _)| body)
    }

    /// What a takeover needs of the task as it stands now.
    pub(in crate::crew) async fn compose_digest(&self, task: &Task) -> Option<String> {
        let wanted = task.id.clone();
        let (history, report, recorded) = self
            .store
            .call(move |store| {
                let history = store.crew_history(&wanted)?;
                let report = store
                    .crew_task_texts(&wanted)?
                    .and_then(|(_, report)| report);
                Ok((history, report, store.crew_task_paths(&wanted)?))
            })
            .await
            .ok()?;
        let files = match self.changed_files(task).await {
            Some(files) => files,
            None => recorded
                .into_iter()
                .map(|path| TeamChangedFile {
                    path,
                    added: None,
                    removed: None,
                })
                .collect(),
        };
        text::digest(&text::Parts {
            last_words: task.live.last_words.as_deref(),
            report: report.as_deref(),
            last_step: task.live.last_tool.as_ref().map(|tool| tool.text.as_str()),
            files: &files,
            history: &history,
        })
    }

    /// The files its branch changed; none when git cannot say now.
    async fn changed_files(&self, task: &Task) -> Option<Vec<TeamChangedFile>> {
        if task.branch.is_none() || task.base.is_none() || task.is_read_only {
            return None;
        }
        let goal = self.goal_git(&task.goal).ok()?;
        self.repos.files(goal, TaskGit::of(task)).await.ok()
    }
}
