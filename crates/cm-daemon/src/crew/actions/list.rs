//! Lists of tasks and one task whole.

use cm_proto::{
    ApiError, CrewEvent, CrewEventKind, CrewSpeaker, CrewTask, CrewTaskDetail, CrewTaskPage,
    CrewTaskResult, CrewTaskState, CrewTasksQuery, MAX_CREW_TASK_PAGE,
};
use cm_store::{CrewResult, CrewTaskFilter};

use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::{from_json, from_word, word};
use crate::crew::directory::validate::invalid;
use crate::crew::git::{TaskGit, Urgency};

const DEFAULT_PAGE: u32 = 200;
const MAX_QUERY_CHARS: usize = 200;
const MAX_FILES: usize = 200;
const OPEN: [CrewTaskState; 5] = [
    CrewTaskState::Waiting,
    CrewTaskState::Working,
    CrewTaskState::Asking,
    CrewTaskState::Stopped,
    CrewTaskState::Done,
];

/// Which tasks to list.
#[derive(Debug, Clone, Default)]
pub(in crate::crew) struct Query {
    pub(in crate::crew) project: Option<String>,
    pub(in crate::crew) goal: Option<String>,
    pub(in crate::crew) states: Vec<CrewTaskState>,
    pub(in crate::crew) member: Option<String>,
    pub(in crate::crew) reference: Option<String>,
    pub(in crate::crew) text: Option<String>,
    pub(in crate::crew) after: Option<String>,
    pub(in crate::crew) limit: Option<u32>,
}

fn name(state: CrewTaskState) -> &'static str {
    match state {
        CrewTaskState::Waiting => "waiting",
        CrewTaskState::Working => "working",
        CrewTaskState::Asking => "asking",
        CrewTaskState::Stopped => "stopped",
        CrewTaskState::Done => "done",
        CrewTaskState::Closed => "closed",
    }
}

impl Crew {
    /// `crew.tasks`: open tasks, or with `closed` the closed ones only.
    pub(crate) async fn tasks(&self, query: CrewTasksQuery) -> Result<CrewTaskPage, ApiError> {
        if query.project.is_none() && query.goal.is_none() {
            return Err(invalid(
                "project",
                "missing",
                "name the project or the goal whose tasks to list",
            ));
        }
        let result = query.result.map(|result| match result {
            CrewTaskResult::Landed => CrewResult::Landed,
            CrewTaskResult::Unlanded => CrewResult::Unlanded,
            CrewTaskResult::Unmerged => CrewResult::Unmerged,
        });
        let query = Query {
            project: query.project,
            goal: query.goal,
            states: match (result, query.closed) {
                (Some(_), _) => Vec::new(),
                (None, true) => vec![CrewTaskState::Closed],
                (None, false) => OPEN.to_vec(),
            },
            member: query.member,
            reference: None,
            text: query.text,
            after: query.after,
            limit: query.limit,
        };
        self.list_of(query, result).await
    }

    pub(in crate::crew) async fn list(&self, query: Query) -> Result<CrewTaskPage, ApiError> {
        self.list_of(query, None).await
    }

    /// Like [`Self::list`], only those of `result` when it is given.
    async fn list_of(
        &self,
        query: Query,
        result: Option<CrewResult>,
    ) -> Result<CrewTaskPage, ApiError> {
        let before = query
            .after
            .as_deref()
            .map(|after| {
                after.parse::<i64>().map_err(|_| {
                    invalid("after", "invalid", "after is the next of the page before")
                })
            })
            .transpose()?;
        let text = query
            .text
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        if text
            .as_ref()
            .is_some_and(|text| text.chars().count() > MAX_QUERY_CHARS)
        {
            return Err(invalid(
                "text",
                "too_long",
                format!("at most {MAX_QUERY_CHARS} characters"),
            ));
        }
        let limit = query
            .limit
            .unwrap_or(DEFAULT_PAGE)
            .clamp(1, MAX_CREW_TASK_PAGE);
        let filter = CrewTaskFilter {
            project: query.project,
            goal: query.goal,
            states: query.states.into_iter().map(name).collect(),
            member: query.member,
            reference: query.reference,
            text,
            before,
            limit,
            result,
        };
        // What was just changed is written before it is read.
        let (records, total) = {
            let _saving = self.saving.lock().await;
            self.store
                .call(move |store| store.crew_task_page(&filter))
                .await?
        };
        let next = (records.len() == limit as usize)
            .then(|| records.last().map(|record| record.seq.to_string()))
            .flatten();
        let tasks = records
            .into_iter()
            .filter_map(|record| {
                self.open_view(&record.id)
                    .or_else(|| Task::from_record(record).map(|task| self.view_of(&task)))
            })
            .collect();
        Ok(CrewTaskPage { tasks, next, total })
    }

    /// One task whole, with what it changed as git says now.
    pub(crate) async fn task_detail(&self, id: &str) -> Result<CrewTaskDetail, ApiError> {
        let open = self.state().tasks.get(id).cloned();
        let task = match open {
            Some(task) => task,
            None => self.closed_task(id).await?,
        };
        let view = self.view_of(&task);
        let wanted = id.to_owned();
        let history = self
            .store
            .call(move |store| store.crew_history(&wanted))
            .await?;
        let (spec, report) = self.texts_of(&task).await?;
        let wanted = id.to_owned();
        let card = self
            .store
            .call(move |store| store.crew_task_card(&wanted))
            .await?;
        let kept_word = word(&CrewEventKind::Kept);
        let kept = history
            .iter()
            .rev()
            .find(|entry| entry.what == kept_word)
            .and_then(|entry| entry.text.clone())
            .filter(|_| task.state == CrewTaskState::Closed && task.worktree.is_some());
        Ok(CrewTaskDetail {
            task: view,
            spec,
            model: task.model.clone(),
            effort: task.effort.clone(),
            tier: task.tier.clone(),
            report,
            kept,
            report_card: card.as_deref().and_then(from_json),
            watches: self.task_watches(id).await?,
            files: self.files_of(&task).await,
            history: history
                .into_iter()
                .filter_map(|entry| {
                    let by = entry.speaker.as_deref().and_then(from_word);
                    Some(CrewEvent {
                        at: entry.at,
                        plugin: entry
                            .plugin
                            .as_deref()
                            .filter(|_| by == Some(CrewSpeaker::Plugin))
                            .and_then(from_json),
                        by,
                        what: from_word(&entry.what)?,
                        text: entry.text,
                    })
                })
                .collect(),
        })
    }

    /// A task's specification and its latest report, whole.
    pub(crate) async fn task_texts(
        &self,
        id: &str,
    ) -> Result<(CrewTask, String, Option<String>), ApiError> {
        let open = self.state().tasks.get(id).cloned();
        let task = match open {
            Some(task) => task,
            None => self.closed_task(id).await?,
        };
        let (spec, report) = self.texts_of(&task).await?;
        Ok((self.view_of(&task), spec, report))
    }

    async fn texts_of(&self, task: &Task) -> Result<(String, Option<String>), ApiError> {
        let wanted = task.id.clone();
        let texts = self
            .store
            .call(move |store| store.crew_task_texts(&wanted))
            .await?;
        let (spec, report) = texts.unwrap_or_default();
        let report = match report {
            Some(report) => Some(report),
            None => self.old_report(task).await,
        };
        Ok((spec, report))
    }

    /// The files it changed; none when git cannot say now.
    async fn files_of(&self, task: &Task) -> Vec<cm_proto::TeamChangedFile> {
        if task.branch.is_none() || task.base.is_none() || task.is_read_only {
            return Vec::new();
        }
        let Ok(goal) = self.goal_git(&task.goal) else {
            return Vec::new();
        };
        let mut files = self
            .repos
            .files(goal, TaskGit::of(task), Urgency::Waited)
            .await
            .unwrap_or_default();
        files.truncate(MAX_FILES);
        files
    }
}
