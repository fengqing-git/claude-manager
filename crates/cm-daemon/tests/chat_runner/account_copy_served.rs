//! A conversation another account started goes on in a copy for this one (docs/cross-account.md),
//! through the daemon's runner, its links and its lists. To the person the copy is the
//! conversation: its title, project, pin, sub-sessions and shared notes are there at once, and
//! after the app is opened again. The original stays to be read, with nothing under it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::{ChatWatch, ChatWatchItem};
use cm_proto::chat::{ChatListEntry, ChatListQuery, ChatOpened, ChatRef, ChatSnapshot};
use cm_proto::{ViewerPlace, method};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::account_copy_desk::{
    CLOSED, COPY, DESK, Desk, FIRST_WORDS, LATER_COPY, MADE_TITLE, OPEN, OPEN_COPY, OPEN_WORDS,
    OWN_TITLE, Open, refuses_copies, turn_start, went_on_only,
};
use crate::common::canonical;
use crate::record_gone_served::args_of;
use crate::served::{eventually, next, until};
use crate::support::{NEXT, file_until};

/// One the desk itself may be a sub-session of.
const ABOVE: &str = "094e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// Long enough for anything that should not happen to have happened.
const QUIET: Duration = Duration::from_millis(1500);

pub fn notes(group: &str) -> Option<String> {
    Some(group.to_owned())
}

async fn takes_the_desks_place(desk: &Desk, copy: &str) {
    has_the_desks_place(desk, copy, &[OPEN, CLOSED]).await;
}

/// Listed, pinned and with its sub-sessions, `copy` is what the desk was, which is there still.
async fn has_the_desks_place(desk: &Desk, copy: &str, sub_sessions: &[&str]) {
    let (now, original) = (desk.listed(copy).await, desk.listed(DESK).await);
    assert_eq!(now.title.as_deref(), Some(OWN_TITLE));
    assert!(now.is_title_custom);
    assert_eq!((&now.project, &now.cwd), (&original.project, &original.cwd));
    assert_eq!(now.parent, original.parent);
    assert_eq!(desk.children(copy).await, sub_sessions);
    assert_eq!(desk.pinned().await, [copy]);

    assert_eq!(original.title.as_deref(), Some(OWN_TITLE));
    assert!(desk.children(DESK).await.is_empty());
}

/// The Claude of `chat` asks its sub-session `child`, which it knows as `known`, and answers the
/// report that comes back.
pub async fn talk(desk: &Desk, chat: &Open, (child, known): (&Open, &str), about: &str) {
    let (own, its) = (desk.now(chat).await.session, desk.now(child).await.session);
    let (before, asked) = (desk.given(child).len(), format!("How far is {about}?"));
    assert!(desk.tells(chat, known, &asked).await);
    eventually(|| async { desk.given(child).len() > before }).await;
    let message = desk.given(child).pop().unwrap();
    assert!(message.contains(&asked), "{message}");

    let (before, reply) = (desk.given(chat).len(), format!("Done with {about}."));
    desk.turn(child, &its, message.trim_end(), &reply);
    eventually(|| async { desk.given(chat).len() > before }).await;
    let report = desk.given(chat).pop().unwrap();
    assert!(report.contains(&reply), "{report}");
    let answer = format!("So much for {about}.");
    desk.turn(chat, &own, report.trim_end(), &answer);
    desk.until_answered(chat, &answer).await;
}

/// The desk and the sub-session are opened in `order`, by the sessions they are in now.
async fn open_both(desk: &mut Desk, order: [&str; 2], now: [&str; 2]) -> (Open, Open) {
    let mut chats = [None, None];
    for session in order {
        let which = usize::from(session != DESK);
        chats[which] = Some(desk.open(now[which]).await);
    }
    let [chat, child] = chats.map(Option::unwrap);
    (chat, child)
}

/// The desk's copy in `chat` and the sub-session in `child` are to each other what the desk and
/// that were: listed, to their Claudes, and by the notes they share.
async fn are_one_group(desk: &Desk, (chat, child): (&Open, &Open), listed: &[&str], about: &str) {
    has_the_desks_place(desk, COPY, listed).await;
    let shared = (vec![OPEN.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(chat).await, shared);
    eventually(|| async { desk.notes_of(chat, COPY) == [DESK] }).await;
    talk(desk, chat, (child, OPEN), about).await;
    has_the_desks_place(desk, COPY, listed).await;
}

/// They stay so once the app is opened again, with the tabs there were, and once those are
/// closed too and all is opened from the list.
async fn stays_one_group(desk: Desk, order: [&str; 2], now: [&str; 2], listed: &[&str]) {
    let mut desk = desk.restart().await;
    has_the_desks_place(&desk, COPY, listed).await;
    let (chat, child) = open_both(&mut desk, order, now).await;
    are_one_group(&desk, (&chat, &child), listed, "the notes").await;

    desk.close_tabs().await;
    let (chat, child) = open_both(&mut desk, order, now).await;
    are_one_group(&desk, (&chat, &child), listed, "the tests").await;
    // So does the one that was closed all the time.
    desk.open(CLOSED).await;
    let shared = (vec![OPEN.to_owned(), CLOSED.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(&chat).await, shared);
    desk.stop().await;
}

async fn goes_along(order: [&str; 2]) {
    let mut desk = Desk::start().await;
    let mut chats = [None, None];
    for session in order {
        chats[usize::from(session != DESK)] = Some(match session {
            DESK => desk.open_asked(DESK).await,
            session => desk.open(session).await,
        });
    }
    let [chat, child] = chats.map(Option::unwrap);
    let shared = (vec![OPEN.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(&chat).await, shared);

    desk.copies(&chat, DESK, COPY).await;
    are_one_group(&desk, (&chat, &child), &[OPEN, CLOSED], "the build").await;
    stays_one_group(desk, order, [COPY, OPEN], &[OPEN, CLOSED]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_goes_along_with_a_sub_session_opened_before_the_desk() {
    goes_along([OPEN, DESK]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_goes_along_with_a_sub_session_opened_after_the_desk() {
    goes_along([DESK, OPEN]).await;
}

/// The other account started the sub-session too, which so goes on in a copy of its own. The
/// desk's Claude knows it by the id it always had.
async fn both_go_along(order: [&str; 2]) {
    let mut desk = Desk::start().await;
    let mut chats = [None, None];
    for session in order {
        let which = usize::from(session != DESK);
        let chat = desk.open_asked(session).await;
        let copy = [COPY, OPEN_COPY][which];
        desk.copies(&chat, session, copy).await;
        chats[which] = Some(chat);
    }
    let [chat, child] = chats.map(Option::unwrap);
    let listed = [OPEN, CLOSED, OPEN_COPY];
    let copy = desk.listed(OPEN_COPY).await;
    assert_eq!(copy.title.as_deref(), Some(OPEN_WORDS));
    eventually(|| async { desk.notes_of(&child, OPEN_COPY) == [DESK] }).await;
    are_one_group(&desk, (&chat, &child), &listed, "the build").await;
    stays_one_group(desk, order, [COPY, OPEN_COPY], &listed).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sub_session_copied_before_the_desk_stays_its_sub_session() {
    both_go_along([OPEN, DESK]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sub_session_copied_after_the_desk_stays_its_sub_session() {
    both_go_along([DESK, OPEN]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_copy_starts_shares_the_notes_there_were() {
    let mut desk = Desk::start().await;
    let chat = desk.open_copied().await;
    let (child, group) = desk.starts_one(&chat).await;
    assert_eq!(group, DESK);
    eventually(|| async { desk.notes_of(&child, &child.chat.session) == [DESK] }).await;
    let mut children = [OPEN.to_owned(), CLOSED.to_owned(), child.chat.session];
    children.sort();
    assert_eq!(desk.children(COPY).await, children);

    // The original finds them still, should the person open it again.
    let mut desk = desk.restart().await;
    desk.close_tabs().await;
    let alone = desk.open(OPEN).await;
    assert_eq!(desk.sub_sessions(&alone).await.1, notes(DESK));
    for session in [COPY, DESK] {
        let chat = desk.open(session).await;
        let (child, group) = desk.starts_one(&chat).await;
        assert_eq!(group, DESK, "{session}");
        eventually(|| async { desk.notes_of(&child, &child.chat.session) == [DESK] }).await;
    }
    desk.stop().await;
}

/// The conversations the list gives as gone on from in the copy, which is open.
async fn gone_on_from(desk: &Desk) -> Vec<String> {
    let list = desk
        .served
        .app
        .call::<method::ChatList>(ChatListQuery::default());
    let mut live = list.await.unwrap().live.into_iter();
    live.find(|entry| entry.chat.session == COPY)
        .unwrap()
        .previous
}

/// The original is a conversation of its own from then on, open beside the copy or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_original_starts_later_is_its_own() {
    let mut desk = Desk::start().await;
    desk.open_copied().await;
    desk.close_tabs().await;
    let copy = desk.open(COPY).await;
    starts_its_own_beside(desk, copy).await;
}

/// So it is beside the tab that it was copied in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_original_starts_beside_the_tab_it_was_in_is_its_own() {
    let mut desk = Desk::start().await;
    let copy = desk.open_copied().await;
    starts_its_own_beside(desk, copy).await;
}

async fn starts_its_own_beside(mut desk: Desk, copy: Open) {
    assert_eq!(gone_on_from(&desk).await, [DESK]);
    let original = desk.open(DESK).await;
    assert!(gone_on_from(&desk).await.is_empty(), "it is not over");
    let (child, _) = desk.starts_one(&original).await;
    let session = child.chat.session.clone();
    eventually(|| async { !desk.given(&child).is_empty() }).await;
    let task = desk.given(&child).pop().unwrap();
    desk.turn(&child, &session, task.trim_end(), "All links work.");
    eventually(|| async { !desk.given(&original).is_empty() }).await;
    assert!(desk.given(&original)[0].contains("All links work."));
    assert!(desk.given(&copy).is_empty());

    assert_eq!(desk.children(DESK).await, [session.as_str()]);
    assert_eq!(desk.sub_sessions(&original).await.0, [session]);
    assert_eq!(desk.children(COPY).await, [OPEN, CLOSED]);
    assert!(desk.sub_sessions(&copy).await.0.is_empty());
    desk.stop().await;
}

/// What waits for the one is no matter of the other: neither takes it along, whichever way the
/// conversation went on from the original.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_for_the_original_stays_beside_what_waits_for_what_went_on() {
    for goes_on_as in [COPY, NEXT] {
        let mut desk = Desk::start().await;
        let child = desk.open(OPEN).await;
        let gone_on = if goes_on_as == COPY {
            desk.open_copied().await
        } else {
            let chat = desk.open(DESK).await;
            desk.clears(&chat, NEXT).await;
            chat
        };
        eventually(|| async { desk.children(goes_on_as).await.contains(&OPEN.to_owned()) }).await;
        let original = desk.open(DESK).await;
        let (own, _) = desk.starts_one(&original).await;
        has_a_report_waiting(&desk, (&original, DESK), &own).await;
        has_a_report_waiting(&desk, (&gone_on, goes_on_as), &child).await;
        tokio::time::sleep(QUIET).await;
        for (session, child) in [(DESK, &*own.chat.session), (goes_on_as, OPEN)] {
            let kept = std::fs::read_to_string(waiting(&desk, session)).unwrap();
            assert!(kept.contains(child), "{kept}");
        }
        desk.stop().await;
    }
}

/// The title of the tab once Claude Code's own for `session` was read in its record.
async fn title_with(desk: &Desk, chat: &Open, session: &str, title: &str, expected: &str) {
    desk.reads_title(chat, session, title).await;
    eventually(|| async {
        let now = desk.stands(chat).await;
        now.is_some_and(|now| now.title == expected)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_copy_goes_by_the_title_there_was_until_the_person_gives_it_another() {
    // The person never gave the desk one: it goes by its first words, and by nobody's `(Branch)`.
    let mut desk = Desk::bare().await;
    desk.record(DESK, FIRST_WORDS, None);
    let chat = desk.open_copied().await;
    let copy = desk.listed(COPY).await;
    assert_eq!(copy.title.as_deref(), Some(FIRST_WORDS));
    assert!(!copy.is_title_custom);
    title_with(&desk, &chat, COPY, MADE_TITLE, FIRST_WORDS).await;

    desk.renamed(COPY, "My own");
    let copy = desk.listed(COPY).await;
    assert_eq!(copy.title.as_deref(), Some("My own"));
    assert!(copy.is_title_custom);
    title_with(&desk, &chat, COPY, "My own", "My own").await;
    desk.stop().await;

    // Given with `/rename`.
    let mut desk = Desk::start().await;
    let chat = desk.open_copied().await;
    title_with(&desk, &chat, COPY, MADE_TITLE, OWN_TITLE).await;
    let desk = desk.restart().await;
    assert_eq!(recent(&desk, COPY).await.title, OWN_TITLE);
    assert_eq!(read(&desk, COPY).await.title, OWN_TITLE);
    desk.stop().await;

    // Given in the app, which both have from then on, each its own.
    let mut desk = Desk::start().await;
    desk.call(DESK, "Desk in the app").await;
    desk.open_copied().await;
    let (before, after) = ("Desk in the app", "Desk of the release");
    assert_eq!(called(&desk, DESK).await.as_deref(), Some(before));
    assert_eq!(called(&desk, COPY).await.as_deref(), Some(before));
    desk.call(COPY, after).await;
    assert_eq!(called(&desk, DESK).await.as_deref(), Some(before));
    assert_eq!(called(&desk, COPY).await.as_deref(), Some(after));
    desk.stop().await;
}

/// The title the person gave `session` in the app.
pub async fn called(desk: &Desk, session: &str) -> Option<String> {
    let mut labels = desk.labels().await.into_iter();
    labels.find(|label| label.session == session)?.title
}

fn chat_of(desk: &Desk, session: &str) -> ChatRef {
    let chat = json!({"instance": desk.instance.to_string(), "session": session});
    serde_json::from_value(chat).unwrap()
}

/// `session` as a phone's list has it once it is not open.
async fn recent(desk: &Desk, session: &str) -> ChatListEntry {
    let list = desk.served.app.call::<method::ChatList>(ChatListQuery {
        instance: Some(chat_of(desk, session).instance),
        ..ChatListQuery::default()
    });
    let mut recent = list.await.unwrap().recent.into_iter();
    recent.find(|entry| entry.chat.session == session).unwrap()
}

/// `session` read from its record while nothing runs it.
async fn read(desk: &Desk, session: &str) -> ChatSnapshot {
    let chat = chat_of(desk, session);
    let mut tab = desk.served.watch(&chat, "main", ViewerPlace::Tab).await;
    match next(&mut tab).await {
        ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) => *snapshot,
        other => panic!("a snapshot: {other:?}"),
    }
}

/// After a compaction the copy holds only what came since, and so begins where the work was then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_that_begins_in_a_folder_below_stays_in_the_project() {
    let mut desk = Desk::start().await;
    let below = Path::new(&desk.project).join("apps/web");
    std::fs::create_dir_all(&below).unwrap();
    let chat = desk.open_asked(DESK).await;
    desk.record_copy(DESK, COPY, below.to_str().unwrap());
    desk.goes_on(&chat, DESK, COPY).await;
    takes_the_desks_place(&desk, COPY).await;
    let index = desk.index().await;
    let projects: Vec<&str> = index.projects.iter().map(|one| &*one.path).collect();
    assert_eq!(projects, [desk.listed(DESK).await.project]);

    let desk = desk.restart().await;
    takes_the_desks_place(&desk, COPY).await;
    let (copy, original) = (recent(&desk, COPY).await, recent(&desk, DESK).await);
    assert_eq!(
        (copy.project, copy.worktree),
        (original.project, original.worktree)
    );
    assert_eq!(read(&desk, COPY).await.cwd, desk.project);
    desk.stop().await;
}

/// The person changes accounts a second time, perhaps back to the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copied_again_the_last_copy_has_it_all() {
    let mut desk = Desk::start().await;
    desk.open_copied().await;
    let mut desk = desk.restart().await;
    let child = desk.open(OPEN).await;
    let chat = desk.open_asked(COPY).await;
    desk.copies(&chat, COPY, LATER_COPY).await;
    takes_the_desks_place(&desk, LATER_COPY).await;
    assert!(desk.children(COPY).await.is_empty());
    assert_eq!(desk.listed(COPY).await.title.as_deref(), Some(OWN_TITLE));
    let shared = (vec![OPEN.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(&chat).await, shared);
    assert_eq!(desk.notes_of(&chat, LATER_COPY), [DESK]);
    talk(&desk, &chat, (&child, OPEN), "the build").await;

    let mut desk = desk.restart().await;
    takes_the_desks_place(&desk, LATER_COPY).await;
    opened_from_the_list_it_finds_the_notes(&mut desk, LATER_COPY).await;
    desk.stop().await;
}

async fn opened_from_the_list_it_finds_the_notes(desk: &mut Desk, copy: &str) {
    desk.close_tabs().await;
    let chat = desk.open(copy).await;
    assert_eq!(desk.starts_one(&chat).await.1, DESK);
}

/// The same without closing the tab: the person signs in to the next account, and Claude Code
/// is started again in it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copied_again_in_the_same_tab_the_last_copy_has_it_all() {
    let mut desk = Desk::start().await;
    let chat = desk.open_copied().await;
    let chat = desk.starts_again(chat).await;
    let args = args_of(&desk.served, chat.run).await;
    assert!(
        args.ends_with(&["--resume".into(), COPY.into()]),
        "{args:?}"
    );
    desk.asks_whose(&chat).await;
    desk.is_up(&chat, COPY).await;
    desk.copies(&chat, COPY, LATER_COPY).await;
    takes_the_desks_place(&desk, LATER_COPY).await;
    assert!(desk.children(COPY).await.is_empty());
    assert_eq!(desk.notes_of(&chat, LATER_COPY), [DESK]);
    opened_from_the_list_it_finds_the_notes(&mut desk, LATER_COPY).await;
    desk.stop().await;
}

/// Nothing could be kept of the copy yet: all is the original's still, and to its Claude all of
/// its sub-sessions are, those opened since too. Then it goes along, at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_goes_along_before_all_of_it_can() {
    let mut desk = Desk::start().await;
    let child = desk.open(OPEN).await;
    let chat = desk.open_asked(DESK).await;
    refuses_copies(desk.served.run.daemon.paths.data_dir(), true);
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_in_copy(DESK, COPY);
    desk.answered_whose(&chat);
    desk.until_in(&chat, COPY).await;
    talk(&desk, &chat, (&child, OPEN), "the build").await;
    let later = desk.open(CLOSED).await;
    talk(&desk, &chat, (&later, CLOSED), "the notes").await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    assert_eq!(desk.pinned().await, [DESK]);
    assert!(desk.children(COPY).await.is_empty());

    // Nor does it as the copy is opened again, whose sub-sessions they are still.
    let mut desk = desk.restart().await;
    let (chat, child) = (desk.open(COPY).await, desk.open(OPEN).await);
    talk(&desk, &chat, (&child, OPEN), "the tests").await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);

    let desk = desk.restart_after(|data| refuses_copies(data, false)).await;
    eventually(|| async { desk.is_kept_as_copy(COPY) }).await;
    takes_the_desks_place(&desk, COPY).await;
    desk.stop().await;
}

/// The person cleared the copy before that: what is open goes on with the tab, the rest is the
/// copy's once it can go along.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_clear_leaves_behind_goes_along_once_it_can() {
    let mut desk = Desk::start().await;
    let child = desk.open(OPEN).await;
    let chat = desk.open_asked(DESK).await;
    refuses_copies(desk.served.run.daemon.paths.data_dir(), true);
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_in_copy(DESK, COPY);
    desk.answered_whose(&chat);
    desk.until_in(&chat, COPY).await;
    desk.clears(&chat, NEXT).await;
    eventually(|| async { desk.children(NEXT).await == [OPEN] }).await;
    desk.open(CLOSED).await;
    assert_eq!(desk.sub_sessions(&chat).await.0, [OPEN]);
    talk(&desk, &chat, (&child, OPEN), "the build").await;

    let desk = desk.restart_after(|data| refuses_copies(data, false)).await;
    eventually(|| async { desk.is_kept_as_copy(COPY) }).await;
    has_the_desks_place(&desk, COPY, &[CLOSED]).await;
    assert_eq!(desk.children(NEXT).await, [OPEN]);
    desk.stop().await;
}

/// What cannot be kept is tried again before long.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_goes_along_by_itself_once_it_can() {
    let mut desk = Desk::start().await;
    let child = desk.open(OPEN).await;
    let chat = desk.open_asked(DESK).await;
    let data = desk.served.run.daemon.paths.data_dir().to_owned();
    refuses_copies(&data, true);
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_in_copy(DESK, COPY);
    desk.answered_whose(&chat);
    desk.until_in(&chat, COPY).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    refuses_copies(&data, false);
    desk.until_carried(&chat, COPY).await;
    are_one_group(&desk, (&chat, &child), &[OPEN, CLOSED], "the build").await;
    desk.stop().await;
}

/// How long Linux takes to say whether a session is the copy: longer than its first line waits.
const LATE: Duration = Duration::from_secs(8);

/// The person's first message is in the copy before Linux has said that it is one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_known_late_shows_its_past_at_once_and_gets_the_rest_then() {
    let mut desk = Desk::start().await;
    let chat = desk.open_asked(DESK).await;
    let mut tab = desk
        .served
        .watch(&chat_of(&desk, DESK), "main", ViewerPlace::Tab)
        .await;
    next(&mut tab).await;
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_copy_after(DESK, COPY, LATE);
    desk.answered_whose(&chat);
    desk.turn(&chat, COPY, "Go on", "On it.");
    assert!(shown_next(&mut tab, COPY).await.earlier.is_some());
    assert!(!desk.is_kept_as_copy(COPY), "not said yet");
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);

    eventually(|| async { desk.is_kept_as_copy(COPY) }).await;
    desk.until_carried(&chat, COPY).await;
    takes_the_desks_place(&desk, COPY).await;
    desk.stop().await;
}

/// Another Claude Code took it up before that, and asks whose it is in its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_known_as_another_claude_code_runs_it_gets_the_rest_too() {
    let mut desk = Desk::start().await;
    let chat = desk.open_asked(DESK).await;
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_copy_after(DESK, COPY, 2 * LATE);
    desk.answered_whose(&chat);
    desk.turn(&chat, COPY, "Go on", "On it.");
    desk.until_in(&chat, COPY).await;
    let chat = desk.starts_again(chat).await;
    desk.asks_whose(&chat).await;
    desk.is_up(&chat, COPY).await;
    assert!(!desk.is_kept_as_copy(COPY), "not said yet");

    eventually(|| async { desk.is_kept_as_copy(COPY) }).await;
    desk.until_carried(&chat, COPY).await;
    takes_the_desks_place(&desk, COPY).await;
    desk.copies(&chat, COPY, LATER_COPY).await;
    takes_the_desks_place(&desk, LATER_COPY).await;
    desk.stop().await;
}

/// The person cleared it before that: the tab stays in what it went on in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_known_after_a_clear_gets_what_was_not_open() {
    let mut desk = Desk::start().await;
    desk.open(OPEN).await;
    let chat = desk.open_asked(DESK).await;
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_copy_after(DESK, COPY, LATE);
    desk.answered_whose(&chat);
    desk.turn(&chat, COPY, "Go on", "On it.");
    desk.until_in(&chat, COPY).await;
    desk.clears(&chat, NEXT).await;
    assert!(!desk.is_kept_as_copy(COPY), "not said yet");

    eventually(|| async { desk.is_kept_as_copy(COPY) }).await;
    eventually(|| async { desk.kept(&chat).get("copied").is_none() }).await;
    assert_eq!(desk.now(&chat).await.session, NEXT);
    has_the_desks_place(&desk, COPY, &[CLOSED]).await;
    assert_eq!(desk.children(NEXT).await, [OPEN]);
    desk.stop().await;
}

/// The file that keeps what waits for `session`.
fn waiting(desk: &Desk, session: &str) -> PathBuf {
    let data = desk.served.run.daemon.paths.data_dir();
    data.join("sub_sessions").join(format!("{session}.json"))
}

/// `chat`, which is in `session`, is at work while its sub-session `child` ends a turn: the
/// report waits.
async fn has_a_report_waiting(desk: &Desk, (chat, session): (&Open, &str), child: &Open) {
    desk.says(chat, [turn_start("busy", session)]);
    let its = desk.now(child).await.session;
    desk.turn(child, &its, "Fix CI", "CI is green.");
    file_until(&waiting(desk, session), |kept| !kept.is_empty()).await;
}

/// It does in the desk.
pub async fn open_with_a_report_waiting(desk: &mut Desk) -> Open {
    let child = desk.open(OPEN).await;
    let chat = desk.open(DESK).await;
    has_a_report_waiting(desk, (&chat, DESK), &child).await;
    chat
}

/// The daemon ended as it had just noted which copy the conversation goes on in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_daemon_left_halfway_is_done_with_nobody_opening_it() {
    let mut desk = Desk::start().await;
    let chat = open_with_a_report_waiting(&mut desk).await;
    desk.record_copy(DESK, COPY, &desk.project);
    let desk = desk.restart_after(|data| went_on_only(data, &chat)).await;
    eventually(|| async { desk.kept(&chat).get("copied").is_none() }).await;
    takes_the_desks_place(&desk, COPY).await;
    assert!(!waiting(&desk, DESK).exists() && waiting(&desk, COPY).exists());
    desk.stop().await;
}

/// It could not be kept then, and the app was open all the time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_did_not_go_along_does_as_the_copy_is_opened_again() {
    let mut desk = Desk::start().await;
    let left = desk.open(DESK).await;
    desk.quit(&left).await;
    tokio::time::sleep(QUIET).await;
    desk.record_copy(DESK, COPY, &desk.project);
    went_on_only(desk.served.run.daemon.paths.data_dir(), &left);

    let chat = desk.open(COPY).await;
    desk.until_carried(&chat, COPY).await;
    takes_the_desks_place(&desk, COPY).await;
    eventually(|| async { desk.notes_of(&chat, COPY) == [DESK] }).await;
    desk.stop().await;
}

/// The tab knows what the original was called and where it ran, should its list not say.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_original_that_is_not_listed_is_known_by_its_tab() {
    let mut desk = Desk::bare().await;
    let below = Path::new(&desk.project).join("apps/web");
    std::fs::create_dir_all(&below).unwrap();
    let chat = desk.open_asked(DESK).await;
    title_with(&desk, &chat, DESK, OWN_TITLE, OWN_TITLE).await;
    desk.record_copy(DESK, COPY, below.to_str().unwrap());
    desk.goes_on(&chat, DESK, COPY).await;
    let copy = desk.listed(COPY).await;
    assert_eq!(copy.title.as_deref(), Some(OWN_TITLE));
    assert!(copy.is_title_custom);
    assert_eq!(canonical(Path::new(&copy.cwd)), Path::new(&desk.project));
    desk.stop().await;
}

/// The copy needs nothing of the original any more, and leaves nothing of itself behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_copy_stays_what_it_is_once_the_original_is_deleted() {
    let mut desk = Desk::start().await;
    desk.open_copied().await;
    let mut desk = desk.restart().await;
    let chat = desk.open(COPY).await;
    desk.delete(DESK).await;
    assert_eq!(desk.listed(COPY).await.title.as_deref(), Some(OWN_TITLE));
    assert_eq!(desk.children(COPY).await, [OPEN, CLOSED]);
    assert_eq!(desk.pinned().await, [COPY]);
    assert_eq!(desk.starts_one(&chat).await.1, DESK, "whose notes they are");

    assert!(desk.is_kept_as_copy(COPY));
    desk.delete(COPY).await;
    assert!(!desk.is_kept_as_copy(COPY));
    desk.stop().await;
}

/// The one above goes on knowing it by the id of its original, which is deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_held_for_a_copy_outlives_its_original() {
    let mut desk = Desk::start().await;
    let child = desk.open_asked(OPEN).await;
    desk.copies(&child, OPEN, OPEN_COPY).await;
    desk.close_tabs().await;
    let data = desk.served.run.daemon.paths.data_dir();
    let kept = data.join(format!("sub_sessions/exchanges/{DESK}.json"));
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    let pair = json!({"count": 4, "standing": {"kind": "going"}});
    std::fs::write(&kept, json!({"pairs": {OPEN: pair}}).to_string()).unwrap();
    desk.delete(OPEN).await;
    assert!(std::fs::read_to_string(&kept).is_ok_and(|kept| kept.contains(OPEN)));
    desk.stop().await;
}

/// A sub-session ends a turn while Claude Code still asks whose its parent's conversation is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_that_comes_at_the_question_goes_into_the_copy_once() {
    let mut desk = Desk::start().await;
    let child = desk.open(OPEN).await;
    let chat = desk.open_asked(DESK).await;
    desk.turn(&child, OPEN, "Fix CI", "CI is green.");
    // It is tried, and nothing is pressed: Enter would answer the question.
    eventually(|| async { !desk.given(&chat).is_empty() }).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(desk.entered(&chat), 0);

    desk.copies(&chat, DESK, COPY).await;
    eventually(|| async { desk.entered(&chat) == 1 }).await;
    let report = desk.given(&chat).pop().unwrap();
    assert!(report.contains("CI is green."), "{report}");
    desk.turn(&chat, COPY, report.trim_end(), "Good.");
    tokio::time::sleep(QUIET).await;
    assert_eq!(desk.entered(&chat), 1, "{:?}", desk.given(&chat));
    desk.stop().await;
}

/// The app was closed before the desk could hear of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_that_waited_for_the_original_goes_into_the_copy_once() {
    let mut desk = Desk::start().await;
    open_with_a_report_waiting(&mut desk).await;
    let mut desk = desk.restart().await;
    let chat = desk.open_asked(DESK).await;
    desk.copies(&chat, DESK, COPY).await;
    eventually(|| async { desk.entered(&chat) == 1 }).await;
    let report = desk.given(&chat).pop().unwrap();
    assert!(report.contains("CI is green."), "{report}");
    desk.turn(&chat, COPY, report.trim_end(), "Good.");
    for session in [DESK, COPY] {
        eventually(|| async { !waiting(&desk, session).exists() }).await;
    }
    tokio::time::sleep(QUIET).await;
    assert_eq!(desk.entered(&chat), 1, "{:?}", desk.given(&chat));
    desk.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_desk_that_is_a_sub_session_stays_under_the_one_above() {
    let mut desk = Desk::start().await;
    desk.record(ABOVE, "Run the company", None);
    desk.link(DESK, Some(ABOVE)).await;
    let above = desk.open(ABOVE).await;
    let chat = desk.open_asked(DESK).await;
    desk.copies(&chat, DESK, COPY).await;
    takes_the_desks_place(&desk, COPY).await;
    assert_eq!(desk.listed(COPY).await.parent.as_deref(), Some(ABOVE));
    // Its parent knows it by the id it was opened under, and reaches it.
    let shared = (vec![DESK.to_owned()], notes(ABOVE));
    assert_eq!(desk.sub_sessions(&above).await, shared);
    talk(&desk, &above, (&chat, DESK), "the release").await;
    assert_eq!(desk.notes_of(&chat, COPY), [ABOVE]);

    // However it is opened again.
    let mut desk = desk.restart().await;
    for about in ["the notes", "the tests"] {
        takes_the_desks_place(&desk, COPY).await;
        let above = desk.open(ABOVE).await;
        let chat = desk.open(COPY).await;
        assert_eq!(desk.sub_sessions(&above).await, shared);
        assert_eq!(desk.sub_sessions(&chat).await.1, notes(ABOVE));
        talk(&desk, &above, (&chat, DESK), about).await;
        desk.close_tabs().await;
    }
    desk.stop().await;
}

/// Both go by one id to it: it deals with the copy, and hears nothing of the original.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_one_above_deals_with_the_copy_while_the_original_is_open_too() {
    let mut desk = Desk::start().await;
    desk.record(ABOVE, "Run the company", None);
    desk.link(DESK, Some(ABOVE)).await;
    let above = desk.open(ABOVE).await;
    let copy = desk.open_copied().await;
    let original = desk.open(DESK).await;
    assert_eq!(desk.sub_sessions(&above).await.0, [DESK]);
    talk(&desk, &above, (&copy, DESK), "the release").await;
    let heard = desk.given(&above);
    desk.turn(&original, DESK, "How are we doing?", "Well.");
    tokio::time::sleep(QUIET).await;
    assert_eq!(desk.given(&above), heard);
    desk.stop().await;
}

/// The person told Claude Code not to ask again, or the question went by unseen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_made_without_a_question_is_known_by_its_first_turn() {
    let mut desk = Desk::start().await;
    let child = desk.open(OPEN).await;
    let chat = desk.open(DESK).await;
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_copy(DESK, COPY);
    desk.turn(&chat, COPY, "Go on", "On it.");
    desk.until_carried(&chat, COPY).await;
    are_one_group(&desk, (&chat, &child), &[OPEN, CLOSED], "the build").await;
    desk.stop().await;
}

/// The plugin may take its time to say hello, and names the conversation Claude Code began in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hello_that_comes_after_the_answer_leaves_it_in_the_copy() {
    let mut desk = Desk::start().await;
    let child = desk.open(OPEN).await;
    let chat = desk.take_up(DESK, false).await;
    desk.asks_whose(&chat).await;
    desk.copies(&chat, DESK, COPY).await;
    desk.is_up(&chat, DESK).await;
    talk(&desk, &chat, (&child, OPEN), "the build").await;
    assert_eq!(desk.now(&chat).await.session, COPY);
    takes_the_desks_place(&desk, COPY).await;
    desk.stop().await;
}

/// What `tab`, which showed the desk, shows once it goes on in `session`.
async fn shown_next(tab: &mut ChatWatch, session: &str) -> ChatSnapshot {
    let is_snapshot =
        |item: &ChatWatchItem| matches!(item, ChatWatchItem::Opened(ChatOpened::Snapshot(_)));
    let mut items = until(tab, is_snapshot).await;
    let Some(ChatWatchItem::Opened(ChatOpened::Snapshot(shown))) = items.pop() else {
        panic!("a snapshot");
    };
    assert!(
        items.iter().any(|item| matches!(item,
            ChatWatchItem::Followed { previous, chat }
                if previous.session == DESK && *chat == shown.chat)),
        "{items:?}"
    );
    assert_eq!(shown.chat.session, session);
    *shown
}

/// The tab goes on by itself, with what was said before, and takes the next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tab_goes_on_in_the_copy_with_its_past() {
    let mut desk = Desk::start().await;
    let chat = desk.open_asked(DESK).await;
    let (original, copy) = (chat_of(&desk, DESK), chat_of(&desk, COPY));
    let mut tab = desk.served.watch(&original, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    desk.copies(&chat, DESK, COPY).await;
    let shown = shown_next(&mut tab, COPY).await;
    assert!(shown.earlier.is_some(), "what its record holds comes next");

    let send = json!({"kind": "send", "text": "Go on", "images": [], "when": "queue"});
    desk.served.command(&copy, "k1", send, None).await.unwrap();
    eventually(|| async { desk.entered(&chat) == 1 }).await;
    assert_eq!(desk.given(&chat).pop().unwrap().trim_end(), "Go on");
    desk.stop().await;
}
