//! An account's conversations with Google's agy in its lists, against an in-process daemon with
//! the simulated runtime: also those that somebody began in a terminal, which nobody tells of, and
//! while Linux is off; and deleting them.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;

use cm_daemon::testing::{AgyOpen, AgyPerson, AgyTalk};
use cm_model::InstanceId;
use cm_proto::chat::ChatListQuery;
use cm_proto::{
    AddProvider, ApiError, ConversationDeleted, ConversationIndex, DeleteConversation, ErrorCode,
    Event, IndexedConversation, InstanceState, RenameConversation, method,
};
use common::agy::{AGY, KEY, Work, ZOE, with_key};
use common::codex::{pass, start, status, stop, target, window};
use common::{canonical, eventually, next_event, project_dir, share};
use jiff::Timestamp;
use tempfile::TempDir;

const FIRST: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const SECOND: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const THIRD: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const LIST: &str = "list";

/// An account whose agy somebody is signed in to, with a folder.
struct Given {
    work: Work,
    folder: TempDir,
    project: String,
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_798_000_000 + seconds).unwrap()
}

fn is_told(event: &Event, id: InstanceId) -> bool {
    matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == id)
}

fn conversation<'a>(index: &'a ConversationIndex, session: &str) -> &'a IndexedConversation {
    let mut listed = index.conversations.iter();
    listed.find(|listed| listed.session == session).unwrap()
}

impl Given {
    async fn new() -> Self {
        Self::of(Work::signed_in(ZOE).await).await
    }

    async fn of(work: Work) -> Self {
        let folder = project_dir();
        share(&work.window, folder.path(), work.id).await;
        let project = canonical(folder.path()).to_str().unwrap().to_owned();
        Self {
            work,
            folder,
            project,
        }
    }

    /// One in the project, begun and last spoken in so many seconds after the others.
    fn talk(&self, id: &str, seconds: i64) -> AgyTalk {
        AgyTalk {
            id: id.into(),
            cwd: self.project.clone(),
            words: Some("Fix the login page\nand its tests".into()),
            created_at: at(seconds),
            updated_at: at(seconds + 30),
            ..AgyTalk::default()
        }
    }

    /// Somebody spoke in it in a terminal, which nothing tells.
    fn has(&self, id: &str, seconds: i64) {
        self.work.guest().put_conversation(self.talk(id, seconds));
    }

    async fn index(&self) -> ConversationIndex {
        let asked = target(self.work.id);
        let index = self.work.window.call::<method::ConversationsIndex>(asked);
        index.await.unwrap()
    }

    async fn listed(&self) -> Vec<String> {
        let listed = self.index().await.conversations.into_iter();
        listed.map(|one| one.session).collect()
    }

    async fn until_listed(&self, expected: &[&str]) {
        eventually(|| async { self.listed().await == expected }).await;
    }

    async fn delete(&self, id: &str) -> Result<ConversationDeleted, ApiError> {
        let asked = DeleteConversation {
            instance: self.work.id.to_string(),
            session: id.into(),
            stop: false,
        };
        let deleted = self.work.window.call::<method::ConversationsDelete>(asked);
        deleted.await
    }

    /// Something is kept of it here, as of one that was open in the app.
    fn copy(&self, id: &str) -> PathBuf {
        let account = self.work.daemon.paths.instance_dir(self.work.id);
        let copy = account.join("agy-conversations").join(id);
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::write(copy.join("said.jsonl"), "words").unwrap();
        copy
    }

    fn times_asked(&self) -> usize {
        let asked = self.work.guest().take_asked();
        asked.iter().filter(|asked| *asked == LIST).count()
    }
}

#[tokio::test]
async fn one_from_a_terminal_is_listed_with_its_own_times_and_while_linux_is_off() {
    let given = Given::new().await;
    let (work, project) = (&given.work, given.project.as_str());
    let guest = work.guest();
    guest.put_conversation(AgyTalk {
        cwd: format!("{project}/.claude/worktrees/login"),
        ..given.talk(FIRST, 60)
    });
    guest.put_conversation(AgyTalk {
        cwd: "/home/user/notes".into(),
        title: Some("Notes".into()),
        ..given.talk(SECOND, 0)
    });
    guest.put_conversation(AgyTalk {
        is_unlisted: true,
        ..given.talk(THIRD, 90)
    });
    let hears = window(&work.daemon).await;
    let mut events = hears.subscribe(None).await.unwrap();
    given.index().await;
    next_event(&mut events, |event| is_told(event, work.id)).await;
    let running = given.index().await;
    assert_eq!(given.listed().await, [FIRST, SECOND]);
    let first = conversation(&running, FIRST);
    assert_eq!(first.provider, AGY);
    assert_eq!(first.project, project);
    assert_eq!(first.worktree.as_deref(), Some("login"));
    assert_eq!(first.title, None);
    assert_eq!(first.prompt.as_deref(), Some("Fix the login page"));
    assert_eq!(first.created_at, Some(at(60)));
    assert_eq!(first.updated_at, at(90));
    let second = conversation(&running, SECOND);
    assert_eq!(second.title.as_deref(), Some("Notes"));
    assert!(!second.is_title_custom, "agy made it up");

    stop(&work.window, work.id).await;
    assert_eq!(given.index().await.conversations, running.conversations);
    let Given { work, folder, .. } = given;
    let again = work.restart().await;
    let asked = again
        .window
        .call::<method::ConversationsIndex>(target(again.id));
    assert_eq!(asked.await.unwrap().conversations, running.conversations);
    let now = status(&again.window, again.id).await;
    assert_eq!(now.state, InstanceState::Stopped, "looking starts nothing");
    again.daemon.stop().await;
    drop(folder);
}

#[tokio::test]
async fn whoever_goes_on_looking_sees_what_a_terminal_does() {
    let given = Given::new().await;
    given.has(FIRST, 0);
    given.until_listed(&[FIRST]).await;
    given.has(SECOND, 60);
    given.times_asked();
    for _ in 0..5 {
        given.index().await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(given.times_asked(), 0, "it was read a moment ago");
    pass(2).await;
    given.until_listed(&[SECOND, FIRST]).await;

    // agy itself starts only where something changed.
    given.times_asked();
    for _ in 0..3 {
        pass(2).await;
        given.index().await;
    }
    assert_eq!(given.times_asked(), 0);

    given.work.guest().drop_conversation(FIRST);
    pass(2).await;
    given.until_listed(&[SECOND]).await;
    given.work.daemon.stop().await;
}

/// Forgetting one takes it out of the list, and in a month what is kept of it.
#[tokio::test]
async fn while_its_files_are_out_of_reach_nothing_is_forgotten() {
    let given = Given::new().await;
    given.has(FIRST, 0);
    given.until_listed(&[FIRST]).await;
    let copy = given.copy(FIRST);
    let guest = given.work.guest();
    guest.hold_files(true);
    // Something changed as well, so that it is looked at again.
    given.has(SECOND, 60);
    for _ in 0..3 {
        pass(2).await;
        assert_eq!(given.listed().await, [FIRST]);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(!copy.join("unlisted").exists());
    guest.hold_files(false);
    pass(2).await;
    given.until_listed(&[SECOND, FIRST]).await;
    // One that is known to be gone is forgotten.
    guest.drop_conversation(FIRST);
    pass(2).await;
    given.until_listed(&[SECOND]).await;
    eventually(|| async { copy.join("unlisted").exists() }).await;
    given.work.daemon.stop().await;
}

/// Nothing may be asked for whoever Google switched off, and signed out agy lists nothing.
#[tokio::test]
async fn while_nobody_is_signed_in_the_last_list_stays() {
    let given = Given::of(Work::with_key().await).await;
    given.has(FIRST, 0);
    given.until_listed(&[FIRST]).await;
    given.work.ask::<method::ProviderSignOut>().await.unwrap();
    given.has(SECOND, 60);
    given.times_asked();
    pass(2).await;
    assert_eq!(given.listed().await, [FIRST]);
    assert_eq!(given.times_asked(), 0);
    given.work.sign_in(with_key(KEY, None)).await.unwrap();
    given.until_listed(&[SECOND, FIRST]).await;
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn they_are_among_the_recent_ones() {
    let given = Given::new().await;
    given.has(FIRST, 0);
    given.until_listed(&[FIRST]).await;
    stop(&given.work.window, given.work.id).await;
    let recent = given
        .work
        .window
        .call::<method::ChatList>(ChatListQuery::default());
    let recent = recent.await.unwrap().recent;
    let [first] = recent.as_slice() else {
        panic!("there is one: {recent:?}");
    };
    assert_eq!(first.chat.session, FIRST);
    assert_eq!(first.provider, cm_proto::chat::Provider::Antigravity);
    assert_eq!(first.title, "Fix the login page");
    assert_eq!(first.project, given.project);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn they_go_with_the_accounts_agy_and_come_back_with_it() {
    let given = Given::new().await;
    given.has(FIRST, 0);
    given.until_listed(&[FIRST]).await;
    given.work.remove(false).await.unwrap();
    assert!(given.listed().await.is_empty());
    let recent = given
        .work
        .window
        .call::<method::ChatList>(ChatListQuery::default());
    assert!(recent.await.unwrap().recent.is_empty());
    let guest = given.work.guest();
    assert_eq!(guest.conversations(), [FIRST], "they were to stay");
    let asked = AddProvider {
        instance: given.work.id.to_string(),
        provider: AGY,
    };
    let added = given.work.window.call::<method::InstanceAddProvider>(asked);
    added.await.unwrap();
    // Before anybody signed in again.
    assert_eq!(given.listed().await, [FIRST]);
    guest.set_person(AgyPerson::Account(ZOE.into()));
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn a_deleted_one_is_gone_there_and_here() {
    let given = Given::new().await;
    let guest = given.work.guest();
    given.has(FIRST, 0);
    given.has(SECOND, 60);
    given.until_listed(&[SECOND, FIRST]).await;
    let (gone, stays) = (given.copy(FIRST), given.copy(SECOND));
    let asked = RenameConversation {
        instance: given.work.id.to_string(),
        session: FIRST.into(),
        title: Some("Login".into()),
    };
    let renamed = given.work.window.call::<method::ConversationsRename>(asked);
    let labels = renamed.await.unwrap().labels;
    assert_eq!(labels[0].title.as_deref(), Some("Login"));

    assert_eq!(given.delete(FIRST).await.unwrap().removed, 1);
    assert_eq!(given.listed().await, [SECOND]);
    assert_eq!(guest.conversations(), [SECOND]);
    assert!(!gone.exists() && stays.exists());
    let labels = given
        .work
        .window
        .call::<method::ConversationsLabels>(target(given.work.id));
    assert!(labels.await.unwrap().labels.is_empty());
    let again = given.delete(FIRST).await.unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_somebody_has_open_there_is_not_deleted() {
    let given = Given::new().await;
    let guest = given.work.guest();
    given.has(FIRST, 0);
    given.until_listed(&[FIRST]).await;
    let copy = given.copy(FIRST);
    // By another program than a terminal's nothing of a terminal is said.
    for (in_terminal, place) in [(true, "terminal"), (false, "elsewhere")] {
        let open = AgyOpen {
            in_terminal,
            elsewhere: !in_terminal,
        };
        guest.open_conversation(FIRST, open);
        let refused = given.delete(FIRST).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ConversationInUse);
        assert_eq!(refused.param("place"), Some(place));
        assert_eq!(given.listed().await, [FIRST]);
        assert_eq!(guest.conversations(), [FIRST]);
        assert!(copy.exists());
    }
    guest.open_conversation(FIRST, AgyOpen::default());
    given.delete(FIRST).await.unwrap();
    assert!(given.listed().await.is_empty() && guest.conversations().is_empty());
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_deleted_while_linux_is_off_goes_when_it_runs() {
    let given = Given::new().await;
    for (id, seconds) in [(FIRST, 0), (SECOND, 60), (THIRD, 120)] {
        given.has(id, seconds);
    }
    given.until_listed(&[THIRD, SECOND, FIRST]).await;
    stop(&given.work.window, given.work.id).await;
    let copy = given.copy(FIRST);
    given.delete(FIRST).await.unwrap();
    given.delete(SECOND).await.unwrap();
    assert!(!copy.exists(), "what was kept here goes at once");
    assert_eq!(given.listed().await, [THIRD]);
    assert_eq!(given.work.guest().conversations().len(), 3);

    // Another daemon has to know of it too.
    let Given {
        work,
        folder,
        project,
    } = given;
    let work = work.restart().await;
    let given = Given {
        work,
        folder,
        project,
    };
    assert_eq!(given.listed().await, [THIRD]);
    let guest = given.work.guest();
    // Somebody takes one of them up in a terminal before it could go.
    let open = AgyOpen {
        in_terminal: true,
        elsewhere: false,
    };
    guest.open_conversation(SECOND, open);
    start(&given.work.window, given.work.id).await;
    eventually(|| async { guest.conversations() == [SECOND, THIRD] }).await;
    given.until_listed(&[THIRD, SECOND]).await;
    given.work.daemon.stop().await;
}

/// Linux goes off, or agy takes for ever: it is off the list, and the next start finishes it.
#[tokio::test]
async fn one_that_is_cut_off_is_finished_by_the_next_start() {
    let given = Given::new().await;
    let guest = given.work.guest();
    given.has(FIRST, 0);
    given.until_listed(&[FIRST]).await;
    guest.hold_cleaning(true);
    given.delete(FIRST).await.unwrap();
    assert!(given.listed().await.is_empty());
    assert_eq!(guest.conversations(), [FIRST]);
    pass(2).await;
    assert!(given.listed().await.is_empty(), "agy lists it still");
    guest.hold_cleaning(false);
    stop(&given.work.window, given.work.id).await;
    start(&given.work.window, given.work.id).await;
    eventually(|| async { guest.conversations().is_empty() }).await;
    given.work.daemon.stop().await;
}
