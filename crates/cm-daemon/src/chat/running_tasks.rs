//! The tasks each live conversation runs, for the app's sidebar: `chat.runningTasks` reads one
//! account's, and `chat.tasks` tells a conversation's whole list when it changed: at once when a
//! task started or ended, else at most every [`RUNNING_TASKS_EVERY`]. A conversation that runs
//! none is never told; one that ran some is told once more, empty, when they end or it goes.

use std::collections::HashSet;

use cm_proto::chat::ChatRef;
use cm_proto::chat::desktop::DesktopRunningTask;
use cm_proto::{ChatRunningTasks, RUNNING_TASKS_EVERY};
use tokio::sync::broadcast;
use tokio::time::Instant;

use super::service::ChatService;

impl ChatService {
    /// Every `chat.tasks` from now on.
    pub(crate) fn subscribe_tasks(&self) -> broadcast::Receiver<ChatRunningTasks> {
        self.task_changes.subscribe()
    }

    /// Tells the app's windows, except of a team's conversations, which no account shows.
    pub(crate) fn tell_tasks(&self, change: ChatRunningTasks) {
        if self.hidden.is_hidden(&change.chat.session) {
            return;
        }
        let _ = self.task_changes.send(change);
    }

    /// `chat.runningTasks`: the live conversations of `instance` that run any task now.
    pub(crate) fn running_tasks(
        &self,
        instance: cm_proto::chat::InstanceId,
    ) -> Vec<ChatRunningTasks> {
        self.running_where(|chat| chat.instance == instance)
    }

    /// The live conversations of every account that run any task now.
    pub(crate) fn all_running_tasks(&self) -> Vec<ChatRunningTasks> {
        self.running_where(|_| true)
    }

    fn running_where(&self, wanted: impl Fn(&ChatRef) -> bool) -> Vec<ChatRunningTasks> {
        let mut seen = HashSet::new();
        self.lives()
            .iter()
            .filter_map(|live| {
                let status = live.runner.status().borrow().clone();
                let is_listed = wanted(&status.chat)
                    && !live.is_stand_in(&status.chat)
                    && !live.is_teams()
                    && !self.hidden.is_hidden(&status.chat.session)
                    && !status.tasks.is_empty();
                is_listed.then_some(ChatRunningTasks {
                    chat: status.chat,
                    tasks: status.tasks,
                })
            })
            .filter(|chat| seen.insert(chat.chat.session.clone()))
            .collect()
    }
}

/// The conversations `chat.tasks` last told the app run tasks, so that what the forwarder
/// missed (its channel lagged) is told again rather than left on the app's sidebar.
#[derive(Debug, Default)]
pub(crate) struct Told {
    running: HashSet<ChatRef>,
}

impl Told {
    pub(crate) fn saw(&mut self, change: &ChatRunningTasks) {
        if change.tasks.is_empty() {
            self.running.remove(&change.chat);
        } else {
            self.running.insert(change.chat.clone());
        }
    }

    /// After changes were missed: every conversation's list `now`, then an empty one for each
    /// told it ran tasks that runs none now.
    pub(crate) fn resync(&mut self, now: Vec<ChatRunningTasks>) -> Vec<ChatRunningTasks> {
        let running: HashSet<ChatRef> = now.iter().map(|change| change.chat.clone()).collect();
        let mut ended: Vec<ChatRunningTasks> = self
            .running
            .iter()
            .filter(|chat| !running.contains(*chat))
            .map(|chat| ChatRunningTasks {
                chat: chat.clone(),
                tasks: Vec::new(),
            })
            .collect();
        ended.sort_by(|first, second| first.chat.session.cmp(&second.chat.session));
        self.running = running;
        now.into_iter().chain(ended).collect()
    }
}

/// When one conversation's running tasks are told.
#[derive(Debug, Default)]
pub(crate) struct TaskThrottle {
    told: Option<ChatRunningTasks>,
    told_at: Option<Instant>,
    waiting: Option<ChatRunningTasks>,
}

fn ids(tasks: &[DesktopRunningTask]) -> Vec<&str> {
    tasks.iter().map(|task| task.id.as_str()).collect()
}

impl TaskThrottle {
    /// The conversation `chat` runs `tasks` now: what to tell at once, in order.
    pub(crate) fn offer(
        &mut self,
        chat: &ChatRef,
        tasks: &[DesktopRunningTask],
        now: Instant,
    ) -> Vec<ChatRunningTasks> {
        let mut told = Vec::new();
        // `/clear` went on, or a fork was named: the conversation before runs nothing now.
        if self.told.as_ref().is_some_and(|last| last.chat != *chat) {
            told.extend(self.finish());
        }
        let last: &[DesktopRunningTask] = self.told.as_ref().map_or(&[], |last| &last.tasks);
        if last == tasks {
            self.waiting = None;
            return told;
        }
        let is_news = ids(last) != ids(tasks);
        let is_due = self
            .told_at
            .is_none_or(|at| now.saturating_duration_since(at) >= RUNNING_TASKS_EVERY);
        let next = ChatRunningTasks {
            chat: chat.clone(),
            tasks: tasks.to_vec(),
        };
        if is_news || is_due {
            told.push(self.tell(next, now));
        } else {
            self.waiting = Some(next);
        }
        told
    }

    /// When the change waiting is to be told.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.waiting.as_ref()?;
        Some(
            self.told_at
                .map_or_else(Instant::now, |at| at + RUNNING_TASKS_EVERY),
        )
    }

    pub(crate) fn take_due(&mut self, now: Instant) -> Option<ChatRunningTasks> {
        let next = self.waiting.take()?;
        Some(self.tell(next, now))
    }

    /// The conversation told last runs nothing any more: it is no longer live, or another went
    /// on in its place. An empty list for it, when it was told any.
    pub(crate) fn finish(&mut self) -> Option<ChatRunningTasks> {
        self.waiting = None;
        self.told_at = None;
        let last = self.told.take()?;
        (!last.tasks.is_empty()).then(|| ChatRunningTasks {
            chat: last.chat,
            tasks: Vec::new(),
        })
    }

    fn tell(&mut self, next: ChatRunningTasks, now: Instant) -> ChatRunningTasks {
        self.waiting = None;
        self.told = Some(next.clone());
        self.told_at = Some(now);
        next
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cm_proto::chat::desktop::DesktopTaskKind;

    use super::*;

    fn chat(session: &str) -> ChatRef {
        ChatRef {
            instance: "0194e3a0-0000-7000-8000-000000000001".parse().unwrap(),
            session: session.to_owned(),
        }
    }

    fn task(id: &str, model: &str) -> DesktopRunningTask {
        DesktopRunningTask {
            id: id.to_owned(),
            kind: DesktopTaskKind::Agent,
            title: "Look".to_owned(),
            detail: String::new(),
            is_background: true,
            started_at: None,
            cli_id: Some(format!("cli-{id}")),
            parent: None,
            model: Some(model.to_owned()),
            effort: None,
            latest_step: None,
        }
    }

    fn sessions(told: &[ChatRunningTasks]) -> Vec<(&str, usize)> {
        told.iter()
            .map(|change| (change.chat.session.as_str(), change.tasks.len()))
            .collect()
    }

    #[test]
    fn missed_changes_are_told_again_and_ended_lists_emptied() {
        let mut told = Told::default();
        let running = |session: &str| ChatRunningTasks {
            chat: chat(session),
            tasks: vec![task("a", "opus")],
        };
        told.saw(&running("s1"));
        told.saw(&running("s2"));
        told.saw(&ChatRunningTasks {
            chat: chat("s2"),
            tasks: Vec::new(),
        });
        told.saw(&running("s3"));
        // Missed: s1 ended, s3 goes on, s4 started.
        let again = told.resync(vec![running("s3"), running("s4")]);
        assert_eq!(sessions(&again), [("s3", 1), ("s4", 1), ("s1", 0)]);
        assert_eq!(
            sessions(&told.resync(Vec::new())),
            [("s3", 0), ("s4", 0)],
            "it knows what it told since"
        );
    }

    #[test]
    fn says_nothing_of_a_conversation_that_runs_no_task() {
        let mut throttle = TaskThrottle::default();
        assert!(throttle.offer(&chat("s1"), &[], Instant::now()).is_empty());
        assert_eq!(throttle.due(), None);
        assert_eq!(throttle.finish(), None);
    }

    #[test]
    fn tells_a_start_or_an_end_at_once_and_other_changes_every_two_seconds() {
        let start = Instant::now();
        let mut throttle = TaskThrottle::default();
        let one = [task("a", "opus")];
        assert_eq!(
            sessions(&throttle.offer(&chat("s1"), &one, start)),
            [("s1", 1)]
        );
        let changed = [task("a", "haiku")];
        let soon = start + Duration::from_millis(300);
        assert!(throttle.offer(&chat("s1"), &changed, soon).is_empty());
        assert_eq!(throttle.due(), Some(start + RUNNING_TASKS_EVERY));
        let two = [task("a", "haiku"), task("b", "opus")];
        let told = throttle.offer(&chat("s1"), &two, soon);
        assert_eq!(sessions(&told), [("s1", 2)]);
        assert_eq!(throttle.due(), None);
        let later = [task("a", "sonnet"), task("b", "opus")];
        assert!(throttle.offer(&chat("s1"), &later, soon).is_empty());
        let due = throttle.take_due(start + RUNNING_TASKS_EVERY).expect("due");
        assert_eq!(due.tasks[0].model.as_deref(), Some("sonnet"));
        assert!(throttle.offer(&chat("s1"), &later, soon).is_empty());
    }

    #[test]
    fn ends_what_it_told_when_another_conversation_goes_on_or_it_goes() {
        let now = Instant::now();
        let mut throttle = TaskThrottle::default();
        let one = [task("a", "opus")];
        throttle.offer(&chat("s1"), &one, now);
        let told = throttle.offer(&chat("s2"), &one, now);
        assert_eq!(sessions(&told), [("s1", 0), ("s2", 1)]);
        assert_eq!(
            throttle.finish().map(|change| change.chat.session),
            Some("s2".into())
        );
        assert_eq!(throttle.finish(), None);
        throttle.offer(&chat("s3"), &one, now);
        assert_eq!(
            sessions(&throttle.offer(&chat("s3"), &[], now)),
            [("s3", 0)]
        );
        assert_eq!(throttle.finish(), None);
    }
}
