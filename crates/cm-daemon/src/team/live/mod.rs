//! Following a task live (`docs/delegation.md`〈即時過程〉): every source's output is read into
//! the same transcript items (`claude`, `codex`, `gemini`, plain lines), numbered for the
//! whole task, appended to a file next to the report a few times a second and told to clients
//! as `team.jobEvents`. Messages the user sends meanwhile (`steer`) are recorded here too.

pub(super) mod attach;
pub(super) mod bound;
pub(super) mod claude;
pub(super) mod codex;
pub(super) mod feed;
pub(super) mod gemini;
pub(super) mod images;
mod record;
pub(super) mod steer;
mod store;

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_proto::{TeamDeliveryState, TeamJobEvent, TeamTranscript, TeamTranscriptQuery};
use tokio::sync::mpsc;

use self::steer::Steer;
use super::Team;
use super::jobs::Refusal;

/// Events in a page when the client does not say.
const DEFAULT_PAGE: u32 = 400;

/// What the daemon holds of the transcripts: only what is not written yet, and the
/// messages on their way to helpers. Everything else is on disk.
#[derive(Default)]
pub(super) struct Live {
    logs: Mutex<HashMap<String, Log>>,
    /// One writer at a time, so the file and the events keep `seq` order.
    pub(super) writing: tokio::sync::Mutex<()>,
    pub(super) held: images::Held,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Live").finish_non_exhaustive()
    }
}

/// One task's transcript in memory.
struct Log {
    /// Whether `next` and `first` were read from disk; until then `seq`s count from 1 and
    /// are moved past what the file holds when it is first written.
    is_loaded: bool,
    /// The `seq` the next event gets.
    next: u64,
    /// Events before this one are written and told.
    written: u64,
    /// The oldest `seq` kept.
    first: u64,
    pending: Vec<TeamJobEvent>,
    pending_bytes: usize,
    /// Set while a run's helper reads messages as it works.
    steering: Option<mpsc::Sender<Steer>>,
    /// Messages waiting for the helper: for its program to start, or for the run to end.
    queued: Vec<Steer>,
    /// Messages the run under way starts with, until its helper's program has them.
    carried: Vec<String>,
    /// Messages the helper finished before reading: they wait in the task's pending message
    /// for the next run, which delivers them.
    held: Vec<String>,
    /// How far each message got, so a late report never takes it back.
    deliveries: HashMap<String, TeamDeliveryState>,
}

impl Log {
    fn new() -> Self {
        Self {
            is_loaded: false,
            next: 1,
            written: 1,
            first: 1,
            pending: Vec::new(),
            pending_bytes: 0,
            steering: None,
            queued: Vec::new(),
            carried: Vec::new(),
            held: Vec::new(),
            deliveries: HashMap::new(),
        }
    }
}

/// A new id for an image or a message: `prefix` and 12 lowercase hex digits.
pub(super) fn token(prefix: &str) -> String {
    let mut random = [0_u8; 6];
    // The ids only tell apart what one task holds; a clock fallback is enough for that.
    if getrandom::fill(&mut random).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        random.copy_from_slice(&nanos.to_le_bytes()[..6]);
    }
    let digits: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{prefix}{digits}")
}

impl Live {
    fn logs(&self) -> MutexGuard<'_, HashMap<String, Log>> {
        self.logs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Team {
    /// `team.transcript`: a page of what the task recorded, written out first so the page
    /// and the `team.jobEvents` that follow it meet.
    pub(super) async fn transcript(
        &self,
        query: TeamTranscriptQuery,
    ) -> Result<TeamTranscript, Refusal> {
        let folder = self.task_folder(&query.job).ok_or(Refusal::Unknown)?;
        let limit = query
            .limit
            .unwrap_or(DEFAULT_PAGE)
            .clamp(1, cm_proto::MAX_TRANSCRIPT_PAGE) as usize;
        let page = store::Page {
            after: query.after,
            before: query.before,
            limit,
        };
        let _writing = self.live.writing.lock().await;
        self.write_pending(&query.job, &folder).await;
        let job = query.job.clone();
        let paged = tokio::task::spawn_blocking(move || store::page(&folder, &job, page))
            .await
            .map_err(|_| super::jobs::refused("the transcript could not be read"))?
            .map_err(|error| {
                tracing::warn!(job = %query.job, error = %crate::errors::Chain(&error), "could not read a task transcript");
                super::jobs::refused("the transcript could not be read")
            })?;
        let (next, first) = {
            let logs = self.live.logs();
            let log = logs.get(&query.job);
            (
                log.map_or(1, |log| log.written),
                log.map_or(1, |log| log.first),
            )
        };
        Ok(TeamTranscript {
            job: query.job.clone(),
            events: paged.events,
            next,
            first,
            has_earlier: paged.has_earlier,
            has_later: paged.has_later,
            input: self.input_of(&query.job).await,
        })
    }

    /// Forgets a task's transcript and removes its files. Blocking.
    pub(super) fn drop_transcript(folder: &std::path::Path, job: &str) {
        store::remove(folder, job);
    }

    /// Forgets what memory holds of tasks that are gone.
    pub(super) fn forget_logs(&self, jobs: &[String]) {
        let mut logs = self.live.logs();
        for job in jobs {
            logs.remove(job);
        }
    }
}

#[cfg(test)]
mod tests;
