//! The engine a conversation chose for itself (`docs/engines.md`): kept by Claude Code's session
//! id, so that the conversation keeps it wherever it is taken up again; a sub-session and a fork
//! start with the one they come from. One that chose none follows its account's setting when it
//! begins, and goes on with what it last ran with: it never moves to another sign-in by itself.

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_proto::ApiError;
use cm_proto::chat::{ClaudeEngine, StartChat};

use super::runner::config::LaunchChoice;
use super::service::ChatService;

/// What the service needs to know of the accounts' engines.
#[async_trait]
pub(crate) trait Engines: Send + Sync {
    async fn recall(&self, instance: InstanceId, session: &str) -> Option<ClaudeEngine>;
    fn remember(&self, instance: InstanceId, session: &str, engine: Option<ClaudeEngine>);
    /// What the session, which ran before, last ran with.
    async fn last(&self, instance: InstanceId, session: &str) -> Option<ClaudeEngine>;
    fn ran(&self, instance: InstanceId, session: &str, engine: ClaudeEngine);
    /// Why a conversation of the account could not go on with `engine` (else its setting) now.
    async fn check(
        &self,
        instance: InstanceId,
        engine: Option<ClaudeEngine>,
    ) -> Result<(), ApiError>;
}

impl ChatService {
    /// The engine `start` begins with when it names none: what its parent or the session it goes
    /// on from has, else last ran with.
    pub(super) async fn inherit_engine(&self, start: &StartChat, launch: &mut LaunchChoice) {
        if start.engine.is_some() {
            return;
        }
        let instance = InstanceId::from(start.instance.as_uuid());
        let from = match (&start.parent, &start.resume) {
            (Some(parent), _) => parent,
            (None, Some(resume)) => &resume.session,
            (None, None) => return,
        };
        let from = from.to_ascii_lowercase();
        launch.engine = self.engine_of(instance, &from).await;
        launch.last_engine = self.last_engine_of(instance, &from).await;
    }

    pub(super) async fn last_engine_of(
        &self,
        instance: InstanceId,
        session: &str,
    ) -> Option<ClaudeEngine> {
        let live = self.live_session(instance, session);
        let running = live.and_then(|live| live.runner.status().borrow().running.last_engine);
        match running {
            Some(engine) => Some(engine),
            None => self.surroundings.engines.last(instance, session).await,
        }
    }

    pub(super) async fn engine_of(
        &self,
        instance: InstanceId,
        session: &str,
    ) -> Option<ClaudeEngine> {
        let live = self.live_session(instance, session);
        match live {
            Some(live) => live.runner.status().borrow().running.engine,
            None => self.surroundings.engines.recall(instance, session).await,
        }
    }
}

/// What a runner's conversation chose, kept once as its session or its choice changes.
#[derive(Default)]
pub(super) struct Remembered {
    kept: Option<(String, Option<ClaudeEngine>)>,
    ran: Option<(String, ClaudeEngine)>,
}

impl Remembered {
    /// What its `claude` last ran with, kept once as that or its session changes.
    pub(super) fn ran(
        &mut self,
        engines: &dyn Engines,
        instance: InstanceId,
        session: &str,
        engine: Option<ClaudeEngine>,
    ) {
        let Some(engine) = engine else { return };
        let is_same = self
            .ran
            .as_ref()
            .is_some_and(|(kept, ran)| kept == session && *ran == engine);
        if !is_same {
            engines.ran(instance, session, engine);
            self.ran = Some((session.to_owned(), engine));
        }
    }

    pub(super) fn offer(
        &mut self,
        engines: &dyn Engines,
        instance: InstanceId,
        session: &str,
        engine: Option<ClaudeEngine>,
    ) {
        let is_same = self
            .kept
            .as_ref()
            .is_some_and(|(kept, chosen)| kept == session && *chosen == engine);
        if is_same {
            return;
        }
        // One that never chose has nothing to keep.
        let was_chosen = self
            .kept
            .as_ref()
            .is_some_and(|(kept, chosen)| kept == session && chosen.is_some());
        if engine.is_some() || was_chosen {
            engines.remember(instance, session, engine);
        }
        self.kept = Some((session.to_owned(), engine));
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::sync::Mutex;

    use super::*;

    /// Remembers in memory; every engine may start.
    #[derive(Default)]
    pub(crate) struct Memory(pub(crate) Mutex<Vec<(String, Option<ClaudeEngine>)>>);

    #[async_trait]
    impl Engines for Memory {
        async fn recall(&self, _: InstanceId, session: &str) -> Option<ClaudeEngine> {
            self.0
                .lock()
                .unwrap()
                .iter()
                .rfind(|(kept, _)| kept == session)
                .and_then(|(_, engine)| *engine)
        }

        fn remember(&self, _: InstanceId, session: &str, engine: Option<ClaudeEngine>) {
            self.0.lock().unwrap().push((session.to_owned(), engine));
        }

        async fn last(&self, _: InstanceId, _: &str) -> Option<ClaudeEngine> {
            None
        }

        fn ran(&self, _: InstanceId, _: &str, _: ClaudeEngine) {}

        async fn check(&self, _: InstanceId, _: Option<ClaudeEngine>) -> Result<(), ApiError> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Memory;
    use super::*;

    #[test]
    fn a_choice_is_kept_once_and_one_taken_back_is_forgotten() {
        let memory = Memory::default();
        let mut remembered = Remembered::default();
        let account = InstanceId::generate();
        let mut offer = |session: &str, engine| {
            remembered.offer(&memory, account, session, engine);
        };
        offer("a", None);
        offer("a", Some(ClaudeEngine::Desktop));
        offer("a", Some(ClaudeEngine::Desktop));
        offer("b", Some(ClaudeEngine::Desktop));
        offer("b", None);
        offer("c", None);
        assert_eq!(
            *memory.0.lock().unwrap(),
            [
                ("a".to_owned(), Some(ClaudeEngine::Desktop)),
                ("b".to_owned(), Some(ClaudeEngine::Desktop)),
                ("b".to_owned(), None),
            ]
        );
    }
}
