//! The caps as the app's `subSessionGuards` and `subSessionTaskLimit` tests had them, on the
//! numbers alone, and where a sub-session works.

use cm_chat_proto::SubSessionRefusal;
use tokio::time::Instant;

use super::super::model::{START_WINDOW, caps};
use super::super::refusal::words;
use super::*;

fn open(running: usize, ended: usize) -> Vec<bool> {
    let mut open = vec![true; running];
    open.extend(vec![false; ended]);
    open
}

fn census(limit: Option<u32>, children: Vec<bool>, account: Vec<bool>, load: usize) -> Census {
    Census {
        limit,
        children,
        account,
        load,
        depth: 1,
    }
}

#[test]
fn automatic_keeps_eight_in_a_conversation_and_twelve_in_an_account_ended_ones_included() {
    assert_eq!(census(None, open(7, 0), open(7, 0), 0).problem(), None);
    assert_eq!(
        census(None, open(3, 5), open(3, 5), 0).problem(),
        Some(SubSessionRefusal::Limit),
        "eight open, five of them ended"
    );
    assert_eq!(census(None, open(0, 0), open(11, 0), 0).problem(), None);
    assert_eq!(
        census(None, open(0, 0), open(2, 10), 0).problem(),
        Some(SubSessionRefusal::Account)
    );
    let refused = census(None, open(2, 0), open(2, 10), 0);
    assert_eq!(
        words(SubSessionRefusal::Account, caps(None), refused.counts()),
        "This account already has 12 sub-sessions open, ended ones included, and may have at \
         most 12; the person can close some."
    );
}

#[test]
fn automatic_leaves_starts_to_the_old_caps_whatever_crew_tasks_run() {
    assert_eq!(census(None, open(1, 0), open(1, 0), 40).problem(), None);
}

#[test]
fn a_limit_the_person_set_caps_a_conversations_sub_sessions_naming_the_number() {
    let at_it = census(Some(2), open(2, 0), open(2, 0), 2);
    assert_eq!(at_it.problem(), Some(SubSessionRefusal::Limit));
    assert_eq!(
        words(SubSessionRefusal::Limit, caps(Some(2)), at_it.counts()),
        "This conversation already has 2 sub-sessions running and may have at most 2 at once, \
         as the person set it; wait for one to end, or the person can close some."
    );
}

#[test]
fn a_limit_counts_only_sub_sessions_that_have_not_ended_freeing_a_place_when_one_ends() {
    assert_eq!(census(Some(2), open(1, 3), open(1, 3), 1).problem(), None);
    assert_eq!(
        census(Some(2), open(0, 0), open(2, 1), 2).problem(),
        Some(SubSessionRefusal::Account)
    );
}

#[test]
fn a_limit_counts_the_crew_tasks_that_run_in_the_account_and_tells_claude_the_numbers() {
    // One sub-session runs here and two 協作 tasks run in the account.
    let busy = census(Some(3), open(1, 0), open(1, 0), 3);
    assert_eq!(busy.problem(), Some(SubSessionRefusal::Busy));
    assert_eq!(
        words(SubSessionRefusal::Busy, caps(Some(3)), busy.counts()),
        "This account runs at most 3 of Claude's own sub-sessions and crew tasks at once, as the \
         person set it, and 3 are running now. Wait for one to finish before starting another, \
         or ask the person."
    );
    assert_eq!(census(Some(3), open(1, 0), open(1, 0), 2).problem(), None);
}

#[test]
fn a_limit_lowered_below_what_runs_closes_nothing_and_refuses_the_next_start() {
    assert_eq!(
        census(Some(1), open(3, 0), open(3, 0), 3).problem(),
        Some(SubSessionRefusal::Limit)
    );
}

#[test]
fn sub_sessions_nest_six_deep_the_top_conversation_counted() {
    let mut deep = census(None, Vec::new(), Vec::new(), 0);
    deep.depth = 5;
    assert_eq!(deep.problem(), None);
    deep.depth = 6;
    assert_eq!(deep.problem(), Some(SubSessionRefusal::Depth));
}

#[test]
fn starts_are_asked_for_a_few_in_a_while_each_account_its_own() {
    let now = Instant::now();
    let (mut one, mut other) = (Vec::new(), Vec::new());
    for _ in 0..8 {
        assert!(may_ask(&mut one, 8, now));
    }
    assert!(!may_ask(&mut one, 8, now), "a ninth within ten minutes");
    assert!(may_ask(&mut other, 8, now), "each account its own");
    assert!(
        may_ask(&mut one, 8, now + START_WINDOW),
        "more once the while has passed"
    );
}

#[test]
fn starts_come_as_fast_as_a_limit_above_eight_allows_and_never_fewer_than_eight() {
    let now = Instant::now();
    let mut asked = Vec::new();
    let starts = caps(Some(20)).starts;
    for _ in 0..20 {
        assert!(may_ask(&mut asked, starts, now));
    }
    assert!(!may_ask(&mut asked, starts, now));
    assert_eq!(caps(Some(2)).starts, 8);
}

#[test]
fn a_linux_folder_is_named_as_this_computer_names_it() {
    assert_eq!(host_path("/work/app", "/Users/me/app"), "/work/app");
    assert_eq!(
        host_path("/mnt/cm-host/c/Users/me/app", r"C:\Users\me"),
        r"C:\Users\me\app"
    );
    assert_eq!(
        host_path("/mnt/cm-host/c/a/../..", r"C:\a"),
        "/mnt/cm-host/c/a/../..",
        "never climbs out of a Windows folder"
    );
    assert!(is_within("/work/app/sub", "/work/app/"));
    assert!(!is_within("/work/application", "/work/app"));
    assert!(is_within(r"C:\a\b", r"C:\a"));
}

#[test]
fn a_linux_folder_is_named_as_windows_names_it_when_the_parents_folder_was_resolved() {
    let cwd = r"\\?\C:\Users\me";
    assert_eq!(
        host_path("/mnt/cm-host/c/Users/me/app", cwd),
        r"C:\Users\me\app"
    );
    assert!(is_within(r"C:\Users\me\app", cwd));
    assert_eq!(host_path("/mnt/cm-host/c/Users/me/", cwd), r"C:\Users\me");
    assert!(is_within(r"C:\Users\me", cwd));
    assert!(!is_within(r"C:\Users\meow", cwd));
    assert_eq!(
        host_path("/mnt/cm-host/c/Users/me/../..", cwd),
        "/mnt/cm-host/c/Users/me/../..",
        "never climbs out of a Windows folder"
    );
    assert!(!is_within("/mnt/cm-host/c/Users/me/../..", cwd));
}

#[test]
fn a_drives_root_keeps_its_separator() {
    for guest in ["/mnt/cm-host/c", "/mnt/cm-host/c/"] {
        assert_eq!(host_path(guest, r"\\?\C:\Users\me"), r"C:\", "{guest}");
    }
    assert!(is_within(r"C:\", r"\\?\C:\"));
    assert!(is_within(r"C:\Users", r"\\?\C:\"));
    assert_eq!(host_path("/work/app/", "/Users/me"), "/work/app");
    assert_eq!(host_path("/", "/Users/me"), "/");
}

#[test]
fn only_a_drive_paths_prefix_makes_the_parents_folder_a_windows_one() {
    for cwd in [
        r"\\?\UNC\server\share\me",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\me",
    ] {
        assert_eq!(
            host_path("/mnt/cm-host/c/Users/me", cwd),
            "/mnt/cm-host/c/Users/me",
            "{cwd}"
        );
    }
    assert!(!is_within(r"\\server\share\me", r"\\?\UNC\server\share\me"));
}
