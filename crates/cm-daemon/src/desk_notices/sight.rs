//! What the app's windows show while they are in front, as they last said (`deskNotice.setSight`):
//! nothing in sight gets a card.

use std::collections::HashMap;

use cm_proto::SetDeskSight;

use crate::connection::ConnectionId;

/// Windows one connection may speak for.
const MAX_WINDOWS: usize = 32;

/// What a card is about, for telling whether the person has it in front of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct About {
    /// The session of its conversation.
    pub(super) session: Option<String>,
    pub(super) project: Option<String>,
    pub(super) goal: Option<String>,
    /// The app tells of it in its own window, whatever that shows: every window whose
    /// connection is not after this one heard of it.
    pub(super) told_to: Option<ConnectionId>,
}

impl About {
    pub(super) fn chat(session: &str) -> Self {
        Self {
            session: Some(session.to_owned()),
            ..Self::default()
        }
    }

    /// Something that happens now, and that the app's window tells of too.
    pub(super) fn told_by_the_app() -> Self {
        Self {
            told_to: Some(ConnectionId::last()),
            ..Self::default()
        }
    }
}

#[derive(Debug, Default)]
struct Sight {
    is_front: bool,
    sessions: Vec<String>,
    project: Option<String>,
    goal: Option<String>,
}

impl Sight {
    fn shows(&self, about: &About) -> bool {
        let is_chat = about
            .session
            .as_ref()
            .is_some_and(|session| self.sessions.contains(session));
        // A page of the project without a goal shows nothing of any of them.
        let is_page =
            self.project.is_some() && self.project == about.project && self.goal == about.goal;
        is_chat || is_page
    }
}

#[derive(Debug, Default)]
pub(super) struct Sights(HashMap<ConnectionId, HashMap<String, Sight>>);

impl Sights {
    pub(super) fn set(&mut self, connection: ConnectionId, sight: SetDeskSight) {
        let windows = self.0.entry(connection).or_default();
        let is_away = !sight.is_front && sight.chats.is_empty() && sight.project.is_none();
        if is_away {
            windows.remove(&sight.window);
        } else if windows.contains_key(&sight.window) || windows.len() < MAX_WINDOWS {
            let sessions = sight.chats.into_iter().map(|chat| chat.session).collect();
            windows.insert(
                sight.window,
                Sight {
                    is_front: sight.is_front,
                    sessions,
                    project: sight.project,
                    goal: sight.goal,
                },
            );
        }
        if windows.is_empty() {
            self.0.remove(&connection);
        }
    }

    /// The connection ended; whether it had said anything.
    pub(super) fn forget(&mut self, connection: ConnectionId) -> bool {
        self.0.remove(&connection).is_some()
    }

    pub(super) fn show(&self, about: &About) -> bool {
        self.0.iter().any(|(connection, windows)| {
            let has_heard = about.told_to.is_some_and(|last| *connection <= last);
            windows
                .values()
                .any(|sight| sight.shows(about) || has_heard && sight.is_front)
        })
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{ChatRef, InstanceId};

    use super::*;

    const ONE: ConnectionId = ConnectionId::for_tests(1);
    const TWO: ConnectionId = ConnectionId::for_tests(2);

    fn sight(
        window: &str,
        session: Option<&str>,
        goal: Option<(&str, Option<&str>)>,
    ) -> SetDeskSight {
        SetDeskSight {
            window: window.to_owned(),
            is_front: false,
            chats: session
                .map(|session| ChatRef {
                    instance: InstanceId::from(uuid::Uuid::nil()),
                    session: session.to_owned(),
                })
                .into_iter()
                .collect(),
            project: goal.map(|(project, _)| project.to_owned()),
            goal: goal.and_then(|(_, goal)| goal).map(str::to_owned),
        }
    }

    fn of_goal(project: &str, goal: Option<&str>) -> About {
        About {
            project: Some(project.to_owned()),
            goal: goal.map(str::to_owned),
            ..About::default()
        }
    }

    /// Of these two connections, [`TWO`] came first.
    #[test]
    fn a_window_in_front_shows_what_it_heard_of_on_any_page() {
        let told_to = |last| About {
            told_to: Some(last),
            ..About::default()
        };
        let front = |window| SetDeskSight {
            is_front: true,
            ..sight(window, None, None)
        };
        let mut sights = Sights::default();
        sights.set(TWO, front("main"));
        assert!(sights.show(&told_to(TWO)) && sights.show(&told_to(ONE)));
        assert!(!sights.show(&About::default()));
        assert!(!sights.show(&About::chat("a")));
        sights.set(TWO, sight("main", None, None));
        assert!(!sights.show(&told_to(ONE)), "it is not in front any more");
        sights.set(TWO, sight("main", Some("a"), None));
        assert!(!sights.show(&told_to(ONE)));
        sights.set(TWO, sight("main", None, None));
        sights.set(ONE, front("main"));
        assert!(
            !sights.show(&told_to(TWO)),
            "it was opened after that, and never heard of it"
        );
    }

    #[test]
    fn a_window_shows_its_conversation_until_it_shows_another() {
        let mut sights = Sights::default();
        sights.set(ONE, sight("main", Some("a"), None));
        assert!(sights.show(&About::chat("a")));
        assert!(!sights.show(&About::chat("b")));
        sights.set(ONE, sight("main", Some("b"), None));
        assert!(!sights.show(&About::chat("a")));
        sights.set(ONE, sight("second", Some("a"), None));
        assert!(sights.show(&About::chat("a")) && sights.show(&About::chat("b")));
        sights.set(ONE, sight("main", None, None));
        assert!(
            !sights.show(&About::chat("b")),
            "it is not in front any more"
        );
        assert!(!sights.show(&About::default()));
    }

    #[test]
    fn a_goal_s_page_shows_only_itself_and_a_page_without_one_no_goal() {
        let mut sights = Sights::default();
        sights.set(ONE, sight("main", None, Some(("p", None))));
        assert!(sights.show(&of_goal("p", None)));
        assert!(!sights.show(&of_goal("p", Some("g"))));
        assert!(!sights.show(&of_goal("q", None)));
        sights.set(ONE, sight("main", None, Some(("p", Some("g")))));
        assert!(sights.show(&of_goal("p", Some("g"))));
        assert!(!sights.show(&of_goal("p", Some("h"))));
        assert!(!sights.show(&of_goal("p", None)));
    }

    #[test]
    fn what_a_connection_said_goes_with_it() {
        let mut sights = Sights::default();
        sights.set(ONE, sight("main", Some("a"), None));
        sights.set(TWO, sight("main", Some("b"), None));
        assert!(sights.forget(ONE));
        assert!(!sights.forget(ONE));
        assert!(!sights.show(&About::chat("a")) && sights.show(&About::chat("b")));
        for window in 0..=MAX_WINDOWS {
            sights.set(
                TWO,
                sight(&format!("w{window}"), Some(&format!("s{window}")), None),
            );
        }
        assert!(!sights.show(&About::chat(&format!("s{MAX_WINDOWS}"))));
    }
}
