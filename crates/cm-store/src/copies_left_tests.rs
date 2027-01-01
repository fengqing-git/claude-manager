use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::*;
use crate::ConversationCopyRecord;
use crate::engines::tests::named;

const A: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const B: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const C: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const CHILD: &str = "4fb0ad62-c15e-4a7f-b293-5e6f708192a3";

fn at(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

fn copy(session: &str, copied_from: &str, title: &str) -> NewConversationCopy {
    NewConversationCopy {
        session: session.into(),
        copied_from: copied_from.into(),
        cwd: Some("/Users/me/app".into()),
        title: Some(title.into()),
        is_title_custom: true,
        made_title: Some(format!("{title} (Branch)")),
    }
}

/// `leaving` is deleted, and `heir` lists `sees`; with none nobody could say.
fn delete(store: &mut Store, leaving: InstanceId, heir: InstanceId, sees: Option<&[&str]>) {
    let heir = Heir {
        instance: heir,
        sees: sees.map(|sees| sees.iter().map(|id| (*id).to_owned()).collect()),
    };
    store
        .delete_instance_leaving(leaving, false, &[heir])
        .unwrap();
}

fn known(store: &Store, id: InstanceId) -> Vec<ConversationCopyRecord> {
    store.conversation_copies(id).unwrap()
}

fn parent(store: &Store, id: InstanceId, session: &str) -> Option<String> {
    let links = store.conversation_links(id).unwrap();
    let mut links = links.into_iter();
    Some(links.find(|link| link.session == session)?.parent)
}

/// It is called and listed as before, and what the account keeps of the original goes along once
/// it takes the copy up itself.
#[test]
fn a_copy_that_another_account_lists_stays_what_it_was() {
    let mut store = Store::open_in_memory().unwrap();
    let [here, travel] = ["home", "travel"].map(|name| named(&mut store, name).id);
    store
        .link_conversation(here, CHILD, A, Some("Review"), at(1))
        .unwrap();
    store
        .copy_conversation(travel, &copy(B, A, "Release desk"), at(2))
        .unwrap();
    let before = known(&store, here);
    assert_eq!(before.len(), 1);

    let mut told = store.conversations_copied_in(travel).unwrap();
    told.sort();
    assert_eq!(told, [A, B]);
    delete(&mut store, travel, here, Some(&[A, B, CHILD]));
    assert_eq!(known(&store, here), before);
    assert_eq!(parent(&store, here, CHILD).as_deref(), Some(A));

    let made = known(&store, here).remove(0).made_again().unwrap();
    assert!(store.copy_conversation(here, &made, at(3)).unwrap());
    assert_eq!(parent(&store, here, CHILD).as_deref(), Some(B));
    let own = known(&store, here).remove(0);
    assert_eq!((own.notes.as_deref(), own.is_anothers), (Some(A), false));
}

/// Neither ids nor titles of what only the deleted account had get around.
#[test]
fn nothing_is_left_of_what_another_account_does_not_see() {
    let mut store = Store::open_in_memory().unwrap();
    let [here, travel] = ["home", "travel"].map(|name| named(&mut store, name).id);
    for (millis, made) in [(1, copy(B, A, "Private")), (2, copy(C, B, "Release desk"))] {
        store.copy_conversation(travel, &made, at(millis)).unwrap();
    }
    delete(&mut store, travel, here, Some(&[C]));
    let left = known(&store, here).remove(0);
    assert_eq!(
        (&*left.session, left.copied_from, left.notes, left.title),
        (C, None, None, Some("Release desk".to_owned()))
    );
    let all: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM conversation_copies WHERE session_id = ?1 AND copied_from = '' \
             AND notes_id = ''",
            [C],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!((all, known(&store, here).len()), (1, 1));
}

#[test]
fn an_account_that_sees_nothing_is_left_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    let [here, travel] = ["home", "travel"].map(|name| named(&mut store, name).id);
    store
        .copy_conversation(travel, &copy(B, A, "Private"), at(1))
        .unwrap();
    delete(&mut store, travel, here, Some(&[CHILD]));
    assert!(known(&store, here).is_empty());
}

/// The original was deleted since, but not what this account has under it.
#[test]
fn an_original_the_account_keeps_something_of_is_known_to_it() {
    let mut store = Store::open_in_memory().unwrap();
    let [here, travel] = ["home", "travel"].map(|name| named(&mut store, name).id);
    store
        .link_conversation(here, CHILD, A, Some("Review"), at(1))
        .unwrap();
    store
        .copy_conversation(travel, &copy(B, A, "Release desk"), at(2))
        .unwrap();
    delete(&mut store, travel, here, Some(&[B, CHILD]));
    let left = known(&store, here).remove(0);
    assert_eq!(
        (left.copied_from.as_deref(), left.notes.as_deref()),
        (Some(A), Some(A))
    );
}

#[test]
fn an_account_whose_list_could_not_be_had_is_left_ids_alone() {
    let mut store = Store::open_in_memory().unwrap();
    let [here, travel] = ["home", "travel"].map(|name| named(&mut store, name).id);
    store
        .copy_conversation(travel, &copy(B, A, "Private"), at(1))
        .unwrap();
    delete(&mut store, travel, here, None);
    assert_eq!(
        known(&store, here),
        [ConversationCopyRecord {
            session: B.into(),
            copied_from: Some(A.into()),
            notes: Some(A.into()),
            cwd: None,
            title: None,
            is_title_custom: false,
            made_title: None,
            copied_at: at(1),
            is_anothers: true,
        }]
    );
}

/// The account's own word counts first, then what another one was told last, deleted or not.
#[test]
fn what_is_left_counts_by_when_it_was_said() {
    for (own, third, expected) in [
        (Some(1), Some(3), "Own"),
        (None, Some(3), "Third"),
        (None, Some(1), "Travel"),
        (None, None, "Travel"),
    ] {
        let mut store = Store::open_in_memory().unwrap();
        let [here, travel, office] =
            ["home", "travel", "office"].map(|name| named(&mut store, name).id);
        for (instance, title, said) in [
            (here, "Own", own),
            (travel, "Travel", Some(2)),
            (office, "Third", third),
        ] {
            if let Some(millis) = said {
                store
                    .copy_conversation(instance, &copy(B, A, title), at(millis))
                    .unwrap();
            }
        }
        let before = known(&store, here);
        assert_eq!(before[0].title.as_deref(), Some(expected));
        delete(&mut store, travel, here, Some(&[A, B]));
        assert_eq!(known(&store, here), before, "{expected}");
        let elsewhere = store.conversation_copy(office, B).unwrap();
        assert_eq!(
            elsewhere.and_then(|copy| copy.title).as_deref(),
            third.map(|_| "Third").or(own.map(|_| "Own")),
            "what one account only heard is nobody else's word"
        );
    }
}

#[test]
fn a_deletion_that_fails_leaves_nothing_behind() {
    let mut store = Store::open_in_memory().unwrap();
    let [here, travel] = ["home", "travel"].map(|name| named(&mut store, name).id);
    store
        .copy_conversation(travel, &copy(B, A, "Release desk"), at(1))
        .unwrap();
    store
        .conn
        .execute_batch(
            "CREATE TRIGGER stays BEFORE DELETE ON instances BEGIN \
             SELECT RAISE(ABORT, 'full'); END;",
        )
        .unwrap();
    let rows = |store: &Store| -> i64 {
        let count = "SELECT count(*) FROM conversation_copies";
        store.conn.query_row(count, [], |row| row.get(0)).unwrap()
    };
    let (before, accounts) = (known(&store, here), store.list_instances().unwrap());
    let heir = Heir {
        instance: here,
        sees: Some([A, B].map(str::to_owned).into()),
    };
    assert!(
        store
            .delete_instance_leaving(travel, false, &[heir])
            .is_err()
    );
    assert_eq!(rows(&store), 1);
    assert_eq!(known(&store, here), before);
    assert_eq!(store.list_instances().unwrap(), accounts);
}
