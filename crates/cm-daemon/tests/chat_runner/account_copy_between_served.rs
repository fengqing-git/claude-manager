//! The person goes on with the desk in another account of the app that shares the project's folder,
//! and comes back with it (docs/cross-account.md). Each account keeps its own links, titles, pins
//! and notes of a conversation: the one that is come back to does for itself what it missed, so
//! that the desk is whole wherever it is gone on with.

use std::path::Path;

use cm_proto::ViewerPlace;
use pretty_assertions::assert_eq;

use crate::account_copy_desk::{
    CLOSED, COPY, DESK, Desk, HOME, LATER_COPY, OPEN, OPEN_COPY, OWN_TITLE, TRAVEL, WORK,
};
use crate::account_copy_served::{called, notes, open_with_a_report_waiting, talk};
use crate::served::{eventually, next};

/// Another conversation of the person's.
const OTHER: &str = "094e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// A copy made of the last one.
const LAST_COPY: &str = "0cae2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

/// In `account`, `original` goes on in `copy`. Every tab is closed then.
async fn goes_on_in(desk: &mut Desk, account: &'static str, (original, copy): (&str, &str)) {
    desk.goes_to(account).await;
    let chat = desk.open_asked(original).await;
    desk.copies(&chat, original, copy).await;
    desk.close_tabs().await;
}

/// `copy` is listed as the desk is, wherever it was made.
async fn is_listed_as_the_desk(desk: &Desk, copy: &str) {
    let (copy, original) = (desk.listed(copy).await, desk.listed(DESK).await);
    assert_eq!(copy.title.as_deref(), Some(OWN_TITLE));
    assert_eq!(
        (&copy.project, &copy.cwd),
        (&original.project, &original.cwd)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn come_back_with_the_desk_is_whole_again() {
    let mut desk = Desk::beside(&[HOME]).await;
    desk.call(DESK, "Dispatch").await;

    // Gone on with at home, it is whole there, and nothing moved at work.
    let below = Path::new(&desk.project).join("apps/web");
    std::fs::create_dir_all(&below).unwrap();
    desk.goes_to(HOME).await;
    let chat = desk.open_asked(DESK).await;
    desk.record_copy(DESK, COPY, below.to_str().unwrap());
    desk.goes_on(&chat, DESK, COPY).await;
    assert_eq!(desk.children(COPY).await, [OPEN, CLOSED]);
    assert!(desk.children(DESK).await.is_empty());
    is_listed_as_the_desk(&desk, COPY).await;
    desk.goes_to(WORK).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    assert!(desk.children(COPY).await.is_empty());
    assert_eq!(desk.listed(COPY).await.parent, None);
    is_listed_as_the_desk(&desk, COPY).await;

    // So does a sub-session of it, which both have under the copy.
    goes_on_in(&mut desk, HOME, (OPEN, OPEN_COPY)).await;
    assert_eq!(desk.children(COPY).await, [OPEN, CLOSED, OPEN_COPY]);
    desk.goes_to(WORK).await;
    assert_eq!(desk.children(COPY).await, [OPEN_COPY]);

    // Back at work the desk itself is as it was left, and closed again with a report to hear.
    open_with_a_report_waiting(&mut desk).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    assert_eq!(desk.pinned().await, [DESK]);
    desk.close_tabs().await;

    // Gone on with from where it was at home, all of it goes along, what waited for it too.
    let child = desk.open(OPEN).await;
    let back = desk.open_asked(COPY).await;
    desk.copies(&back, COPY, LATER_COPY).await;
    eventually(|| async { desk.entered(&back) == 1 }).await;
    let report = desk.given(&back).pop().unwrap();
    assert!(report.contains("CI is green."), "{report}");
    desk.turn(&back, LATER_COPY, report.trim_end(), "Good.");
    is_whole(&desk, LATER_COPY).await;
    let shared = (vec![OPEN.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(&back).await, shared);
    eventually(|| async { desk.notes_of(&back, LATER_COPY) == [DESK] }).await;
    talk(&desk, &back, (&child, OPEN), "the build").await;
    assert_eq!(desk.given(&back).len(), 2);

    let mut desk = desk.restart().await;
    is_whole(&desk, LATER_COPY).await;
    let (back, child) = (desk.open(LATER_COPY).await, desk.open(OPEN).await);
    assert_eq!(desk.sub_sessions(&back).await, shared);
    talk(&desk, &back, (&child, OPEN), "the notes").await;
    desk.stop().await;
}

/// In the account the person is in, `copy` has all that the desk had, and what came to it since.
async fn is_whole(desk: &Desk, copy: &str) {
    is_listed_as_the_desk(desk, copy).await;
    assert_eq!(desk.children(copy).await, [OPEN, CLOSED, OPEN_COPY]);
    for left in [DESK, COPY] {
        assert!(desk.children(left).await.is_empty(), "{left}");
    }
    assert_eq!(desk.pinned().await, [copy]);
    assert_eq!(called(desk, copy).await.as_deref(), Some("Dispatch"));
}

/// Each step was made in another account.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn come_back_through_two_other_accounts_it_is_whole_too() {
    let mut desk = Desk::beside(&[HOME, TRAVEL]).await;
    goes_on_in(&mut desk, HOME, (DESK, COPY)).await;
    goes_on_in(&mut desk, TRAVEL, (COPY, LATER_COPY)).await;
    assert_eq!(desk.children(LATER_COPY).await, [OPEN, CLOSED]);
    desk.goes_to(WORK).await;
    is_listed_as_the_desk(&desk, LATER_COPY).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);

    let chat = desk.open_asked(LATER_COPY).await;
    desk.copies(&chat, LATER_COPY, LAST_COPY).await;
    assert_eq!(desk.children(LAST_COPY).await, [OPEN, CLOSED]);
    assert_eq!(desk.pinned().await, [LAST_COPY]);
    desk.open(OPEN).await;
    let shared = (vec![OPEN.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(&chat).await, shared);
    desk.stop().await;
}

/// Of the one between nobody keeps anything any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn come_back_past_a_copy_that_was_deleted_it_is_whole_too() {
    let mut desk = Desk::beside(&[HOME]).await;
    goes_on_in(&mut desk, HOME, (DESK, COPY)).await;
    goes_on_in(&mut desk, HOME, (COPY, LATER_COPY)).await;
    desk.delete(COPY).await;
    desk.goes_to(WORK).await;
    let chat = desk.open_asked(LATER_COPY).await;
    desk.copies(&chat, LATER_COPY, LAST_COPY).await;
    is_listed_as_the_desk(&desk, LAST_COPY).await;
    assert_eq!(desk.children(LAST_COPY).await, [OPEN, CLOSED]);
    assert_eq!(desk.pinned().await, [LAST_COPY]);
    desk.open(OPEN).await;
    let shared = (vec![OPEN.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(&chat).await, shared);
    desk.stop().await;
}

/// The person had no more use for it once it went on in a copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn come_back_with_the_desk_is_whole_though_the_original_was_deleted() {
    let mut desk = Desk::beside(&[HOME]).await;
    goes_on_in(&mut desk, HOME, (DESK, COPY)).await;
    desk.delete(DESK).await;
    desk.goes_to(WORK).await;
    let chat = desk.open_asked(COPY).await;
    desk.copies(&chat, COPY, LATER_COPY).await;
    assert_eq!(desk.children(LATER_COPY).await, [OPEN, CLOSED]);
    assert_eq!(desk.pinned().await, [LATER_COPY]);
    let listed = desk.listed(LATER_COPY).await;
    assert_eq!(listed.title.as_deref(), Some(OWN_TITLE));
    desk.open(OPEN).await;
    let shared = (vec![OPEN.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(&chat).await, shared);
    desk.stop().await;
}

/// Its sub-sessions report to it here: they are not taken away from it, open beside what went on
/// from them or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_desk_that_is_open_here_keeps_its_own() {
    let mut desk = Desk::beside(&[HOME]).await;
    goes_on_in(&mut desk, HOME, (DESK, COPY)).await;
    goes_on_in(&mut desk, HOME, (OPEN, OPEN_COPY)).await;
    desk.goes_to(WORK).await;
    let chat = desk.open(DESK).await;
    let child = desk.open(OPEN).await;
    let other = desk.open_asked(COPY).await;
    desk.copies(&other, COPY, LATER_COPY).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    assert_eq!(desk.children(LATER_COPY).await, [OPEN_COPY]);
    assert_eq!(desk.pinned().await, [DESK]);
    is_listed_as_the_desk(&desk, LATER_COPY).await;
    assert_eq!(desk.sub_sessions(&chat).await.0, [OPEN]);
    assert!(desk.sub_sessions(&other).await.0.is_empty());
    talk(&desk, &chat, (&child, OPEN), "the build").await;

    let gone_on = desk.open(OPEN_COPY).await;
    talk(&desk, &other, (&gone_on, OPEN), "the notes").await;
    talk(&desk, &chat, (&child, OPEN), "the tests").await;
    desk.stop().await;
}

/// Nothing reports to one whose Claude Code ended, though its tab is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_desk_that_ended_here_goes_along_from_its_tab() {
    let mut desk = Desk::beside(&[HOME]).await;
    goes_on_in(&mut desk, HOME, (DESK, COPY)).await;
    desk.goes_to(WORK).await;
    let ended = open_with_a_report_waiting(&mut desk).await;
    // On the screen it stays for as long as its tab does.
    let shown = desk.now(&ended).await;
    let mut tab = desk.served.watch(&shown, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    desk.quit(&ended).await;
    let chat = desk.open_asked(COPY).await;
    desk.copies(&chat, COPY, LATER_COPY).await;
    assert_eq!(desk.children(LATER_COPY).await, [OPEN, CLOSED]);
    assert!(desk.children(DESK).await.is_empty());
    assert_eq!(desk.pinned().await, [LATER_COPY]);
    let is_told = || {
        desk.given(&chat)
            .iter()
            .any(|given| given.contains("CI is green."))
    };
    eventually(|| async { is_told() }).await;
    desk.stop().await;
}

/// Its own word on whose they are counts, however long ago the other account took them along.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_person_arranged_here_stays_so() {
    let mut desk = Desk::beside(&[HOME]).await;
    desk.record(OTHER, "Something else", None);
    goes_on_in(&mut desk, HOME, (DESK, COPY)).await;
    desk.goes_to(WORK).await;
    desk.link(OPEN, Some(OTHER)).await;
    desk.link(CLOSED, None).await;
    let chat = desk.open_asked(COPY).await;
    desk.copies(&chat, COPY, LATER_COPY).await;
    assert_eq!(desk.children(OTHER).await, [OPEN]);
    assert_eq!(desk.listed(CLOSED).await.parent, None);
    assert!(desk.children(LATER_COPY).await.is_empty());
    assert_eq!(desk.pinned().await, [LATER_COPY]);
    desk.stop().await;
}

/// What was done with the desk in the other account counts on in this one, which lists it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn come_back_with_the_desk_is_whole_though_the_other_account_was_deleted() {
    let mut desk = Desk::beside(&[HOME]).await;
    desk.record(OTHER, "Write the post", Some("Blog"));
    for (original, copy) in [(DESK, COPY), (OPEN, OPEN_COPY), (OTHER, LAST_COPY)] {
        goes_on_in(&mut desk, HOME, (original, copy)).await;
    }
    desk.goes_to(WORK).await;
    let before = desk.index().await.conversations;
    desk.delete_account(HOME).await;
    assert_eq!(desk.index().await.conversations, before);
    assert_eq!(desk.children(COPY).await, [OPEN_COPY]);
    // Of this one the deleted account was told nothing but that it was copied.
    let blog = desk.listed(LAST_COPY).await;
    assert_eq!(blog.title.as_deref(), Some("Blog"));

    let mut desk = desk.restart().await;
    assert_eq!(desk.index().await.conversations, before);
    let chat = desk.open_asked(COPY).await;
    desk.copies(&chat, COPY, LATER_COPY).await;
    is_listed_as_the_desk(&desk, LATER_COPY).await;
    assert_eq!(desk.children(LATER_COPY).await, [OPEN, CLOSED, OPEN_COPY]);
    assert_eq!(desk.pinned().await, [LATER_COPY]);
    desk.open(OPEN_COPY).await;
    let shared = (vec![OPEN.to_owned()], notes(DESK));
    assert_eq!(desk.sub_sessions(&chat).await, shared);
    desk.stop().await;
}
