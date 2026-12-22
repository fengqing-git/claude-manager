//! 協作, followed for its cards: what of each project waits for the person, goals that came to
//! their end, 駕駛員's answers, and members that cannot work ([`super::workers`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::{ChatRef, ConversationState};
use cm_proto::{
    CrewGoal, CrewInbox, CrewInboxKind, CrewLandingState, CrewNext, CrewProject, CrewTask,
    CrewTaskState, CrewThread, CrewWaitReason, DeskNoticeEnd, DeskNoticePlace, Event, Notice,
    NoticeCode, TeamMemberRef,
};
use jiff::Timestamp;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::workers;
use crate::chat::Glance;
use crate::desk_notices::card::{Card, Owner};
use crate::desk_notices::chats::SEEN_AFTER;
use crate::desk_notices::crew::{self, Around, card_of};
use crate::desk_notices::ends::{self, Goals};
use crate::desk_notices::{NoticeWindow, text};

/// What waited before the daemon started is known again by this long after, even what is read
/// off a terminal or in an account's Linux.
const KNOWN_AFTER: Duration = Duration::from_secs(5 * 60);

/// Where 協作 is read.
pub(super) trait Source: Send + Sync + 'static {
    fn projects(&self) -> Vec<CrewProject>;
    fn goals(&self, project: &str) -> Vec<CrewGoal>;
    fn goal(&self, goal: &str) -> Option<CrewGoal>;
    fn task(&self, task: &str) -> Option<CrewTask>;
    /// The goal whose 駕駛員 `chat` is.
    fn goal_of(&self, chat: &ChatRef) -> Option<String>;
    fn inbox(&self, project: &str) -> impl Future<Output = Option<CrewInbox>> + Send;
    /// Tasks that wait for the person with nothing in the inbox about them.
    fn beside_inbox(&self, project: &str) -> Vec<CrewTask>;
    /// Workers that cannot work, and those whose tasks only try again: no check says whether
    /// they can.
    fn workers_down(&self) -> HashSet<TeamMemberRef>;
    fn thread(&self, thread: &str) -> impl Future<Output = Option<CrewThread>> + Send;
    /// Whether the goal's 駕駛員 waits for something outside it.
    fn is_watching(&self, goal: &CrewGoal) -> impl Future<Output = bool> + Send;
    fn glance(&self, chat: &ChatRef) -> impl Future<Output = Option<Glance>> + Send;
}

pub(super) struct Heard {
    pub(super) events: Receiver<Event>,
    /// Goals whose 駕駛員 answered the person.
    pub(super) answered: Receiver<String>,
    /// 協作's conversations the person saw.
    pub(super) seen: Receiver<ChatRef>,
}

pub(super) async fn run<S: Source>(
    source: Arc<S>,
    window: Arc<NoticeWindow>,
    mut heard: Heard,
    shutdown: CancellationToken,
) {
    let mut follower = Follower::new(source, window);
    follower.look_at_all();
    loop {
        let next_look = follower.next_look();
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = until(next_look) => follower.pass_time(),
            event = heard.events.recv() => match event {
                Ok(event) => follower.hear(event),
                Err(RecvError::Lagged(_)) => follower.look_at_all(),
                Err(RecvError::Closed) => return,
            },
            goal = heard.answered.recv() => match goal {
                Ok(goal) => follower.look_at_end(&goal, false),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
            chat = heard.seen.recv() => match chat {
                Ok(chat) => follower.seen(&chat),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
            Some(read) = follower.reads.join_next() => {
                if let Ok(read) = read {
                    follower.apply(read);
                }
            }
        }
    }
}

/// Until `time`; without one, for good.
async fn until(time: Option<Instant>) {
    match time {
        Some(time) => tokio::time::sleep_until(time).await,
        None => std::future::pending().await,
    }
}

enum Read {
    Inbox {
        project: String,
        /// None: there is no such project any more.
        found: Option<Found>,
    },
    End {
        goal: String,
        is_finished: bool,
        card: Option<Box<Card>>,
        /// Whether that end was told, or seen, so that it is not told again.
        is_told: bool,
    },
}

#[derive(Default)]
struct Found {
    cards: Vec<Card>,
    /// Goals the person is asked to land.
    landing: Vec<String>,
}

struct Follower<S> {
    source: Arc<S>,
    window: Arc<NoticeWindow>,
    goals: Goals,
    /// The menu that holds a terminal, by the question that waits for it.
    menus: HashMap<String, String>,
    /// Projects being read, and whether something changed since.
    reading: HashMap<String, bool>,
    /// Ends being looked at, by goal and whether it is the goal's own.
    ending: HashSet<(String, bool)>,
    workers: workers::Follower,
    /// When all that waited before the daemon started is known again; none once it was.
    known_at: Option<Instant>,
    reads: JoinSet<Read>,
}

impl<S: Source> Follower<S> {
    fn new(source: Arc<S>, window: Arc<NoticeWindow>) -> Self {
        Self {
            source,
            workers: workers::Follower::new(Arc::clone(&window)),
            window,
            goals: Goals::default(),
            menus: HashMap::new(),
            reading: HashMap::new(),
            ending: HashSet::new(),
            known_at: Some(Instant::now() + KNOWN_AFTER),
            reads: JoinSet::new(),
        }
    }

    /// As the daemon starts, and after events were missed.
    fn look_at_all(&mut self) {
        for project in self.source.projects() {
            for goal in self.source.goals(&project.id) {
                self.goal(&goal);
            }
            self.look_at(&project.id);
        }
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::CrewInbox(inbox) => self.look_at(&inbox.project),
            Event::CrewProject(project) => {
                self.look_at(&project.id);
                self.look_at_workers();
            }
            Event::CrewProjectRemoved(removed) => {
                self.window
                    .clear(&crew::owner(&removed.id), DeskNoticeEnd::Over);
                self.look_at_workers();
            }
            Event::CrewGoal(goal) => {
                self.goal(&goal);
                self.look_again_at(&goal.project);
            }
            Event::CrewTask(task) => self.task(&task),
            Event::CrewBoard(change) => self.look_again_at(&change.project),
            Event::CrewWorkers(workers) => {
                self.workers.told(workers);
                self.look_at_workers();
            }
            Event::Notice(notice) => self.reminded(&notice),
            _ => {}
        }
    }

    fn goal(&mut self, goal: &CrewGoal) {
        if self.goals.see(goal) {
            self.look_at_end(&goal.id, true);
        }
    }

    /// Who is a member now, and whose tasks only try again, matters as much as the list.
    fn look_at_workers(&mut self) {
        let (projects, down) = (self.source.projects(), self.source.workers_down());
        self.workers.look(&projects, &down);
    }

    fn next_look(&self) -> Option<Instant> {
        self.known_at
            .into_iter()
            .chain(self.workers.next_look())
            .min()
    }

    fn pass_time(&mut self) {
        self.look_at_workers();
        if self.known_at.is_some_and(|at| at <= Instant::now()) {
            self.known_at = None;
            self.forget_over();
        }
    }

    /// Of what the person had put away before this daemon started, whatever does not stand by
    /// now was over by then. These ids come again, and then they are news.
    fn forget_over(&self) {
        let is_over = |id: &str| match id.split(':').next() {
            Some("crew") => true,
            Some("worker") => self.workers.is_over(id),
            _ => false,
        };
        self.window.change(|stack, _| stack.forget_over(is_over));
    }

    /// The inbox says nothing of a task that waits for the person beside it.
    fn task(&mut self, task: &CrewTask) {
        let has_card = || {
            let ids = [crew::task_id(&task.id), crew::worker_id(&task.worker)];
            let standing = self.window.standing(&crew::owner(&task.project));
            standing.iter().any(|(known, _)| ids.contains(known))
        };
        if task.next == CrewNext::You || has_card() {
            self.look_at(&task.project);
        }
    }

    /// The person is reminded of something that waits: its card says so.
    fn reminded(&mut self, notice: &Notice) {
        if !matches!(
            notice.code,
            NoticeCode::CrewAskDue | NoticeCode::CrewTerminalWaits
        ) {
            return;
        }
        let params = &notice.params;
        if let (Some(question), Some(menu)) = (params.get("question"), params.get("menu"))
            && let Some(menu) = text::title_of(Some(menu))
        {
            self.menus.insert(question.clone(), menu);
        }
        if let Some(project) = params.get("project") {
            self.look_at(project);
        }
    }

    /// What its cards say may read otherwise now.
    fn look_again_at(&mut self, project: &str) {
        if self.window.has(&crew::owner(project)) {
            self.look_at(project);
        }
    }

    fn look_at(&mut self, project: &str) {
        if let Some(is_stale) = self.reading.get_mut(project) {
            *is_stale = true;
            return;
        }
        self.reading.insert(project.to_owned(), false);
        let source = Arc::clone(&self.source);
        let (project, menus) = (project.to_owned(), self.menus.clone());
        self.reads.spawn(async move {
            let found = find(&*source, &project, &menus).await;
            Read::Inbox { project, found }
        });
    }

    /// Whether the person saw an end by the time it is worth telling of.
    fn look_at_end(&mut self, goal: &str, is_finished: bool) {
        if !self.ending.insert((goal.to_owned(), is_finished)) {
            return;
        }
        let source = Arc::clone(&self.source);
        let (goal, at) = (goal.to_owned(), Timestamp::now());
        self.reads.spawn(async move {
            tokio::time::sleep(SEEN_AFTER).await;
            let (card, is_told) = end_of(&*source, &goal, is_finished, at).await;
            Read::End {
                goal,
                is_finished,
                card: card.map(Box::new),
                is_told,
            }
        });
    }

    fn apply(&mut self, read: Read) {
        match read {
            Read::Inbox { project, found } => {
                let is_stale = self.reading.remove(&project).unwrap_or_default();
                let owner = crew::owner(&project);
                let found = found.unwrap_or_default();
                for goal in &found.landing {
                    self.goals.asked_to_land(goal);
                }
                if !found.cards.is_empty() || self.window.has(&owner) {
                    let answered: HashSet<String> = self
                        .window
                        .standing(&owner)
                        .into_iter()
                        .filter(|(id, opens)| self.is_answered(id, opens))
                        .map(|(id, _)| id)
                        .collect();
                    self.window.set(&owner, found.cards, |id| {
                        if answered.contains(id) {
                            DeskNoticeEnd::Answered
                        } else {
                            DeskNoticeEnd::Over
                        }
                    });
                    self.look_at_workers();
                }
                if is_stale {
                    self.look_at(&project);
                }
            }
            Read::End {
                goal,
                is_finished,
                card,
                is_told,
            } => {
                self.ending.remove(&(goal.clone(), is_finished));
                if is_finished && is_told {
                    self.goals.told(&goal);
                }
                let owner = Owner::GoalEnd(goal);
                // That the goal is done says more than that its 駕駛員 answered.
                if let Some(card) = card
                    && (is_finished || !self.window.has(&owner))
                {
                    self.window
                        .set(&owner, vec![*card], |_| DeskNoticeEnd::Over);
                }
            }
        }
    }

    /// Whether the card `id`, should it wait no more, was answered: as far as 協作's state
    /// tells.
    fn is_answered(&self, id: &str, opens: &DeskNoticePlace) -> bool {
        let DeskNoticePlace::Goal { goal, .. } = opens else {
            return false;
        };
        let Some(goal) = self.source.goal(goal).filter(|goal| !goal.is_archived) else {
            return false;
        };
        let mut parts = id.split(':').skip(1);
        let (Some(word), Some(of)) = (parts.next(), parts.next()) else {
            return false;
        };
        match word {
            "question" | "approval" => self.source.task(of).is_some_and(|task| {
                matches!(task.state, CrewTaskState::Working | CrewTaskState::Waiting)
            }),
            "hand_in" => self
                .source
                .task(of)
                .is_none_or(|task| task.hand_in.is_some()),
            "merge" => goal.landing.is_some_and(|landing| {
                matches!(
                    landing.state,
                    CrewLandingState::Landing | CrewLandingState::Landed
                )
            }),
            // Only the person ends these.
            "ask" | "report" | "new_goal" | "lineup" | "rule" => true,
            _ => false,
        }
    }

    fn seen(&self, chat: &ChatRef) {
        if let Some(goal) = self.source.goal_of(chat) {
            self.window
                .clear(&Owner::GoalEnd(goal), DeskNoticeEnd::Seen);
        }
    }
}

async fn find<S: Source>(
    source: &S,
    project: &str,
    menus: &HashMap<String, String>,
) -> Option<Found> {
    let inbox = source.inbox(project).await?;
    let project = source
        .projects()
        .into_iter()
        .find(|found| found.id == project)?;
    let mut found = Found::default();
    for item in &inbox.items {
        let thread = match (item.kind, &item.id) {
            (CrewInboxKind::Thread, Some(thread)) => source.thread(thread).await,
            _ => None,
        };
        let around = Around {
            project: &project,
            goal: item.goal.as_deref().and_then(|goal| source.goal(goal)),
            task: item.task.as_deref().and_then(|task| source.task(task)),
            thread,
            menu: item.id.as_ref().and_then(|id| menus.get(id)).cloned(),
        };
        found.cards.extend(card_of(item, &around));
        if item.kind == CrewInboxKind::Merge {
            found.landing.extend(item.goal.clone());
        }
    }
    for task in one_for_each_need(source.beside_inbox(&project.id)) {
        let goal = source.goal(&task.goal);
        let card = crew::waiting_task(&task, goal.as_ref(), &project);
        found.cards.push(card);
    }
    Some(found)
}

/// What keeps a worker from working is one thing to put right, however many tasks wait for it:
/// the one that waits the longest stands for them all, the same at each look.
fn one_for_each_need(mut tasks: Vec<CrewTask>) -> Vec<CrewTask> {
    tasks.sort_by(|left, right| {
        left.since
            .cmp(&right.since)
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut resting = HashSet::new();
    tasks.retain(|task| {
        let rests = task
            .wait
            .as_ref()
            .is_some_and(|wait| wait.reason == CrewWaitReason::Resting);
        !rests || resting.insert(task.worker.clone())
    });
    tasks
}

/// The card of a goal's end, and whether it was told by that or by the person seeing it.
async fn end_of<S: Source>(
    source: &S,
    goal: &str,
    is_finished: bool,
    at: Timestamp,
) -> (Option<Card>, bool) {
    let Some(goal) = source.goal(goal).filter(|goal| !goal.is_archived) else {
        return (None, false);
    };
    if is_finished && (!ends::is_over(&goal) || source.is_watching(&goal).await) {
        return (None, false);
    }
    let projects = source.projects();
    let Some(project) = projects.iter().find(|project| project.id == goal.project) else {
        return (None, false);
    };
    let glance = match &goal.chat {
        Some(chat) => source.glance(chat).await,
        None => None,
    };
    let is_seen = glance.as_ref().is_some_and(|glance| {
        glance.status.state == ConversationState::Idle && !glance.status.is_unseen
    });
    if is_seen {
        return (None, true);
    }
    let said = glance
        .as_ref()
        .and_then(|glance| glance.last_lines.as_deref());
    if is_finished {
        return (Some(ends::finished(project, &goal, said, at)), true);
    }
    let reply = glance
        .is_some()
        .then(|| ends::replied(project, &goal, said, at));
    (reply, false)
}

#[cfg(test)]
#[path = "crew_tests.rs"]
mod tests;
