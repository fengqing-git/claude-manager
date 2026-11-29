//! Keeps the lists clients look at current: every few seconds the list of each account a client
//! asked for in the last ten minutes is built again (cheap: what did not change is remembered),
//! and `conversations.indexChanged` is sent at once when conversations came, went, were retitled,
//! moved or were taken up interactively, and at most every 20 seconds when only times or what is
//! open changed.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_model::InstanceId;
use cm_proto::{ConversationIndex, ConversationStart, IndexedConversation};

use crate::daemon::Daemon;

/// How long after a client last asked for an account's list it is kept current.
const WATCH_FOR: Duration = Duration::from_secs(10 * 60);
const EVERY: Duration = Duration::from_secs(4);
/// Least time between two events that only say times or what is open changed.
const DETAILS_EVERY: Duration = Duration::from_secs(20);

/// What clients of one account's list were told.
#[derive(Debug, Default)]
pub(super) struct Watched {
    until: Option<Instant>,
    told: Option<Fingerprint>,
    details_told_at: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fingerprint {
    /// Which conversations and folders there are, and how they read.
    structure: u64,
    /// When they changed, and which are open.
    details: u64,
}

impl Watched {
    /// A client got `index`: keep it current for a while.
    pub(super) fn requested(&mut self, index: &ConversationIndex, now: Instant) {
        self.until = Some(now + WATCH_FOR);
        self.told = Some(fingerprint(index));
    }

    /// Clients were told to read the list again, so the next list is what they have.
    pub(super) fn forget_told(&mut self) {
        self.told = None;
    }

    pub(super) fn is_watched(&self, now: Instant) -> bool {
        self.until.is_some_and(|until| now < until)
    }

    /// Whether clients should hear that the list is now `index`.
    fn should_tell(&mut self, index: &ConversationIndex, now: Instant) -> bool {
        let found = fingerprint(index);
        let Some(told) = self.told else {
            self.told = Some(found);
            return false;
        };
        let is_due = found.structure != told.structure
            || (found.details != told.details
                && self
                    .details_told_at
                    .is_none_or(|at| now.saturating_duration_since(at) >= DETAILS_EVERY));
        if is_due {
            self.told = Some(found);
            self.details_told_at = Some(now);
        }
        is_due
    }
}

fn fingerprint(index: &ConversationIndex) -> Fingerprint {
    let mut structure = DefaultHasher::new();
    let mut details = DefaultHasher::new();
    index.source.hash(&mut structure);
    index.is_arranged.hash(&mut structure);
    let mut projects: Vec<(&str, bool)> = index
        .projects
        .iter()
        .map(|project| (project.path.as_str(), project.is_linux_only))
        .collect();
    projects.sort_unstable();
    projects.hash(&mut structure);
    let mut conversations: Vec<&IndexedConversation> = index.conversations.iter().collect();
    conversations.sort_unstable_by(|first, second| first.session.cmp(&second.session));
    for conversation in conversations {
        (
            &conversation.session,
            &conversation.project,
            &conversation.cwd,
            &conversation.worktree,
            &conversation.title,
            conversation.is_title_custom,
            &conversation.prompt,
            conversation.is_paste_only,
            conversation.is_headless,
            &conversation.parent,
            &conversation.given_title,
        )
            .hash(&mut structure);
        match &conversation.origin {
            None => 0_u8.hash(&mut structure),
            Some(ConversationStart::Computer) => 1_u8.hash(&mut structure),
            Some(ConversationStart::Account { instance }) => (2_u8, instance).hash(&mut structure),
        }
        (
            &conversation.session,
            conversation.updated_at,
            conversation.created_at,
            conversation.is_open,
        )
            .hash(&mut details);
    }
    index.is_partial.hash(&mut details);
    Fingerprint {
        structure: structure.finish(),
        details: details.finish(),
    }
}

/// Keeps the watched lists current until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        loop {
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            let shutdown = daemon.shutdown.clone();
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = refresh(&daemon) => {}
            }
            drop(daemon);
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(EVERY) => {}
            }
        }
    });
}

async fn refresh(daemon: &Daemon) {
    let ids: Vec<InstanceId> = daemon
        .instances
        .all_with_ids()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let indexes = &daemon.conversation_index;
    indexes.keep_only(&ids);
    for id in indexes.watched(Instant::now()) {
        let Ok(Some(instance)) = daemon.store.call(move |store| store.instance(id)).await else {
            continue;
        };
        let state = indexes.account(id);
        match super::build(daemon, &instance, &state).await {
            Ok(index) => {
                if state.watch().should_tell(&index, Instant::now()) {
                    tracing::debug!(instance = %id, "an account's conversation list changed");
                    daemon
                        .events
                        .publish(cm_proto::Event::ConversationIndexChanged(
                            cm_proto::ConversationIndexChanged { instance: id },
                        ));
                }
            }
            Err(error) => {
                tracing::debug!(instance = %id, code = %error.code, "could not refresh a conversation list");
            }
        }
    }
    indexes.folders.forget_unused(WATCH_FOR, Instant::now());
}

#[cfg(test)]
mod tests {
    use cm_proto::{ConversationIndexSource, IndexedProject};
    use jiff::Timestamp;

    use super::*;

    fn index(title: &str, updated_at: i64, is_open: bool) -> ConversationIndex {
        headless_index(title, updated_at, is_open, false)
    }

    fn headless_index(
        title: &str,
        updated_at: i64,
        is_open: bool,
        is_headless: bool,
    ) -> ConversationIndex {
        let at = Timestamp::from_millisecond(updated_at).unwrap();
        ConversationIndex {
            instance: InstanceId::generate(),
            source: ConversationIndexSource::Live,
            projects: vec![IndexedProject {
                path: "/a".into(),
                is_linux_only: false,
                updated_at: at,
                conversations: 1,
            }],
            conversations: vec![IndexedConversation {
                session: "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f".into(),
                project: "/a".into(),
                cwd: "/a".into(),
                worktree: None,
                title: Some(title.into()),
                is_title_custom: false,
                prompt: None,
                is_paste_only: false,
                created_at: None,
                updated_at: at,
                parent: None,
                given_title: None,
                origin: None,
                is_open,
                is_headless,
            }],
            is_arranged: false,
            is_partial: false,
            read_at: at,
        }
    }

    #[test]
    fn new_titles_are_told_at_once_and_new_times_now_and_then() {
        let start = Instant::now();
        let mut watched = Watched::default();
        watched.requested(&index("A", 1, false), start);
        assert!(watched.is_watched(start));
        assert!(!watched.is_watched(start + WATCH_FOR));
        assert!(!watched.should_tell(&index("A", 1, false), start));
        assert!(watched.should_tell(&index("B", 1, false), start));
        assert!(
            !watched.should_tell(&index("B", 2, true), start + Duration::from_secs(4)),
            "times changed just after an event"
        );
        assert!(
            watched.should_tell(&index("B", 3, true), start + DETAILS_EVERY),
            "and are told a while later"
        );
        assert!(watched.should_tell(&index("C", 3, true), start + DETAILS_EVERY));
        // After clients were told to read it again, the next list is what they have.
        watched.forget_told();
        assert!(!watched.should_tell(&index("D", 9, false), start + DETAILS_EVERY * 2));
        assert!(!watched.should_tell(&index("D", 9, false), start + DETAILS_EVERY * 3));
    }

    #[test]
    fn a_headless_conversation_taken_up_interactively_is_told_at_once() {
        let start = Instant::now();
        let mut watched = Watched::default();
        watched.requested(&headless_index("A", 1, false, true), start);
        assert!(!watched.should_tell(&headless_index("A", 1, false, true), start));
        assert!(watched.should_tell(&index("A", 1, false), start));
    }
}
