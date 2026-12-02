//! What 監工 hears (`docs/crew.md`〈規則〉 7): a task that asks, is done or stopped, a member that
//! cannot work, a lineup decided, a pause. Kept until its conversation read it; what comes
//! within three seconds comes as one; nothing 監工 did itself comes back.

pub(super) mod text;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cm_proto::{CrewQuestionTo, CrewTaskState};
use cm_store::CrewNewsRecord;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::Crew;
use super::board::record::{from_json, json};
use super::lead_port::LeadNews;
use super::schedule::stuck::Stuck;
use super::workers::SignIn;

/// News that come this close together are told as one.
const TOGETHER: Duration = Duration::from_secs(3);
/// Most news kept for one goal; the oldest go.
const MAX_KEPT: usize = 500;
/// Most news of one telling.
const MAX_TOLD: usize = 50;

/// One thing to tell 監工.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum News {
    Question {
        task: String,
        title: String,
        member: String,
        question: String,
        options: Vec<String>,
    },
    Done {
        task: String,
        title: String,
        member: String,
        failed: bool,
        report: String,
    },
    Stopped {
        task: String,
        title: String,
        member: String,
        reason: String,
        detail: Option<String>,
    },
    /// What it waits for will not come by itself.
    Stuck {
        task: String,
        title: String,
        member: String,
        /// Tasks it depends on that were discarded; none when its member is gone.
        discarded: Vec<String>,
    },
    MemberUnavailable {
        worker: String,
        members: Vec<String>,
        tasks: Vec<String>,
        /// A usage limit, not trouble.
        resting: bool,
        until: Option<Timestamp>,
        why: String,
    },
    Lineup {
        applied: bool,
        cards: Vec<String>,
    },
    Paused {
        paused: bool,
    },
    /// The conversion from before the rewrite.
    Converted {
        text: String,
        /// The tasks that were stopped, one a line; their words are data.
        #[serde(default)]
        tasks: Vec<String>,
        /// How many more there are.
        #[serde(default)]
        more: usize,
    },
}

impl News {
    fn kind(&self) -> &'static str {
        match self {
            Self::Question { .. } => "question",
            Self::Done { .. } => "done",
            Self::Stopped { .. } => "stopped",
            Self::Stuck { .. } => "stuck",
            Self::MemberUnavailable { .. } => "member_unavailable",
            Self::Lineup { .. } => "lineup",
            Self::Paused { .. } => "paused",
            Self::Converted { .. } => "converted",
        }
    }

    fn task(&self) -> Option<&str> {
        match self {
            Self::Question { task, .. }
            | Self::Done { task, .. }
            | Self::Stopped { task, .. }
            | Self::Stuck { task, .. } => Some(task),
            _ => None,
        }
    }

    pub(super) fn record(&self, goal: &str, wakes: bool) -> CrewNewsRecord {
        CrewNewsRecord {
            id: 0,
            goal: goal.to_owned(),
            kind: self.kind().to_owned(),
            task: self.task().map(str::to_owned),
            body: json(self),
            wakes,
            at: Timestamp::now(),
        }
    }
}

struct Waiting {
    id: i64,
    news: News,
    wakes: bool,
}

/// News not read yet, by goal, and when each goal's 監工 is to be woken for them.
#[derive(Default)]
pub(super) struct Desk {
    news: Mutex<HashMap<String, Vec<Waiting>>>,
    due: Mutex<HashMap<String, Instant>>,
}

impl Desk {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<Waiting>>> {
        self.news.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Crew {
    /// Reads the news an earlier daemon kept.
    pub(super) async fn load_news(&self) -> Result<(), cm_proto::ApiError> {
        let records = self.store.call(|store| store.crew_news(None)).await?;
        let mut kept: HashMap<String, Vec<Waiting>> = HashMap::new();
        for record in records {
            if let Some(news) = from_json(&record.body) {
                kept.entry(record.goal).or_default().push(Waiting {
                    id: record.id,
                    news,
                    wakes: record.wakes,
                });
            }
        }
        *self.news.lock() = kept;
        Ok(())
    }

    pub(super) async fn tell(&self, goal: &str, news: News, wakes: bool) {
        let record = news.record(goal, wakes);
        let id = match self
            .store
            .call(move |store| store.add_crew_news(&record))
            .await
        {
            Ok(id) => id,
            Err(error) => {
                tracing::warn!(goal, code = %error.code, "could not keep news for a lead");
                return;
            }
        };
        let dropped = {
            let mut desk = self.news.lock();
            let waiting = desk.entry(goal.to_owned()).or_default();
            let mut dropped = Vec::new();
            // A pause nobody heard of is over.
            if matches!(news, News::Paused { paused: false }) {
                waiting.retain(|old| {
                    let is_over = matches!(old.news, News::Paused { paused: true });
                    if is_over {
                        dropped.push(old.id);
                    }
                    !is_over
                });
            }
            waiting.push(Waiting { id, news, wakes });
            let extra = waiting.len().saturating_sub(MAX_KEPT);
            dropped.extend(waiting.drain(..extra).map(|old| old.id));
            dropped
        };
        if !dropped.is_empty() {
            let _ = self
                .store
                .call(move |store| store.remove_crew_news(&dropped))
                .await;
        }
        if wakes {
            self.wake_soon(goal);
        }
    }

    /// Wakes the goal's 監工 in three seconds, with everything that came by then.
    fn wake_soon(&self, goal: &str) {
        {
            let mut due = self.news.due.lock().unwrap_or_else(PoisonError::into_inner);
            if due.contains_key(goal) {
                return;
            }
            due.insert(goal.to_owned(), Instant::now() + TOGETHER);
        }
        let Some(crew) = self.arc() else { return };
        let goal = goal.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(TOGETHER).await;
            crew.news
                .due
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&goal);
            crew.wake_lead(&goal);
        });
    }

    fn wake_lead(&self, goal: &str) {
        let wakes = self
            .news
            .lock()
            .get(goal)
            .is_some_and(|waiting| waiting.iter().any(|news| news.wakes));
        let is_archived = self
            .state()
            .goals
            .get(goal)
            .is_none_or(|goal| goal.is_archived);
        if wakes
            && !is_archived
            && let Some(lead) = self.lead()
        {
            lead.news(goal);
        }
    }

    /// Every goal with news waiting, once something can read them.
    pub(super) fn wake_leads(&self) {
        let goals: Vec<String> = self.news.lock().keys().cloned().collect();
        for goal in goals {
            self.wake_lead(&goal);
        }
    }

    /// The goal's news as one text; the same until [`Crew::told`].
    pub(super) fn news_for(&self, goal: &str) -> Option<LeadNews> {
        let desk = self.news.lock();
        let waiting = desk.get(goal).filter(|waiting| !waiting.is_empty())?;
        let news = waiting.iter().map(|waiting| &waiting.news);
        let (text, told) = text::worded(news, MAX_TOLD, waiting.len());
        let told = &waiting[..told];
        Some(LeadNews {
            ids: told
                .iter()
                .filter_map(|waiting| u64::try_from(waiting.id).ok())
                .collect(),
            text,
            wakes: waiting.iter().any(|news| news.wakes),
        })
    }

    pub(super) async fn news_told(&self, goal: &str, ids: Vec<u64>) {
        let ids: Vec<i64> = ids
            .into_iter()
            .filter_map(|id| i64::try_from(id).ok())
            .collect();
        let has_more = {
            let mut desk = self.news.lock();
            let Some(waiting) = desk.get_mut(goal) else {
                return;
            };
            waiting.retain(|news| !ids.contains(&news.id));
            let has_more = waiting.iter().any(|news| news.wakes);
            if waiting.is_empty() {
                desk.remove(goal);
            }
            has_more
        };
        let removed = self
            .store
            .call(move |store| store.remove_crew_news(&ids))
            .await;
        if let Err(error) = removed {
            tracing::warn!(goal, code = %error.code, "could not let go of news a lead read");
        }
        if has_more {
            self.wake_soon(goal);
        }
    }

    /// The conversion's note, told once.
    pub(super) fn take_converted(&self, goal: &str) -> Option<String> {
        let (id, text) = {
            let mut desk = self.news.lock();
            let waiting = desk.get_mut(goal)?;
            let at = waiting
                .iter()
                .position(|news| matches!(news.news, News::Converted { .. }))?;
            let found = waiting.remove(at);
            let News::Converted { text, tasks, more } = found.news else {
                return None;
            };
            let note = text::converted(&text, &tasks, more, &text::boundary());
            (found.id, note)
        };
        let store = self.store.clone();
        tokio::spawn(async move {
            let _ = store.call(move |store| store.remove_crew_news(&[id])).await;
        });
        Some(text)
    }

    /// News of a task, for its goal's 監工.
    async fn tell_of(
        &self,
        id: &str,
        wakes: bool,
        news: impl FnOnce(&super::board::Task) -> Option<News>,
    ) {
        let found = {
            let state = self.state();
            state
                .tasks
                .get(id)
                .and_then(|task| Some((task.goal.clone(), news(task)?)))
        };
        if let Some((goal, news)) = found {
            self.tell(&goal, news, wakes).await;
        }
    }

    /// The task asked: 監工 hears of it unless only the person can answer.
    pub(super) async fn tell_asked(&self, id: &str) {
        self.tell_of(id, true, |task| {
            let question = task.question.as_ref()?;
            (question.to == CrewQuestionTo::Lead).then(|| News::Question {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                question: question.text.clone(),
                options: question.options.clone(),
            })
        })
        .await;
    }

    pub(super) async fn tell_done(&self, id: &str) {
        let wanted = id.to_owned();
        let report = self
            .store
            .call(move |store| store.crew_task_texts(&wanted))
            .await
            .ok()
            .flatten()
            .and_then(|(_, report)| report)
            .unwrap_or_default()
            .chars()
            // One more than is told says that there is more.
            .take(text::MAX_REPORT_CHARS + 1)
            .collect();
        self.tell_of(id, true, |task| {
            Some(News::Done {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                failed: task.outcome == Some(cm_proto::CrewOutcome::Failed),
                report,
            })
        })
        .await;
    }

    pub(super) async fn tell_stopped(&self, id: &str) {
        self.tell_stopped_with(id, true).await;
    }

    pub(super) async fn tell_stopped_quietly(&self, id: &str) {
        self.tell_stopped_with(id, false).await;
    }

    async fn tell_stopped_with(&self, id: &str, wakes: bool) {
        self.tell_of(id, wakes, |task| {
            let stop = task.stop.as_ref()?;
            Some(News::Stopped {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                reason: super::board::record::word(&stop.reason),
                detail: stop.detail.clone(),
            })
        })
        .await;
    }

    pub(super) async fn tell_stuck(&self, id: &str, why: Stuck) {
        let discarded = match why {
            Stuck::NoMember => Vec::new(),
            Stuck::Discarded(tasks) => tasks,
        };
        self.tell_of(id, true, |task| {
            Some(News::Stuck {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                discarded,
            })
        })
        .await;
    }

    /// A worker rests or cannot work: each goal with work for it hears once.
    pub(super) async fn tell_resting(&self, sign_in: &SignIn) {
        let worker = &sign_in.worker;
        let news: Vec<(String, News)> = {
            let mut state = self.state();
            let state = &mut *state;
            let affected: HashSet<String> = state
                .tasks
                .values()
                .filter(|task| state.sign_in(task) == *sign_in)
                .map(|task| task.id.clone())
                .collect();
            let Some(found) = state.workers.get_mut(sign_in) else {
                return;
            };
            let (resting, until) = match found.kind {
                super::workers::Kind::Resting { shown, .. } => (true, shown),
                super::workers::Kind::Unavailable { .. } => (false, None),
                super::workers::Kind::Trying => return,
            };
            let mut waiting: BTreeMap<String, Vec<&super::board::Task>> = BTreeMap::new();
            for task in state.tasks.values().filter(|task| {
                affected.contains(&task.id)
                    && matches!(task.state, CrewTaskState::Waiting | CrewTaskState::Working)
            }) {
                waiting.entry(task.goal.clone()).or_default().push(task);
            }
            waiting
                .into_iter()
                .filter(|(goal, _)| found.told.insert(goal.clone()))
                .map(|(goal, tasks)| {
                    let mut members: Vec<String> =
                        tasks.iter().map(|task| task.member_name.clone()).collect();
                    members.sort();
                    members.dedup();
                    let name = state.names.get(worker).cloned();
                    let news = News::MemberUnavailable {
                        worker: name.unwrap_or_else(|| tasks[0].worker_name.clone()),
                        members,
                        tasks: tasks.iter().map(|task| task.id.clone()).collect(),
                        resting,
                        until,
                        why: found.detail.clone(),
                    };
                    (goal, news)
                })
                .collect()
        };
        for (goal, news) in news {
            self.tell(&goal, news, true).await;
        }
    }

    /// Every goal with a task under way hears that all work was paused, or goes on.
    pub(super) async fn tell_paused(&self, paused: bool) {
        let goals: Vec<String> = {
            let state = self.state();
            let mut goals: Vec<String> = state
                .tasks
                .values()
                .filter(|task| {
                    matches!(task.state, CrewTaskState::Waiting | CrewTaskState::Working)
                })
                .map(|task| task.goal.clone())
                .collect();
            goals.sort();
            goals.dedup();
            goals
        };
        for goal in goals {
            // Nobody is woken to hear that nothing happens.
            self.tell(&goal, News::Paused { paused }, false).await;
        }
    }
}
