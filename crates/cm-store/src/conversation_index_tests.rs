use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::NewInstanceRecord;

const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const THIRD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";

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
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

fn paths(projects: &[&str]) -> Vec<String> {
    projects
        .iter()
        .map(|project| (*project).to_owned())
        .collect()
}

#[test]
fn the_order_is_replaced_whole_and_an_empty_one_forgets_it() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    assert!(store.conversation_project_order(work).unwrap().is_empty());

    let order = paths(&["/Users/me/b", "/Users/me/a", "/home/zoe/c"]);
    assert!(store.set_conversation_project_order(work, &order).unwrap());
    assert_eq!(store.conversation_project_order(work).unwrap(), order);
    assert!(
        !store.set_conversation_project_order(work, &order).unwrap(),
        "the same order changes nothing"
    );
    assert!(store.conversation_project_order(home).unwrap().is_empty());

    let shorter = paths(&["/Users/me/a"]);
    assert!(
        store
            .set_conversation_project_order(work, &shorter)
            .unwrap()
    );
    assert_eq!(store.conversation_project_order(work).unwrap(), shorter);
    assert!(store.set_conversation_project_order(work, &[]).unwrap());
    assert!(store.conversation_project_order(work).unwrap().is_empty());

    let twice = paths(&["/a", "/a"]);
    assert!(store.set_conversation_project_order(work, &twice).is_err());
    assert!(
        store.conversation_project_order(work).unwrap().is_empty(),
        "nothing of a refused order is kept"
    );
    let nobody = InstanceId::generate();
    assert!(matches!(
        store.set_conversation_project_order(nobody, &shorter),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn a_link_is_replaced_and_says_whether_it_changed() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    assert!(
        store
            .link_conversation(work, SECOND, FIRST, Some("Review"), at(1))
            .unwrap()
    );
    assert!(
        !store
            .link_conversation(work, SECOND, FIRST, Some("Review"), at(2))
            .unwrap()
    );
    assert!(
        store
            .link_conversation(work, THIRD, FIRST, None, at(3))
            .unwrap()
    );
    assert_eq!(
        store.conversation_links(work).unwrap(),
        [
            ConversationLinkRecord {
                session: THIRD.into(),
                parent: FIRST.into(),
                title: None,
                linked_at: at(3),
            },
            ConversationLinkRecord {
                session: SECOND.into(),
                parent: FIRST.into(),
                title: Some("Review".into()),
                linked_at: at(1),
            }
        ]
    );
    assert!(
        store
            .link_conversation(work, SECOND, THIRD, Some("Review"), at(4))
            .unwrap(),
        "a new parent replaces the old one"
    );
    assert_eq!(store.conversation_links(work).unwrap()[0].parent, THIRD);
    assert!(store.unlink_conversation(work, SECOND, at(5)).unwrap());
    assert!(!store.unlink_conversation(work, SECOND, at(6)).unwrap());
    assert!(matches!(
        store.link_conversation(InstanceId::generate(), SECOND, FIRST, None, at(6)),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn a_gone_conversation_takes_its_links_both_ways() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    store
        .link_conversation(work, SECOND, FIRST, None, at(1))
        .unwrap();
    store
        .link_conversation(work, THIRD, SECOND, None, at(2))
        .unwrap();
    store
        .link_conversation(home, THIRD, SECOND, None, at(2))
        .unwrap();
    assert!(store.forget_conversation_links(work, SECOND).unwrap());
    assert!(store.conversation_links(work).unwrap().is_empty());
    assert_eq!(store.conversation_links(home).unwrap().len(), 1);
    assert!(!store.forget_conversation_links(work, SECOND).unwrap());
    assert!(
        !store
            .fill_in_conversation_link(work, THIRD, SECOND, None, at(3))
            .unwrap(),
        "its sub-session is nobody's, whoever remembers better"
    );
}

/// Whose sub-session each of `work`'s is, as the lists have it.
fn places(store: &Store, work: InstanceId) -> Vec<(String, String)> {
    let mut places: Vec<_> = store
        .conversation_links(work)
        .unwrap()
        .into_iter()
        .map(|link| (link.session, link.parent))
        .collect();
    places.sort();
    places
}

fn under(links: &[(&str, &str)]) -> Vec<(String, String)> {
    links
        .iter()
        .map(|(session, parent)| ((*session).to_owned(), (*parent).to_owned()))
        .collect()
}

#[test]
fn the_title_it_was_started_with_stays_wherever_it_is_put() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let title = |store: &Store| store.conversation_links(work).unwrap()[0].title.clone();
    store
        .link_conversation(work, SECOND, FIRST, Some("Review"), at(1))
        .unwrap();
    assert!(
        !store
            .link_conversation(work, SECOND, FIRST, None, at(2))
            .unwrap(),
        "nothing new"
    );
    store
        .link_conversation(work, SECOND, THIRD, None, at(3))
        .unwrap();
    assert_eq!(title(&store).as_deref(), Some("Review"));
    store.unlink_conversation(work, SECOND, at(4)).unwrap();
    store
        .link_conversation(work, SECOND, FIRST, None, at(5))
        .unwrap();
    assert_eq!(title(&store).as_deref(), Some("Review"));
    store
        .link_conversation(work, SECOND, FIRST, Some("Tests"), at(6))
        .unwrap();
    assert_eq!(title(&store).as_deref(), Some("Tests"));
}

#[test]
fn no_link_closes_a_circle() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    for (session, parent) in [(SECOND, FIRST), (THIRD, SECOND)] {
        store
            .link_conversation(work, session, parent, None, at(1))
            .unwrap();
    }
    for (session, parent) in [(FIRST, FIRST), (FIRST, SECOND), (FIRST, THIRD)] {
        assert!(matches!(
            store.link_conversation(work, session, parent, None, at(2)),
            Err(StoreError::ConversationCircle)
        ));
        assert!(
            !store
                .fill_in_conversation_link(work, session, parent, None, at(2))
                .unwrap(),
            "a memory of it is passed over"
        );
    }
    let kept = under(&[(SECOND, FIRST), (THIRD, SECOND)]);
    assert_eq!(places(&store, work), kept);
    assert!(
        store
            .link_conversation(home, FIRST, THIRD, None, at(3))
            .unwrap(),
        "another account's say nothing"
    );
    store.unlink_conversation(work, SECOND, at(4)).unwrap();
    assert!(
        store
            .link_conversation(work, FIRST, THIRD, None, at(5))
            .unwrap(),
        "not below it any more"
    );
}

#[test]
fn a_memory_only_fills_in_what_the_account_never_heard() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let remember = |store: &mut Store, parent: &str, title: Option<&str>| {
        store
            .fill_in_conversation_link(work, SECOND, parent, title, at(1))
            .unwrap()
    };
    assert!(remember(&mut store, FIRST, None));
    assert!(!remember(&mut store, THIRD, Some("Old")), "it is known");
    assert!(remember(&mut store, FIRST, Some("Review")), "a new title");
    assert!(!remember(&mut store, FIRST, Some("Old")), "the first stays");
    assert_eq!(places(&store, work), under(&[(SECOND, FIRST)]));
    let link = &store.conversation_links(work).unwrap()[0];
    assert_eq!(link.title.as_deref(), Some("Review"));

    store.unlink_conversation(work, SECOND, at(2)).unwrap();
    assert!(!remember(&mut store, FIRST, Some("Review")));
    assert!(places(&store, work).is_empty(), "taken out it stays out");
    assert!(
        store
            .link_conversation(work, SECOND, FIRST, None, at(3))
            .unwrap(),
        "until somebody links it again"
    );
    assert!(matches!(
        store.fill_in_conversation_link(InstanceId::generate(), SECOND, FIRST, None, at(4)),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn one_taken_out_before_the_account_heard_of_it_stays_out_too() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    assert!(store.unlink_conversation(work, SECOND, at(1)).unwrap());
    assert!(
        !store
            .fill_in_conversation_link(work, SECOND, FIRST, None, at(2))
            .unwrap()
    );
    assert!(places(&store, work).is_empty());
}

const NEW: &str = "3eaf9c51-b04d-4f6e-a182-4d5e6f708192";
const FOURTH: &str = "4fb0ad62-c15e-4071-b293-5e6f708192a3";

#[test]
fn a_conversation_handed_over_keeps_its_place_and_its_own() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    store
        .link_conversation(work, SECOND, FIRST, Some("Lead"), at(1))
        .unwrap();
    for (session, title) in [(THIRD, "Review"), (FOURTH, "Tests")] {
        store
            .link_conversation(work, session, SECOND, Some(title), at(2))
            .unwrap();
    }
    store
        .link_conversation(home, THIRD, SECOND, None, at(2))
        .unwrap();
    let hand_over = |store: &mut Store| {
        store
            .hand_over_conversation_links(work, SECOND, NEW, at(9))
            .unwrap()
    };
    assert!(hand_over(&mut store));
    let after = under(&[(SECOND, FIRST), (THIRD, NEW), (NEW, FIRST), (FOURTH, NEW)]);
    let mut expected = after.clone();
    expected.sort();
    assert_eq!(places(&store, work), expected);
    let links = store.conversation_links(work).unwrap();
    let of = |session: &str| links.iter().find(|link| link.session == session).unwrap();
    assert_eq!(of(THIRD).title.as_deref(), Some("Review"));
    assert_eq!(of(THIRD).linked_at, at(9), "it was put there now");
    assert_eq!(of(NEW).title.as_deref(), Some("Lead"));
    assert_eq!(places(&store, home), under(&[(THIRD, SECOND)]));
    assert!(!hand_over(&mut store), "said again it changes nothing");
}

#[test]
fn a_place_the_account_knows_already_outlasts_a_hand_over() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .link_conversation(work, SECOND, FIRST, None, at(1))
        .unwrap();
    store
        .link_conversation(work, NEW, THIRD, None, at(1))
        .unwrap();
    assert!(
        !store
            .hand_over_conversation_links(work, SECOND, NEW, at(2))
            .unwrap()
    );
    assert_eq!(
        places(&store, work),
        under(&[(SECOND, FIRST), (NEW, THIRD)])
    );

    store.unlink_conversation(work, NEW, at(3)).unwrap();
    store
        .hand_over_conversation_links(work, SECOND, NEW, at(4))
        .unwrap();
    assert_eq!(places(&store, work), under(&[(SECOND, FIRST)]), "nobody's");
}

/// As a window had linked a copy to the one it was made from.
#[test]
fn one_kept_under_its_former_goes_beside_it() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .link_conversation(work, SECOND, FIRST, Some("Lead"), at(1))
        .unwrap();
    store
        .link_conversation(work, NEW, SECOND, None, at(2))
        .unwrap();
    store
        .link_conversation(work, THIRD, SECOND, None, at(2))
        .unwrap();
    store
        .hand_over_conversation_links(work, SECOND, NEW, at(3))
        .unwrap();
    assert_eq!(
        places(&store, work),
        under(&[(SECOND, FIRST), (THIRD, NEW), (NEW, FIRST)])
    );
}

#[test]
fn one_handed_over_that_is_nobodys_stays_nobodys() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store.unlink_conversation(work, SECOND, at(1)).unwrap();
    store
        .hand_over_conversation_links(work, SECOND, NEW, at(2))
        .unwrap();
    assert!(
        !store
            .fill_in_conversation_link(work, NEW, FIRST, None, at(3))
            .unwrap()
    );
    assert!(places(&store, work).is_empty());
}

#[test]
fn a_former_that_was_put_under_its_successor_closes_no_circle() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .link_conversation(work, SECOND, NEW, None, at(1))
        .unwrap();
    store
        .link_conversation(work, THIRD, SECOND, None, at(1))
        .unwrap();
    store
        .hand_over_conversation_links(work, SECOND, NEW, at(2))
        .unwrap();
    assert_eq!(places(&store, work), under(&[(SECOND, NEW), (THIRD, NEW)]));
}

/// `/clear`: the conversation left behind keeps the sub-sessions that are closed.
#[test]
fn those_open_go_along_to_the_next_session_and_the_others_stay() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .link_conversation(work, SECOND, FIRST, Some("Lead"), at(1))
        .unwrap();
    for session in [THIRD, FOURTH] {
        store
            .link_conversation(work, session, SECOND, None, at(2))
            .unwrap();
    }
    let elsewhere = "5fc1be73-d26f-4182-83a4-6f708192a3b4";
    store
        .link_conversation(work, elsewhere, FIRST, None, at(2))
        .unwrap();
    let open = [THIRD.to_owned(), elsewhere.to_owned()];
    assert!(
        store
            .follow_conversation_links(work, (SECOND, NEW), &open, at(3))
            .unwrap()
    );
    let mut expected = under(&[
        (SECOND, FIRST),
        (THIRD, NEW),
        (NEW, FIRST),
        (FOURTH, SECOND),
        (elsewhere, FIRST),
    ]);
    expected.sort();
    assert_eq!(places(&store, work), expected);
    assert!(
        !store
            .follow_conversation_links(work, (SECOND, NEW), &open, at(4))
            .unwrap()
    );
}

/// 0.1.73 and earlier took any link.
#[test]
fn circles_let_in_once_lose_their_oldest_link() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let write = |store: &Store, session: &str, parent: &str, millis: i64| {
        store
            .conn
            .execute(
                "INSERT INTO conversation_links                  (instance_id, session_id, parent_id, title, linked_at)                  VALUES (?1, ?2, ?3, NULL, ?4)",
                params![work.to_string(), session, parent, millis],
            )
            .unwrap();
    };
    write(&store, FIRST, SECOND, 3);
    write(&store, SECOND, THIRD, 1);
    write(&store, THIRD, FIRST, 2);
    write(&store, FOURTH, THIRD, 9);
    assert_eq!(store.untie_conversation_links().unwrap(), 1);
    assert_eq!(
        places(&store, work),
        under(&[(FIRST, SECOND), (THIRD, FIRST), (FOURTH, THIRD)])
    );
    assert_eq!(store.untie_conversation_links().unwrap(), 0);
}

#[test]
fn only_the_newest_links_are_kept() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let session = |index: usize| format!("00000000-0000-4000-8000-{index:012}");
    for index in 0..=MAX_CONVERSATION_LINKS {
        let millis = i64::try_from(index).unwrap();
        store
            .link_conversation(work, &session(index + 1), FIRST, None, at(millis))
            .unwrap();
    }
    let links = store.conversation_links(work).unwrap();
    assert_eq!(links.len(), MAX_CONVERSATION_LINKS);
    assert!(
        !links.iter().any(|link| link.session == session(1)),
        "the oldest went"
    );
    assert_eq!(links[0].session, session(MAX_CONVERSATION_LINKS + 1));
}

#[test]
fn those_the_account_was_not_told_of_itself_come_last_and_go_first() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let told = MAX_CONVERSATION_LINKS - 3;
    let filled = store.conn.execute(
        "WITH RECURSIVE nth (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM nth WHERE n < ?2) \
         INSERT INTO conversation_links (instance_id, session_id, parent_id, linked_at) \
         SELECT ?1, printf('00000000-0000-4000-8000-%012d', n), ?3, n FROM nth",
        params![work.to_string(), i64::try_from(told).unwrap(), FIRST],
    );
    assert_eq!(filled.unwrap(), told);
    // By one that is still there, and by two that are gone.
    for (session, linked_at) in [(SECOND, 0), (THIRD, -9000), (FOURTH, -8000)] {
        store
            .conn
            .execute(
                "INSERT INTO conversation_links (instance_id, session_id, parent_id, linked_at) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![work.to_string(), session, FIRST, linked_at],
            )
            .unwrap();
    }
    let mut last = |now: i64, session: &str| {
        store
            .link_conversation(work, session, FIRST, None, at(now))
            .unwrap();
        let links = store.conversation_links(work).unwrap();
        assert_eq!(links.len(), MAX_CONVERSATION_LINKS);
        assert_eq!(links[0].session, session);
        let last = links.last().unwrap();
        (last.session.clone(), last.linked_at)
    };
    let new = |nth: u32| format!("11111111-0000-4000-8000-{nth:012}");
    assert_eq!(last(9100, &new(1)), (FOURTH.to_owned(), at(8000)));
    assert_eq!(last(9200, &new(2)), (THIRD.to_owned(), at(9000)));
    let oldest = "00000000-0000-4000-8000-000000000001".to_owned();
    assert_eq!(last(9300, &new(3)), (oldest, at(1)));
}

#[test]
fn everything_goes_with_the_account() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .set_conversation_project_order(work, &paths(&["/a"]))
        .unwrap();
    store
        .link_conversation(work, SECOND, FIRST, None, at(1))
        .unwrap();
    store.delete_instance(work, false).unwrap();
    assert!(store.conversation_project_order(work).unwrap().is_empty());
    assert!(store.conversation_links(work).unwrap().is_empty());
}
