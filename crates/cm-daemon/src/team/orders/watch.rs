//! Which conversations the app shows now (`team.watching`), and the background acceptance runs
//! clients see (`team.acceptances`, `team.acceptance`). A conversation a window shows is the
//! app's to deliver to: the daemon never resumes it in the background.

use std::collections::HashMap;
use std::time::Duration;

use cm_proto::{
    Event, MAX_CONVERSATION_ID, MAX_WATCHED_CONVERSATIONS, TeamAcceptance, TeamAcceptanceState,
};
use tokio::time::Instant;

use super::super::Team;

/// What a window said lapses after this; windows say it again every minute.
pub(in crate::team) const WATCH_LAPSES: Duration = Duration::from_secs(120);
/// Most windows remembered; one more replaces the one heard from longest ago.
const MAX_VIEWERS: usize = 64;
const MAX_VIEWER: usize = 64;

/// The conversations each window shows, and when it last said so.
#[derive(Default)]
pub(in crate::team) struct Watching {
    viewers: HashMap<String, (Instant, Vec<String>)>,
}

impl Watching {
    fn set(&mut self, viewer: String, conversations: Vec<String>, now: Instant) {
        self.viewers
            .retain(|_, (said, _)| now.duration_since(*said) < WATCH_LAPSES);
        if conversations.is_empty() {
            self.viewers.remove(&viewer);
            return;
        }
        if !self.viewers.contains_key(&viewer) && self.viewers.len() >= MAX_VIEWERS {
            let oldest = self
                .viewers
                .iter()
                .min_by_key(|(_, (said, _))| *said)
                .map(|(viewer, _)| viewer.clone());
            if let Some(oldest) = oldest {
                self.viewers.remove(&oldest);
            }
        }
        self.viewers.insert(viewer, (now, conversations));
    }

    fn shows(&self, conversation: &str, now: Instant) -> bool {
        self.viewers.values().any(|(said, conversations)| {
            now.duration_since(*said) < WATCH_LAPSES
                && conversations.iter().any(|shown| shown == conversation)
        })
    }
}

impl Team {
    /// What one window shows now; it replaces what that window said before.
    pub(in crate::team) fn watch(
        &self,
        viewer: String,
        conversations: Vec<String>,
    ) -> Result<(), String> {
        let is_viewer = !viewer.is_empty()
            && viewer.len() <= MAX_VIEWER
            && viewer
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        if !is_viewer {
            return Err("viewer must be at most 64 letters, digits, - or _".into());
        }
        if conversations.len() > MAX_WATCHED_CONVERSATIONS {
            return Err(format!(
                "name at most {MAX_WATCHED_CONVERSATIONS} conversations"
            ));
        }
        if conversations
            .iter()
            .any(|conversation| !is_conversation(conversation))
        {
            return Err("a conversation id is not valid".into());
        }
        self.watching
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set(viewer, conversations, Instant::now());
        Ok(())
    }

    /// Whether a window shows the conversation now.
    pub(in crate::team) fn is_watched(&self, conversation: &str) -> bool {
        self.watching
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .shows(conversation, Instant::now())
    }

    /// The background acceptance runs clients know of, one per conversation.
    pub(in crate::team) fn acceptances(&self) -> Vec<TeamAcceptance> {
        let mut list: Vec<TeamAcceptance> = self
            .acceptances
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        list.sort_by(|first, second| first.conversation.cmp(&second.conversation));
        list
    }

    /// Records where a conversation's background acceptance stands, and tells clients. The
    /// tasks it reviews show as reviewing while it runs.
    pub(in crate::team) fn set_acceptance(&self, acceptance: TeamAcceptance) {
        let is_running = acceptance.state == TeamAcceptanceState::Running;
        let jobs = acceptance.jobs.clone();
        self.acceptances
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(acceptance.conversation.clone(), acceptance.clone());
        self.events
            .publish(Event::TeamAcceptance(Box::new(acceptance)));
        let changed: Vec<_> = {
            let mut board = self.board();
            jobs.iter()
                .filter_map(|id| {
                    let entry = board.get_mut(id)?;
                    (entry.job.reviewing != is_running).then(|| {
                        entry.job.reviewing = is_running;
                        self.view(entry)
                    })
                })
                .collect()
        };
        for job in changed {
            self.publish(job);
        }
    }
}

fn is_conversation(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_CONVERSATION_ID
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_window_shows_lapses_unless_it_says_it_again() {
        let mut watching = Watching::default();
        let start = Instant::now();
        watching.set("w1".into(), vec!["c1".into(), "c2".into()], start);
        watching.set("w2".into(), vec!["c3".into()], start);
        assert!(watching.shows("c1", start));
        assert!(watching.shows("c3", start));
        assert!(!watching.shows("c4", start));
        watching.set("w1".into(), vec!["c2".into()], start);
        assert!(
            !watching.shows("c1", start),
            "a window's list replaces its last one"
        );
        assert!(!watching.shows("c3", start + WATCH_LAPSES), "lapsed");
        watching.set("w2".into(), Vec::new(), start);
        assert!(
            !watching.shows("c3", start),
            "an empty list forgets the window"
        );
    }
}
