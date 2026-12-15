//! Variants of one fan-out (`docs/crew.md`): what the lead hears as they settle and as one is
//! merged. Tasks that wait for a variant wait for the one that is merged.

use std::sync::Arc;

use cm_proto::{ApiError, CrewClosedHow, CrewTaskState};

use crate::crew::board::Task;
use crate::crew::news::News;
use crate::crew::{Crew, State};

/// Where a group's task ids are kept, in the order of their index.
pub(super) fn group_key(group: &str) -> String {
    format!("variants:{group}")
}

fn told_key(group: &str) -> String {
    format!("variants-told:{group}")
}

/// Said of a group once one of its variants is merged; nothing is said of it again.
const MERGED: &str = "merged";

/// What the lead is to hear of a group now.
#[derive(Debug, PartialEq, Eq)]
struct Settled {
    /// The latest time a variant settled, in milliseconds, so a new round is heard of again;
    /// none once one is merged.
    at: Option<i64>,
    tasks: Vec<String>,
}

impl Crew {
    /// A task of a variant group changed state. Called on every transition of one, from inside
    /// async chains: work that goes on is spawned.
    pub(in crate::crew) fn variant_changed(&self, task: &str) {
        let Some(crew) = self.arc() else { return };
        let task = task.to_owned();
        let spawner = Arc::clone(&crew);
        spawner.spawn(async move {
            crew.settle_variants(&task).await;
        });
    }

    async fn settle_variants(&self, id: &str) {
        let Ok(variants) = self.variants_of(id).await else {
            return;
        };
        let Some(first) = variants.first() else {
            return;
        };
        let Some(variant) = &first.variant else {
            return;
        };
        let (group, goal, title) = (
            variant.group.clone(),
            first.goal.clone(),
            first.title.clone(),
        );
        self.move_dependents(&variants).await;
        let Some(settled) = settled(&variants) else {
            return;
        };
        if self.is_news(&group, settled.at).await {
            let news = News::Variants {
                title,
                tasks: settled.tasks,
                is_merged: settled.at.is_none(),
            };
            self.tell(&goal, news, true).await;
        }
    }

    /// Every task of the group `id` is a variant of, in the order of their index.
    async fn variants_of(&self, id: &str) -> Result<Vec<Task>, ApiError> {
        let Some(variant) = self.stored_task(id).await?.variant else {
            return Ok(Vec::new());
        };
        let key = group_key(&variant.group);
        let listed = self.store.call(move |store| store.crew_mark(&key)).await?;
        let mut variants = Vec::new();
        for id in listed.unwrap_or_default().split(',') {
            if let Ok(task) = self.stored_task(id).await {
                variants.push(task);
            }
        }
        Ok(variants)
    }

    /// The task as the state holds it, else as it was closed.
    async fn stored_task(&self, id: &str) -> Result<Task, ApiError> {
        let found = self.state().tasks.get(id).cloned();
        match found {
            Some(task) => Ok(task),
            None => self.closed_task(id).await,
        }
    }

    /// As [`Self::move_dependents`], from what is at hand as the variant `id` closes: at once,
    /// so that nobody finds a task waiting for one thrown away. The ids of those moved, to keep.
    pub(super) fn pass_on_dependents(&self, id: &str) -> Vec<String> {
        let mut state = self.state();
        let Some(group) = state.tasks.get(id).and_then(group_of) else {
            return Vec::new();
        };
        let mut variants: Vec<Task> = state
            .tasks
            .values()
            .filter(|task| group_of(task) == Some(group))
            .cloned()
            .collect();
        variants.sort_by_key(|task| task.variant.as_ref().map(|variant| variant.index));
        match moves(&variants) {
            Some((from, to)) => redirect(&mut state, &from, &to),
            None => Vec::new(),
        }
    }

    /// `start` answered with one variant only, so whoever waits for one waits for the merged one,
    /// and none waits for one that was thrown away.
    async fn move_dependents(&self, variants: &[Task]) {
        let Some((from, to)) = moves(variants) else {
            return;
        };
        let waiting = redirect(&mut self.state(), &from, &to);
        if waiting.is_empty() {
            return;
        }
        if let Err(error) = self.recall_closed().await {
            tracing::warn!(code = %error.code, "could not read how a variant was closed");
        }
        for id in waiting {
            self.keep(&id).await;
        }
        self.kick();
    }

    /// Keeps that the lead hears of the group, unless it has heard as much.
    async fn is_news(&self, group: &str, at: Option<i64>) -> bool {
        let key = told_key(group);
        let kept = self
            .store
            .call(move |store| {
                let before = store.crew_mark(&key)?;
                let is_news = match (before.as_deref(), at) {
                    (Some(MERGED), _) => false,
                    (_, None) => true,
                    (before, Some(at)) => before
                        .and_then(|before| before.parse::<i64>().ok())
                        .is_none_or(|before| at > before),
                };
                if is_news {
                    let now = at.map_or_else(|| MERGED.to_owned(), |at| at.to_string());
                    store.set_crew_mark(&key, &now)?;
                }
                Ok(is_news)
            })
            .await;
        kept.unwrap_or(false)
    }
}

fn group_of(task: &Task) -> Option<&str> {
    task.variant.as_ref().map(|variant| variant.group.as_str())
}

/// Has those that wait for one of `from` wait for `to` instead; their ids.
fn redirect(state: &mut State, from: &[String], to: &str) -> Vec<String> {
    state
        .tasks
        .values_mut()
        .filter(|task| task.depends_on.iter().any(|id| from.contains(id)))
        .map(|task| {
            let mut kept: Vec<String> = Vec::with_capacity(task.depends_on.len());
            for id in &task.depends_on {
                let id = if from.contains(id) { to } else { id.as_str() };
                if !kept.iter().any(|other| other == id) && id != task.id {
                    kept.push(id.to_owned());
                }
            }
            task.depends_on = kept;
            task.id.clone()
        })
        .collect()
}

fn how(task: &Task) -> Option<CrewClosedHow> {
    task.closed
        .as_ref()
        .filter(|_| task.state == CrewTaskState::Closed)
        .map(|closed| closed.how)
}

/// The variants others waiting should no longer name, and the one they should: the merged one,
/// or while none is, the first one left for those thrown away.
fn moves(variants: &[Task]) -> Option<(Vec<String>, String)> {
    let merged = variants
        .iter()
        .find(|task| how(task) == Some(CrewClosedHow::Merged));
    let (from, to): (Vec<&Task>, &Task) = match merged {
        Some(merged) => (
            variants
                .iter()
                .filter(|task| task.id != merged.id)
                .collect(),
            merged,
        ),
        None => (
            variants
                .iter()
                .filter(|task| how(task) == Some(CrewClosedHow::Discarded))
                .collect(),
            variants
                .iter()
                .find(|task| task.state != CrewTaskState::Closed)?,
        ),
    };
    let from: Vec<String> = from.into_iter().map(|task| task.id.clone()).collect();
    (!from.is_empty()).then(|| (from, to.id.clone()))
}

/// Once every variant is done, stopped or closed: to compare them while none is merged and one
/// is done; to close those left open once one is.
fn settled(variants: &[Task]) -> Option<Settled> {
    let is_over = |task: &Task| {
        matches!(
            task.state,
            CrewTaskState::Done | CrewTaskState::Stopped | CrewTaskState::Closed
        )
    };
    if !variants.iter().all(is_over) {
        return None;
    }
    let open: Vec<&Task> = variants
        .iter()
        .filter(|task| task.state != CrewTaskState::Closed)
        .collect();
    let ids = |tasks: &[&Task]| tasks.iter().map(|task| task.id.clone()).collect();
    if variants
        .iter()
        .any(|task| how(task) == Some(CrewClosedHow::Merged))
    {
        return (!open.is_empty()).then(|| Settled {
            at: None,
            tasks: ids(&open),
        });
    }
    if !open.iter().any(|task| task.state == CrewTaskState::Done) {
        return None;
    }
    let at = open
        .iter()
        .map(|task| task.settled_at.unwrap_or(task.since).as_millisecond())
        .max();
    let left: Vec<&Task> = variants
        .iter()
        .filter(|task| how(task) != Some(CrewClosedHow::Discarded))
        .collect();
    Some(Settled {
        at,
        tasks: ids(&left),
    })
}

#[cfg(test)]
mod tests {
    use cm_proto::{CrewClosed, TeamActor};
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::crew::board::record::tests::task;

    fn variant(id: &str, state: CrewTaskState, settled: i64) -> Task {
        let mut task = task(id);
        task.state = state;
        task.settled_at = Some(Timestamp::from_second(settled).unwrap());
        task
    }

    fn closed(id: &str, how: CrewClosedHow) -> Task {
        let mut task = variant(id, CrewTaskState::Closed, 1);
        task.closed = Some(CrewClosed {
            how,
            commit: None,
            by: TeamActor::Lead,
            at: Timestamp::UNIX_EPOCH,
            keeps_worktree: false,
            landed_at: None,
            plugin: None,
        });
        task
    }

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn the_lead_compares_once_all_are_settled() {
        let working = [
            variant("taaaa1", CrewTaskState::Done, 10),
            variant("taaaa2", CrewTaskState::Working, 0),
        ];
        assert_eq!(settled(&working), None);
        let done = [
            variant("taaaa1", CrewTaskState::Done, 10),
            variant("taaaa2", CrewTaskState::Stopped, 20),
        ];
        assert_eq!(
            settled(&done),
            Some(Settled {
                at: Some(20_000),
                tasks: ids(&["taaaa1", "taaaa2"]),
            })
        );
        let stopped = [
            variant("taaaa1", CrewTaskState::Stopped, 10),
            variant("taaaa2", CrewTaskState::Stopped, 20),
        ];
        assert_eq!(settled(&stopped), None);
        assert_eq!(moves(&done), None);
    }

    #[test]
    fn a_merged_one_leaves_the_others_to_close_and_takes_their_dependents() {
        let merged = [
            variant("taaaa1", CrewTaskState::Done, 10),
            closed("taaaa2", CrewClosedHow::Merged),
        ];
        assert_eq!(
            settled(&merged),
            Some(Settled {
                at: None,
                tasks: ids(&["taaaa1"]),
            })
        );
        assert_eq!(moves(&merged), Some((ids(&["taaaa1"]), "taaaa2".into())));
        let all = [
            closed("taaaa1", CrewClosedHow::Kept),
            closed("taaaa2", CrewClosedHow::Merged),
        ];
        assert_eq!(settled(&all), None);
    }

    #[test]
    fn dependents_move_off_a_variant_thrown_away() {
        let thrown = [
            closed("taaaa1", CrewClosedHow::Discarded),
            variant("taaaa2", CrewTaskState::Working, 0),
        ];
        assert_eq!(moves(&thrown), Some((ids(&["taaaa1"]), "taaaa2".into())));
    }
}
