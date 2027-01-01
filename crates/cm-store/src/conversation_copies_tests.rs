use pretty_assertions::assert_eq;

use super::*;
use crate::engines::tests::{account, named};
use crate::{ConversationLabelRecord, ConversationLinkRecord};

const A: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const B: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const C: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const PARENT: &str = "3eaf9c51-b04d-4f6e-a182-4d5e6f708192";
const CHILD: &str = "4fb0ad62-c15e-4a7f-b293-5e6f708192a3";
const OTHER: &str = "50c1be73-d26f-4b80-83a4-6f708192a3b4";

fn at(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

fn copy(session: &str, copied_from: &str) -> NewConversationCopy {
    NewConversationCopy {
        session: session.into(),
        copied_from: copied_from.into(),
        cwd: Some("/Users/me/app".into()),
        title: Some("Plan the release".into()),
        is_title_custom: true,
        made_title: Some("Plan the release (Branch)".into()),
    }
}

/// Who is a sub-session of whom: (session, parent, title), in the order of the sessions.
fn links(store: &Store, id: InstanceId) -> Vec<(String, String, Option<String>)> {
    let mut links: Vec<_> = store
        .conversation_links(id)
        .unwrap()
        .into_iter()
        .map(|link: ConversationLinkRecord| (link.session, link.parent, link.title))
        .collect();
    links.sort();
    links
}

fn link(session: &str, parent: &str, title: &str) -> (String, String, Option<String>) {
    (session.into(), parent.into(), Some(title.into()))
}

fn titles(store: &Store, id: InstanceId) -> Vec<(String, Option<String>, bool)> {
    let mut titles: Vec<_> = store
        .conversation_labels(id)
        .unwrap()
        .into_iter()
        .map(|label: ConversationLabelRecord| {
            (label.session, label.title, label.pinned_at.is_some())
        })
        .collect();
    titles.sort();
    titles
}

fn notes(store: &Store, id: InstanceId, session: &str) -> Option<String> {
    store.conversation_copy(id, session).unwrap()?.notes
}

/// The account does for itself what another one did; whether that was news.
fn made_again(store: &mut Store, id: InstanceId, session: &str, now: Timestamp) -> bool {
    let copy = store.conversation_copy(id, session).unwrap().unwrap();
    let copy = copy.made_again().unwrap();
    store.copy_conversation(id, &copy, now).unwrap()
}

#[test]
fn all_that_is_kept_of_a_conversation_goes_along_to_its_copy() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    for (session, parent, title) in [
        (A, PARENT, "Dispatch"),
        (CHILD, A, "Review"),
        (OTHER, A, "Fix"),
    ] {
        store
            .link_conversation(id, session, parent, Some(title), at(1))
            .unwrap();
    }
    store
        .set_conversation_title(id, A, Some("Desk"), at(2))
        .unwrap();
    for (millis, session) in [(3, PARENT), (4, A), (5, CHILD)] {
        store
            .set_conversation_pinned(id, session, true, at(millis))
            .unwrap();
    }

    assert!(store.copy_conversation(id, &copy(B, A), at(6)).unwrap());

    assert_eq!(
        store.conversation_copies(id).unwrap(),
        [ConversationCopyRecord {
            session: B.into(),
            copied_from: Some(A.into()),
            notes: Some(A.into()),
            cwd: Some("/Users/me/app".into()),
            title: Some("Plan the release".into()),
            is_title_custom: true,
            made_title: Some("Plan the release (Branch)".into()),
            copied_at: at(6),
            is_anothers: false,
        }]
    );
    assert_eq!(
        links(&store, id),
        [
            link(A, PARENT, "Dispatch"),
            link(B, PARENT, "Dispatch"),
            link(CHILD, B, "Review"),
            link(OTHER, B, "Fix"),
        ],
        "the original stays where it was, without its sub-sessions"
    );
    let labels = store.conversation_labels(id).unwrap();
    let labels: Vec<_> = labels
        .iter()
        .map(|label| (&*label.session, label.title.as_deref(), label.pinned_at))
        .collect();
    assert_eq!(
        labels,
        [
            (PARENT, None, Some(at(3))),
            (B, Some("Desk"), Some(at(4))),
            (CHILD, None, Some(at(5))),
            (A, Some("Desk"), None),
        ],
        "both have the title; the copy has the pin, in its place"
    );
}

#[test]
fn a_copy_known_already_is_left_as_it_is() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    assert!(store.copy_conversation(id, &copy(B, A), at(1)).unwrap());
    let kept = store.conversation_copies(id).unwrap();
    // Since then the original got a sub-session of its own again, and the copy another title.
    store
        .link_conversation(id, CHILD, A, Some("Review"), at(2))
        .unwrap();
    store
        .set_conversation_title(id, B, Some("Mine"), at(3))
        .unwrap();
    store
        .set_conversation_title(id, A, Some("Desk"), at(4))
        .unwrap();
    store.set_conversation_pinned(id, A, true, at(4)).unwrap();
    let again = NewConversationCopy {
        title: Some("Something else".into()),
        ..copy(B, A)
    };
    assert!(!store.copy_conversation(id, &again, at(5)).unwrap());
    assert_eq!(store.conversation_copies(id).unwrap(), kept);
    assert_eq!(links(&store, id), [link(CHILD, A, "Review")]);
    assert_eq!(
        titles(&store, id),
        [
            (A.to_owned(), Some("Desk".to_owned()), true),
            (B.to_owned(), Some("Mine".to_owned()), false),
        ]
    );
}

/// A pin alone goes over whole: nothing is left to keep of the original.
#[test]
fn a_pin_without_a_title_leaves_no_label_behind() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    store.set_conversation_pinned(id, A, true, at(1)).unwrap();
    store.copy_conversation(id, &copy(B, A), at(2)).unwrap();
    assert_eq!(titles(&store, id), [(B.to_owned(), None, true)]);
}

#[test]
fn a_copy_of_a_copy_keeps_the_notes_of_the_first() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    store
        .link_conversation(id, CHILD, A, Some("Review"), at(1))
        .unwrap();
    store.copy_conversation(id, &copy(B, A), at(2)).unwrap();
    store.copy_conversation(id, &copy(C, B), at(3)).unwrap();
    assert_eq!(notes(&store, id, C).as_deref(), Some(A));
    assert_eq!(links(&store, id), [link(CHILD, C, "Review")]);

    // The first and the one between may be deleted before it.
    for gone in [A, B] {
        store.forget_conversation_copy(id, gone).unwrap();
    }
    assert_eq!(notes(&store, id, B), None);
    assert_eq!(notes(&store, id, C).as_deref(), Some(A));
}

/// The kept id names a folder: one that is no session's leads nowhere, read or copied on.
#[test]
fn notes_kept_under_anything_but_a_session_are_nobodys() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    store.copy_conversation(id, &copy(B, A), at(1)).unwrap();
    for bad in ["", "..", "../../.ssh", "a/b", &A.to_uppercase(), "{x}"] {
        store
            .conn
            .execute("UPDATE conversation_copies SET notes_id = ?1", [bad])
            .unwrap();
        assert_eq!(notes(&store, id, B), None, "{bad:?}");
        let on = store.copy_conversation(id, &copy(C, B), at(2)).unwrap();
        assert!(on, "{bad:?}");
        assert_eq!(notes(&store, id, C).as_deref(), Some(B), "{bad:?}");
        assert!(store.forget_conversation_copy(id, C).unwrap());
    }
}

#[test]
fn what_is_no_copy_changes_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    store
        .link_conversation(id, CHILD, A, Some("Review"), at(1))
        .unwrap();
    for (session, from) in [(A, A), ("..", A), (B, "../notes"), ("", A)] {
        let made = store.copy_conversation(id, &copy(session, from), at(2));
        assert!(made.is_err(), "{session:?} of {from:?}");
    }
    assert!(matches!(
        store.copy_conversation(InstanceId::generate(), &copy(B, A), at(2)),
        Err(StoreError::NotFound { .. })
    ));
    assert!(store.conversation_copies(id).unwrap().is_empty());
    assert_eq!(links(&store, id), [link(CHILD, A, "Review")]);
}

/// Whatever fails, none of it happened: a copy with half of what belongs to it would never be
/// done again.
#[test]
fn nothing_is_left_of_a_carrying_over_that_fails() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    store
        .link_conversation(id, CHILD, A, Some("Review"), at(1))
        .unwrap();
    store
        .set_conversation_title(id, A, Some("Desk"), at(2))
        .unwrap();
    store
        .conn
        .execute_batch(
            "CREATE TRIGGER full AFTER UPDATE ON conversation_links BEGIN \
             SELECT RAISE(ABORT, 'full'); END; \
             CREATE TRIGGER fuller AFTER INSERT ON conversation_links BEGIN \
             SELECT RAISE(ABORT, 'full'); END;",
        )
        .unwrap();
    assert!(store.copy_conversation(id, &copy(B, A), at(3)).is_err());
    assert!(store.conversation_copies(id).unwrap().is_empty());
    assert_eq!(links(&store, id), [link(CHILD, A, "Review")]);
    assert_eq!(titles(&store, id).len(), 1);
    store
        .conn
        .execute_batch("DROP TRIGGER full; DROP TRIGGER fuller;")
        .unwrap();
    assert!(store.copy_conversation(id, &copy(B, A), at(4)).unwrap());
    assert_eq!(links(&store, id), [link(CHILD, B, "Review")]);
}

/// Where the account keeps no more labels, the copy goes by what its original was called of
/// itself, and the original keeps its own.
#[test]
fn a_copy_goes_without_a_label_there_is_no_room_for() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    store
        .set_conversation_title(id, A, Some("Desk"), at(1))
        .unwrap();
    store.set_conversation_pinned(id, A, true, at(1)).unwrap();
    store
        .conn
        .execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 2 UNION ALL SELECT i + 1 FROM n WHERE i < {}) \
             INSERT INTO conversation_labels SELECT '{id}', 'named-' || i, 'Name', NULL, 1 \
             FROM n;",
            crate::MAX_CONVERSATION_LABELS
        ))
        .unwrap();
    assert!(store.copy_conversation(id, &copy(B, A), at(2)).unwrap());
    let labels = titles(&store, id);
    assert_eq!(labels.len(), crate::MAX_CONVERSATION_LABELS);
    assert_eq!(labels[0], (A.to_owned(), Some("Desk".to_owned()), true));
    let kept = store.conversation_copy(id, B).unwrap().unwrap();
    assert_eq!(kept.title.as_deref(), Some("Plan the release"));
}

#[test]
fn only_the_newest_copies_are_kept() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    let nth = |n: usize| uuid::Uuid::from_u128(n as u128 + 1).to_string();
    store
        .conn
        .execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {}) \
             INSERT INTO conversation_copies SELECT '{id}', 'old-' || i, '{A}', '{A}', NULL, \
             NULL, 0, NULL, i FROM n;",
            MAX_CONVERSATION_COPIES
        ))
        .unwrap();
    store
        .copy_conversation(id, &copy(&nth(1), A), at(i64::from(u32::MAX)))
        .unwrap();
    let kept = store.conversation_copies(id).unwrap();
    assert_eq!(kept.len(), MAX_CONVERSATION_COPIES);
    assert_eq!(kept[0].session, nth(1));
    assert_eq!(kept.last().unwrap().session, "old-2");
}

/// Accounts that share a folder list the same conversations: one goes by what another did last,
/// until it copied the conversation itself.
#[test]
fn a_copy_made_in_another_account_is_known_too() {
    let mut store = Store::open_in_memory().unwrap();
    let here = account(&mut store).id;
    let [first, second] = ["home", "travel"].map(|name| named(&mut store, name).id);
    let called = |title: &str| NewConversationCopy {
        title: Some(title.into()),
        ..copy(B, A)
    };
    let seen = |store: &Store| {
        let copy = store.conversation_copy(here, B).unwrap();
        let known = store.conversation_copies(here).unwrap();
        let listed = known.iter().find(|copy| copy.session == B).cloned();
        assert_eq!(copy, listed);
        copy.map(|copy| (copy.title.unwrap(), copy.is_anothers))
    };
    assert_eq!(seen(&store), None);
    for (instance, title, millis) in [(second, "Newer", 3), (first, "Older", 2)] {
        let made = store.copy_conversation(instance, &called(title), at(millis));
        assert!(made.unwrap());
    }
    assert_eq!(seen(&store), Some(("Newer".to_owned(), true)));
    assert!(
        store
            .copy_conversation(here, &called("Own"), at(1))
            .unwrap()
    );
    assert_eq!(seen(&store), Some(("Own".to_owned(), false)));
    assert_eq!(store.conversation_copies(here).unwrap().len(), 1);
    assert!(store.forget_conversation_copy(here, B).unwrap());
    assert_eq!(seen(&store), Some(("Newer".to_owned(), true)));
}

/// What this account keeps of the original did not go along then, and does once it is told.
#[test]
fn a_copy_made_in_another_account_is_news_here() {
    let mut store = Store::open_in_memory().unwrap();
    let (here, elsewhere) = (account(&mut store).id, named(&mut store, "home").id);
    store
        .link_conversation(here, CHILD, A, Some("Review"), at(1))
        .unwrap();
    store
        .set_conversation_title(here, A, Some("Desk"), at(1))
        .unwrap();
    store
        .copy_conversation(elsewhere, &copy(B, A), at(2))
        .unwrap();
    assert_eq!(links(&store, here), [link(CHILD, A, "Review")]);
    // Copied on before it was told: the notes are those of the first all the same.
    assert!(store.copy_conversation(here, &copy(C, B), at(3)).unwrap());
    assert_eq!(notes(&store, here, C).as_deref(), Some(A));
    assert_eq!(links(&store, here), [link(CHILD, A, "Review")]);

    assert!(made_again(&mut store, here, B, at(4)));
    assert_eq!(links(&store, here), [link(CHILD, B, "Review")]);
    assert_eq!(titles(&store, here).len(), 2);
    let own = store.conversation_copy(here, B).unwrap().unwrap();
    assert_eq!(
        (own.copied_from.as_deref(), own.is_anothers),
        (Some(A), false)
    );
}

/// The one between was deleted where it was made: nobody says any more what it went on from.
#[test]
fn a_copy_made_in_another_account_keeps_its_notes_here() {
    let mut store = Store::open_in_memory().unwrap();
    let (here, elsewhere) = (account(&mut store).id, named(&mut store, "home").id);
    for (millis, made) in [(1, copy(B, A)), (2, copy(C, B))] {
        store
            .copy_conversation(elsewhere, &made, at(millis))
            .unwrap();
    }
    assert!(store.forget_conversation_copy(elsewhere, B).unwrap());
    assert!(made_again(&mut store, here, C, at(3)));
    assert_eq!(notes(&store, here, C).as_deref(), Some(A));
}

#[test]
fn a_copy_goes_by_the_id_of_the_first_whichever_account_made_it() {
    let mut store = Store::open_in_memory().unwrap();
    let (here, elsewhere) = (account(&mut store).id, named(&mut store, "home").id);
    store
        .copy_conversation(elsewhere, &copy(B, A), at(1))
        .unwrap();
    store.copy_conversation(here, &copy(C, B), at(2)).unwrap();
    let known = [(B, A), (C, B)].map(|(copy, original)| KnownCopy {
        session: copy.to_owned(),
        copied_from: original.to_owned(),
        known_as: A.to_owned(),
    });
    assert_eq!(store.known_copies().unwrap(), HashSet::from(known));
}

#[test]
fn copies_go_with_their_account() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    store.copy_conversation(id, &copy(B, A), at(1)).unwrap();
    store.delete_instance(id, false).unwrap();
    assert!(store.conversation_copies(id).unwrap().is_empty());
}
