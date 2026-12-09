//! What agents on this computer did and said on a task: numbered events in a file of the
//! project's, with the old implementation's format and paging (`team::live`), told to clients
//! as `crew.taskEvents`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_proto::{
    AddTeamImage, ApiError, Event, MAX_TRANSCRIPT_PAGE, TeamImageAdded, TeamInput, TeamJobEvent,
    TeamJobEvents, TeamJobItem, TeamTranscript, TeamTranscriptQuery,
};
use tokio_util::sync::CancellationToken;

use super::Crew;
use super::persist::task_not_found;
use crate::errors::Chain;
use crate::team::live::record::{self, MAX_PENDING_BYTES, MAX_TOLD_BYTES};
use crate::team::live::{images, store};

const DEFAULT_PAGE: u32 = 400;
const WRITE_EVERY: Duration = Duration::from_millis(250);

/// Events not written yet, by task.
#[derive(Default)]
pub(super) struct Transcripts {
    logs: Mutex<HashMap<String, Log>>,
    /// One writer at a time, so the files and the events keep their order.
    writing: tokio::sync::Mutex<()>,
    due: tokio::sync::Notify,
}

#[derive(Default)]
struct Log {
    /// The numbers the file holds are known; until then they count from 1.
    is_loaded: bool,
    next: u64,
    first: u64,
    pending: Vec<TeamJobEvent>,
    bytes: usize,
}

impl Transcripts {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Log>> {
        self.logs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Transcripts {
    /// What is not written yet is written nowhere.
    pub(super) fn forget_all(&self) {
        self.lock().clear();
    }
}

impl Crew {
    /// Takes away what the tasks of a project that goes did and said.
    pub(super) async fn remove_transcripts(&self, project: &str) {
        let Some(folder) = self.task_folder(project) else {
            return;
        };
        let _writing = self.transcripts.writing.lock().await;
        match tokio::fs::remove_dir_all(&folder).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(project, kind = ?error.kind(), "could not remove a project's transcripts");
            }
            _ => {}
        }
    }

    /// Writes what came out a few times a second.
    pub(super) fn start_transcripts(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.transcripts.due.notified() => {}
                }
                tokio::time::sleep(WRITE_EVERY).await;
                let due: Vec<String> = crew
                    .transcripts
                    .lock()
                    .iter()
                    .filter(|(_, log)| !log.pending.is_empty())
                    .map(|(task, _)| task.clone())
                    .collect();
                for task in due {
                    crew.flush_transcript(&task).await;
                }
            }
        });
    }

    pub(super) fn record_items(&self, task: &str, items: Vec<TeamJobItem>) {
        let is_large = {
            let mut logs = self.transcripts.lock();
            let log = logs.entry(task.to_owned()).or_insert_with(|| Log {
                next: 1,
                first: 1,
                ..Log::default()
            });
            for item in items {
                record::append(&mut log.pending, &mut log.next, &mut log.bytes, item);
            }
            log.bytes > MAX_PENDING_BYTES
        };
        self.transcripts.due.notify_one();
        if is_large && let Some(crew) = self.arc() {
            let task = task.to_owned();
            tokio::spawn(async move { crew.flush_transcript(&task).await });
        }
    }

    pub(super) async fn flush_transcript(&self, task: &str) {
        let Some(folder) = self.transcript_folder(task) else {
            return;
        };
        let _writing = self.transcripts.writing.lock().await;
        self.write_pending(task, folder).await;
    }

    /// The caller holds `writing`.
    async fn write_pending(&self, task: &str, folder: PathBuf) {
        self.load_log(task, &folder).await;
        let events = {
            let mut logs = self.transcripts.lock();
            let Some(log) = logs.get_mut(task) else {
                return;
            };
            log.bytes = 0;
            std::mem::take(&mut log.pending)
        };
        let Some(last) = events.last().map(|event| event.seq) else {
            return;
        };
        let lines: Vec<u8> = events.iter().flat_map(record::line).collect();
        let is_told = lines.len() <= MAX_TOLD_BYTES;
        let id = task.to_owned();
        let appended = tokio::task::spawn_blocking(move || {
            let is_rotated = store::append(&folder, &id, &lines)?;
            Ok::<_, std::io::Error>(is_rotated.then(|| store::edges(&folder, &id).0).flatten())
        })
        .await;
        match appended {
            Ok(Ok(Some(first))) => {
                if let Some(log) = self.transcripts.lock().get_mut(task) {
                    log.first = first;
                }
            }
            Ok(Err(error)) => {
                tracing::warn!(task, error = %Chain(&error), "could not write a task's transcript");
            }
            _ => {}
        }
        self.events
            .publish(Event::CrewTaskEvents(Box::new(TeamJobEvents {
                job: task.to_owned(),
                events: if is_told { events } else { Vec::new() },
                next: last + 1,
                input: self.input_of(task),
            })));
    }

    /// Moves the log's numbers past what the file holds already, once.
    async fn load_log(&self, task: &str, folder: &std::path::Path) {
        let is_loaded = self
            .transcripts
            .lock()
            .get(task)
            .is_some_and(|log| log.is_loaded);
        if is_loaded {
            return;
        }
        let (folder, id) = (folder.to_owned(), task.to_owned());
        let (first, last) = tokio::task::spawn_blocking(move || store::edges(&folder, &id))
            .await
            .unwrap_or((None, None));
        let mut logs = self.transcripts.lock();
        let log = logs.entry(task.to_owned()).or_insert_with(|| Log {
            next: 1,
            ..Log::default()
        });
        let offset = last.unwrap_or(0);
        for event in &mut log.pending {
            event.seq += offset;
        }
        log.next += offset;
        log.first = first.unwrap_or(log.next);
        log.is_loaded = true;
    }

    fn input_of(&self, task: &str) -> TeamInput {
        self.open_view(task).map_or(
            TeamInput {
                is_live: false,
                can_continue: true,
            },
            |view| view.input,
        )
    }

    fn transcript_folder(&self, task: &str) -> Option<PathBuf> {
        let project = self
            .state()
            .tasks
            .get(task)
            .map(|task| task.project.clone())?;
        self.task_folder(&project)
    }

    /// `crew.transcript`: a page of what an agent's task recorded.
    pub(crate) async fn transcript(
        &self,
        query: TeamTranscriptQuery,
    ) -> Result<TeamTranscript, ApiError> {
        let task = query.job.clone();
        let view = self.task_view(&task).await?;
        let folder = self
            .task_folder(&view.project)
            .ok_or_else(|| task_not_found(&task))?;
        let limit = query
            .limit
            .unwrap_or(DEFAULT_PAGE)
            .clamp(1, MAX_TRANSCRIPT_PAGE) as usize;
        let page = store::Page {
            after: query.after,
            before: query.before,
            limit,
        };
        let _writing = self.transcripts.writing.lock().await;
        self.write_pending(&task, folder.clone()).await;
        self.load_log(&task, &folder).await;
        let id = task.clone();
        let paged = tokio::task::spawn_blocking(move || store::page(&folder, &id, page))
            .await
            .map_err(|_| ApiError::internal("the transcript could not be read"))?
            .map_err(|error| {
                tracing::warn!(task, error = %Chain(&error), "could not read a task's transcript");
                ApiError::internal("the transcript could not be read")
            })?;
        let (next, first) = self
            .transcripts
            .lock()
            .get(&task)
            .map_or((1, 1), |log| (log.next, log.first));
        Ok(TeamTranscript {
            job: task,
            events: paged.events,
            next,
            first,
            has_earlier: paged.has_earlier,
            has_later: paged.has_later,
            input: view.input,
        })
    }

    /// `crew.addImage`: a picture for the next message to a task or a goal, or for the first one
    /// of a project's goal.
    pub(crate) async fn add_image(&self, params: AddTeamImage) -> Result<TeamImageAdded, ApiError> {
        let is_for_a_lead = {
            let state = self.state();
            state.goals.contains_key(&params.job) || state.project(&params.job).is_some()
        };
        if !is_for_a_lead {
            self.task_view(&params.job).await?;
        }
        let image = images::prepare(&params.data).await?;
        let view = image.view.clone();
        let id = self.images.hold(&params.job, image);
        Ok(TeamImageAdded { id, image: view })
    }

    /// The last things an agent's task said, for 駕駛員.
    pub(super) async fn recent_words(&self, task: &str, project: &str) -> Vec<String> {
        let Some(folder) = self.task_folder(project) else {
            return Vec::new();
        };
        self.flush_transcript(task).await;
        let id = task.to_owned();
        let page = store::Page {
            after: None,
            before: None,
            limit: 60,
        };
        let events = tokio::task::spawn_blocking(move || store::page(&folder, &id, page))
            .await
            .ok()
            .and_then(Result::ok)
            .map(|paged| paged.events)
            .unwrap_or_default();
        events
            .into_iter()
            .filter_map(|event| match event.item {
                TeamJobItem::Text { text, .. } | TeamJobItem::Finished { text, .. } => Some(text),
                TeamJobItem::Tool { name, .. } => Some(format!("[{name}]")),
                TeamJobItem::Notice { text, .. } | TeamJobItem::Output { text, .. } => Some(text),
                _ => None,
            })
            .filter(|text| !text.trim().is_empty())
            .collect()
    }
}
