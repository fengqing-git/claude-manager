use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};
use jiff::Timestamp;

use super::*;
use crate::conversation_index::hand_over_links;
use crate::{Heir, NewInstanceRecord};

const PARENT: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const CHILD: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const OTHER: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const NOW: Timestamp = Timestamp::constant(1, 0);

/// Under which each conversation is, `None` where it is nobody's.
type Parents = HashMap<String, Option<String>>;

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: crate::fixture_hardware(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            has_antigravity: false,
            created_at: NOW,
        })
        .unwrap();
    id
}

fn parents<const N: usize>(of: [(&str, Option<&str>); N]) -> Parents {
    of.into_iter()
        .map(|(session, parent)| (session.to_owned(), parent.map(str::to_owned)))
        .collect()
}

fn parents_in(places: ConversationPlaces) -> Parents {
    let places = places.into_iter();
    places
        .map(|(session, place)| (session, place.parent))
        .collect()
}

/// What was written since the last time, which is the account's `work` alone.
fn of_work(store: &mut Store, work: InstanceId) -> Option<Parents> {
    let mut written = store.rewritten_links().unwrap();
    let links = written.pop()?;
    assert!(written.is_empty(), "one account's alone: {written:?}");
    assert_eq!(links.0, work);
    Some(parents_in(links.1))
}

#[test]
fn every_change_is_told_once_whoever_makes_it() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    account(&mut store, "Home");
    assert!(store.rewritten_links().unwrap().is_empty());

    store
        .link_conversation(work, CHILD, PARENT, Some("Review"), NOW)
        .unwrap();
    let linked = parents([(CHILD, Some(PARENT))]);
    assert_eq!(of_work(&mut store, work), Some(linked));
    assert_eq!(of_work(&mut store, work), None, "told already");

    store
        .link_conversation(work, CHILD, OTHER, None, NOW)
        .unwrap();
    let moved = parents([(CHILD, Some(OTHER))]);
    assert_eq!(of_work(&mut store, work), Some(moved), "an upsert");

    store.unlink_conversation(work, CHILD, NOW).unwrap();
    let nobodys = parents([(CHILD, None)]);
    assert_eq!(of_work(&mut store, work), Some(nobodys));

    store
        .link_conversation(work, CHILD, PARENT, None, NOW)
        .unwrap();
    store
        .hand_over_conversation_links(work, PARENT, OTHER, NOW)
        .unwrap();
    let handed_over = parents([(CHILD, Some(OTHER))]);
    assert_eq!(of_work(&mut store, work), Some(handed_over));

    store.forget_claude(work, &[OTHER.to_owned()]).unwrap();
    let left = parents([(CHILD, None)]);
    assert_eq!(of_work(&mut store, work), Some(left), "with its records");

    store.forget_conversation_links(work, CHILD).unwrap();
    assert_eq!(of_work(&mut store, work), Some(parents([])));
}

#[test]
fn what_another_transaction_writes_beside_its_own_is_told_once_it_is_kept() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .link_conversation(work, CHILD, PARENT, None, NOW)
        .unwrap();
    store.rewritten_links().unwrap();

    let tx = store.conn.transaction().unwrap();
    assert!(hand_over_links(&tx, work, PARENT, OTHER, NOW).unwrap());
    tx.rollback().unwrap();
    assert_eq!(of_work(&mut store, work), None, "nothing came of it");

    let tx = store.conn.transaction().unwrap();
    assert!(hand_over_links(&tx, work, PARENT, OTHER, NOW).unwrap());
    tx.commit().unwrap();
    let handed_over = parents([(CHILD, Some(OTHER))]);
    assert_eq!(of_work(&mut store, work), Some(handed_over));
}

#[test]
fn an_accounts_go_with_it_and_a_database_opened_again_tells_all() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cm.db");
    let mut store = Store::open(&path).unwrap();
    let (work, home) = (account(&mut store, "Work"), account(&mut store, "Home"));
    for (instance, parent) in [(work, PARENT), (home, OTHER)] {
        store
            .link_conversation(instance, CHILD, parent, None, NOW)
            .unwrap();
    }
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let told = store.rewritten_links().unwrap().into_iter();
    let mut told: Vec<_> = told
        .map(|(instance, places)| (instance, parents_in(places)))
        .collect();
    told.sort_by_key(|(instance, _)| *instance == home);
    let both = [
        (work, parents([(CHILD, Some(PARENT))])),
        (home, parents([(CHILD, Some(OTHER))])),
    ];
    assert_eq!(told, both);

    store.delete_instance(home, false).unwrap();
    let gone = store.rewritten_links().unwrap();
    assert_eq!(gone, [(home, ConversationPlaces::new())]);
}

#[test]
fn a_place_says_when_the_account_was_told_of_it_if_it_was_or_one_that_is_gone() {
    let mut store = Store::open_in_memory().unwrap();
    let (work, home) = (account(&mut store, "Work"), account(&mut store, "Home"));
    let place = |store: &mut Store| {
        let written = store.rewritten_links().unwrap();
        let mut of_work = written.into_iter().find(|(id, _)| *id == work).unwrap().1;
        of_work.remove(CHILD).unwrap()
    };
    store
        .go_by_conversation_link(work, CHILD, Some(PARENT), Some("Review"))
        .unwrap();
    let mut expected = ConversationPlace {
        parent: Some(PARENT.to_owned()),
        title: Some("Review".to_owned()),
        told_at: None,
        left_at: None,
    };
    assert_eq!(place(&mut store), expected);

    store
        .link_conversation(home, CHILD, OTHER, None, NOW)
        .unwrap();
    let heir = Heir {
        instance: work,
        sees: Some([CHILD, OTHER].map(String::from).into()),
    };
    store.delete_instance_leaving(home, false, &[heir]).unwrap();
    expected.parent = Some(OTHER.to_owned());
    expected.left_at = Some(NOW);
    assert_eq!(place(&mut store), expected);

    store.unlink_conversation(work, CHILD, NOW).unwrap();
    expected = ConversationPlace {
        parent: None,
        told_at: Some(NOW),
        left_at: None,
        ..expected
    };
    assert_eq!(place(&mut store), expected);
}
