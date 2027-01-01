use std::collections::HashSet;

use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use jiff::Timestamp;
use rusqlite::params;

use crate::{Heir, MAX_CONVERSATION_LINKS, NewInstanceRecord, Store};

const LEAD: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const OTHER: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const CHILD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const SECOND: &str = "3eaf9c51-b04d-4f6e-a182-4d5e6f708192";
const THIRD: &str = "4fb0ad62-c15e-4071-b293-5e6f708192a3";
const COPY: &str = "50c1be73-d26f-4182-83a4-6f708192a3b4";

/// An account's conversation, the one it is under, its title and when the account was told.
type Row = (InstanceId, String, String, Option<String>, i64);

struct Accounts {
    store: Store,
    /// The one that is deleted.
    work: InstanceId,
    home: InstanceId,
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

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

impl Accounts {
    fn new() -> Self {
        let mut store = Store::open_in_memory().unwrap();
        let work = account(&mut store, "Work");
        let home = account(&mut store, "Home");
        Self { store, work, home }
    }

    fn told(&mut self, account: InstanceId, session: &str, parent: Option<&str>, now: i64) {
        let store = &mut self.store;
        let told = match parent {
            Some(parent) => {
                let title = format!("{} under {}", &session[..2], &parent[..2]);
                store.link_conversation(account, session, parent, Some(&title), at(now))
            }
            None => store.unlink_conversation(account, session, at(now)),
        };
        assert!(told.unwrap());
    }

    /// Work is deleted, of whose conversations Home sees `seen`.
    fn deletes(&mut self, seen: Option<&[&str]>) {
        self.deletes_another(self.work, seen);
    }

    fn deletes_another(&mut self, account: InstanceId, seen: Option<&[&str]>) {
        let sees = seen.map(|seen| seen.iter().map(|&session| session.to_owned()).collect());
        let heir = Heir {
            instance: self.home,
            sees,
        };
        self.store
            .delete_instance_leaving(account, false, &[heir])
            .unwrap();
    }

    fn goes_by(&mut self, session: &str, parent: Option<&str>) -> bool {
        self.store
            .go_by_conversation_link(self.home, session, parent, None)
            .unwrap()
    }

    fn rows(&self) -> Vec<Row> {
        let mut statement = self
            .store
            .conn
            .prepare(
                "SELECT instance_id, session_id, parent_id, title, linked_at \
                 FROM conversation_links ORDER BY instance_id, session_id",
            )
            .unwrap();
        let rows = statement.query_map([], |row| {
            let account: String = row.get(0)?;
            Ok((
                account.parse().unwrap(),
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        });
        rows.unwrap().collect::<Result<_, _>>().unwrap()
    }

    fn at_home(&self) -> Vec<Row> {
        let rows = self.rows().into_iter();
        rows.filter(|(account, ..)| *account == self.home).collect()
    }

    /// One Home was not told of itself: an account that is gone was, at `told`.
    fn left(&self, session: &str, parent: &str, title: Option<&str>, told: i64) -> Row {
        let title = title.map(str::to_owned);
        (
            self.home,
            session.to_owned(),
            parent.to_owned(),
            title,
            -told,
        )
    }
}

#[test]
fn an_account_goes_on_by_the_word_of_one_that_is_deleted() {
    let mut accounts = Accounts::new();
    let work = accounts.work;
    accounts.told(work, CHILD, Some(OTHER), 1);
    accounts.told(work, CHILD, Some(LEAD), 2);
    accounts.told(work, SECOND, Some(LEAD), 1);
    accounts.told(work, SECOND, None, 2);
    let asked = accounts.store.conversations_told_of(work).unwrap();
    assert_eq!(
        asked,
        HashSet::from([CHILD, LEAD, SECOND].map(String::from))
    );
    accounts.store.rewritten_links().unwrap();

    accounts.deletes(Some(&[CHILD, LEAD, SECOND]));
    assert_eq!(
        accounts.rows(),
        [
            accounts.left(CHILD, LEAD, Some("2d under 0b"), 2),
            accounts.left(SECOND, "", Some("3e under 0b"), 2),
        ]
    );
    let heard: Vec<_> = accounts.store.rewritten_links().unwrap();
    assert!(heard.iter().any(|(account, _)| *account == accounts.home));
    // What a window remembers does not put back what was taken out.
    let home = accounts.home;
    let remembered = accounts
        .store
        .fill_in_conversation_link(home, SECOND, LEAD, None, at(9));
    assert!(!remembered.unwrap());
}

#[test]
fn of_what_an_account_cannot_see_neither_an_id_nor_a_title_stays() {
    let mut accounts = Accounts::new();
    let work = accounts.work;
    accounts.told(work, CHILD, Some(LEAD), 1);
    accounts.told(work, SECOND, Some(OTHER), 1);
    accounts.told(work, THIRD, Some(CHILD), 1);
    accounts.deletes(Some(&[CHILD, OTHER]));
    assert_eq!(
        accounts.rows(),
        [accounts.left(CHILD, "", Some("2d under 0b"), 1)]
    );
}

#[test]
fn where_nobody_knows_what_an_account_sees_no_title_stays() {
    let mut accounts = Accounts::new();
    let work = accounts.work;
    accounts.told(work, CHILD, Some(LEAD), 1);
    accounts.deletes(None);
    assert_eq!(accounts.rows(), [accounts.left(CHILD, LEAD, None, 1)]);
}

#[test]
fn what_an_account_was_told_itself_or_another_since_stays_as_it_is() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    let third = account(&mut accounts.store, "Third");
    accounts.told(home, CHILD, Some(OTHER), 1);
    accounts.told(home, SECOND, Some(LEAD), 1);
    accounts.told(home, SECOND, None, 2);
    accounts.told(third, THIRD, Some(OTHER), 3);
    let mut before = accounts.rows();
    for session in [CHILD, SECOND, THIRD] {
        accounts.told(
            work,
            session,
            Some(LEAD),
            if session == THIRD { 2 } else { 4 },
        );
    }
    accounts.deletes(Some(&[CHILD, SECOND, THIRD, LEAD, OTHER]));
    before.sort();
    let mut after = accounts.rows();
    after.sort();
    assert_eq!(after, before);
}

/// What it went by when the conversation was open there last may be out of date.
#[test]
fn an_earlier_word_it_went_by_gives_way_and_closes_no_circle() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    let went_by = accounts
        .store
        .go_by_conversation_link(home, LEAD, Some(CHILD), Some("Old"));
    assert!(went_by.unwrap());
    accounts.told(work, CHILD, Some(LEAD), 2);
    accounts.told(work, LEAD, None, 2);
    // Told so itself, it would close one.
    accounts.told(work, THIRD, Some(SECOND), 1);
    accounts.told(home, SECOND, Some(THIRD), 1);
    let own = accounts.rows().into_iter().find(|row| row.1 == SECOND);

    accounts.deletes(Some(&[CHILD, LEAD, SECOND, THIRD]));
    assert_eq!(
        accounts.rows(),
        [
            accounts.left(LEAD, "", Some("Old"), 2),
            accounts.left(CHILD, LEAD, Some("2d under 0b"), 2),
            own.unwrap(),
            accounts.left(THIRD, "", Some("4f under 3e"), 1),
        ]
    );
}

#[test]
fn what_is_left_gives_way_to_what_another_account_is_told_later() {
    let mut accounts = Accounts::new();
    let work = accounts.work;
    let third = account(&mut accounts.store, "Third");
    accounts.told(third, CHILD, Some(OTHER), 1);
    accounts.told(third, SECOND, Some(OTHER), 4);
    accounts.told(work, CHILD, Some(LEAD), 3);
    accounts.told(work, SECOND, Some(LEAD), 3);
    accounts.deletes(Some(&[CHILD, SECOND, LEAD, OTHER]));
    let left = accounts.left(CHILD, LEAD, Some("2d under 0b"), 3);
    assert_eq!(accounts.at_home(), std::slice::from_ref(&left));
    assert!(!accounts.goes_by(CHILD, Some(OTHER)), "said before");
    assert_eq!(accounts.at_home(), std::slice::from_ref(&left));

    accounts.told(third, CHILD, Some(OTHER), 5);
    assert!(accounts.goes_by(CHILD, Some(OTHER)));
    accounts.deletes_another(third, Some(&[CHILD, SECOND, LEAD, OTHER]));
    assert_eq!(
        accounts.rows(),
        [
            accounts.left(CHILD, OTHER, Some("2d under 1c"), 5),
            accounts.left(SECOND, OTHER, Some("3e under 1c"), 4),
        ]
    );
}

#[test]
fn an_account_deleted_later_leaves_nothing_it_was_told_before() {
    let mut accounts = Accounts::new();
    let work = accounts.work;
    let third = account(&mut accounts.store, "Third");
    accounts.told(third, CHILD, Some(OTHER), 1);
    accounts.told(work, CHILD, Some(LEAD), 3);
    accounts.deletes(Some(&[CHILD, LEAD, OTHER]));
    let left = accounts.at_home();
    accounts.deletes_another(third, Some(&[CHILD, LEAD, OTHER]));
    assert_eq!(accounts.rows(), left);
}

/// Another account goes by the later word of the one that is gone, until this one says it again.
#[test]
fn told_again_where_it_was_an_account_is_told_later_than_the_one_that_is_gone() {
    let mut accounts = Accounts::new();
    let work = accounts.work;
    let third = account(&mut accounts.store, "Third");
    accounts.told(third, CHILD, Some(OTHER), 1);
    accounts.told(work, CHILD, Some(LEAD), 3);
    accounts.deletes(Some(&[CHILD, LEAD]));
    accounts.told(third, CHILD, Some(OTHER), 5);
    let again = accounts
        .store
        .link_conversation(third, CHILD, OTHER, None, at(6));
    assert!(!again.unwrap(), "nobody was told since");
    assert!(accounts.goes_by(CHILD, Some(OTHER)));
}

#[test]
fn a_hand_over_takes_along_what_the_account_goes_by_and_no_earlier_word() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    let third = account(&mut accounts.store, "Third");
    // Put elsewhere since, still there, and put elsewhere once Work was gone.
    for (session, before) in [(CHILD, LEAD), (SECOND, OTHER)] {
        accounts.told(third, session, Some(before), 1);
    }
    for (session, parent) in [(CHILD, OTHER), (SECOND, LEAD), (THIRD, LEAD)] {
        accounts.told(work, session, Some(parent), 3);
    }
    accounts.deletes(Some(&[CHILD, SECOND, THIRD, LEAD, OTHER]));
    accounts.told(third, THIRD, Some(OTHER), 5);

    let store = &mut accounts.store;
    let handed_over = store.hand_over_conversation_links(home, LEAD, COPY, at(9));
    assert!(handed_over.unwrap());
    let taken = "3e under 0b".to_owned();
    assert_eq!(
        accounts.at_home(),
        [
            accounts.left(CHILD, OTHER, Some("2d under 1c"), 3),
            (home, SECOND.to_owned(), COPY.to_owned(), Some(taken), 9),
        ]
    );
}

#[test]
fn an_account_told_of_as_many_as_it_keeps_is_left_no_more() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    let filled = accounts.store.conn.execute(
        "WITH RECURSIVE nth (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM nth WHERE n < ?2) \
         INSERT INTO conversation_links (instance_id, session_id, parent_id, linked_at) \
         SELECT ?1, printf('00000000-0000-4000-8000-%012d', n), ?3, n FROM nth",
        params![
            home.to_string(),
            i64::try_from(MAX_CONVERSATION_LINKS).unwrap(),
            LEAD
        ],
    );
    assert_eq!(filled.unwrap(), MAX_CONVERSATION_LINKS);
    accounts.told(work, CHILD, Some(LEAD), 9000);
    accounts.deletes(Some(&[CHILD, LEAD]));
    assert_eq!(accounts.at_home().len(), MAX_CONVERSATION_LINKS);
    assert!(accounts.at_home().iter().all(|row| row.1 != CHILD));
}

#[test]
fn a_delete_that_fails_half_way_leaves_every_link_as_it_was() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    accounts.told(work, CHILD, Some(LEAD), 1);
    accounts.told(home, SECOND, Some(LEAD), 1);
    accounts.store.rewritten_links().unwrap();
    let before = accounts.rows();
    accounts
        .store
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER stop AFTER DELETE ON main.instances BEGIN \
             SELECT RAISE(ABORT, 'the disk is full'); END",
        )
        .unwrap();
    let heir = Heir {
        instance: home,
        sees: Some([CHILD, LEAD].map(String::from).into()),
    };
    let deleted = accounts.store.delete_instance_leaving(work, false, &[heir]);
    deleted.unwrap_err();
    assert_eq!(accounts.rows(), before);
    assert!(accounts.store.instance(work).unwrap().is_some());
    assert!(accounts.store.rewritten_links().unwrap().is_empty());
}
