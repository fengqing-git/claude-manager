use std::collections::HashSet;

use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use jiff::Timestamp;
use rusqlite::params;

use crate::{MAX_CONVERSATION_LINKS, NewInstanceRecord, Store, StoreError};

const LEAD: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const OTHER: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const CHILD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const SECOND: &str = "3eaf9c51-b04d-4f6e-a182-4d5e6f708192";
const THIRD: &str = "4fb0ad62-c15e-4071-b293-5e6f708192a3";
const COPY: &str = "50c1be73-d26f-4182-83a4-6f708192a3b4";

struct Accounts {
    store: Store,
    work: InstanceId,
    home: InstanceId,
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

impl Accounts {
    fn new() -> Self {
        let mut store = Store::open_in_memory().unwrap();
        let work = account(&mut store, "Work");
        let home = account(&mut store, "Home");
        Self { store, work, home }
    }

    fn told(&mut self, account: InstanceId, session: &str, parent: &str, title: &str, now: i64) {
        self.store
            .link_conversation(account, session, parent, Some(title), at(now))
            .unwrap();
    }

    fn goes_by(&mut self, session: &str, parent: Option<&str>) -> bool {
        self.store
            .go_by_conversation_link(self.home, session, parent, None)
            .unwrap()
    }

    /// What an earlier window remembers, handed to the account that was told nothing.
    fn remembers(&mut self, session: &str, parent: &str) -> bool {
        self.store
            .fill_in_conversation_link(self.home, session, parent, Some("Old"), at(90))
            .unwrap()
    }

    /// Each of the account's sub-sessions, with whom it is under and its title.
    fn at_home(&self) -> Vec<(String, String, Option<String>)> {
        let links = self.store.conversation_links(self.home).unwrap();
        let mut places: Vec<_> = links
            .into_iter()
            .map(|link| (link.session, link.parent, link.title))
            .collect();
        places.sort();
        places
    }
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

fn row(session: &str, parent: &str, title: Option<&str>) -> (String, String, Option<String>) {
    (
        session.to_owned(),
        parent.to_owned(),
        title.map(str::to_owned),
    )
}

#[test]
fn an_account_goes_by_anothers_word_until_it_is_told_itself() {
    let mut accounts = Accounts::new();
    assert!(accounts.goes_by(CHILD, Some(LEAD)));
    assert!(!accounts.goes_by(CHILD, Some(LEAD)), "nothing new");
    assert!(accounts.goes_by(CHILD, Some(OTHER)), "it follows");
    assert!(accounts.goes_by(CHILD, None));
    assert!(accounts.at_home().is_empty());
    assert!(accounts.goes_by(CHILD, Some(LEAD)));

    let home = accounts.home;
    let store = &mut accounts.store;
    assert!(
        store
            .link_conversation(home, CHILD, LEAD, None, at(1))
            .unwrap(),
        "where it is already, but told now"
    );
    assert!(!accounts.goes_by(CHILD, Some(OTHER)));
    assert_eq!(accounts.at_home(), [row(CHILD, LEAD, None)]);
    accounts
        .store
        .unlink_conversation(home, CHILD, at(2))
        .unwrap();
    assert!(!accounts.goes_by(CHILD, Some(LEAD)), "nor put back");
}

#[test]
fn anothers_word_closes_no_circle() {
    let mut accounts = Accounts::new();
    let home = accounts.home;
    accounts.told(home, LEAD, CHILD, "Lead", 1);
    assert!(accounts.goes_by(CHILD, Some(LEAD)), "it is nobody's then");
    assert_eq!(accounts.at_home(), [row(LEAD, CHILD, Some("Lead"))]);
}

#[test]
fn an_account_told_of_as_many_as_it_keeps_goes_by_no_more() {
    let mut accounts = Accounts::new();
    let kept = i64::try_from(MAX_CONVERSATION_LINKS).unwrap();
    let filled = accounts.store.conn.execute(
        "WITH RECURSIVE nth (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM nth WHERE n < ?2) \
         INSERT INTO conversation_links (instance_id, session_id, parent_id, linked_at) \
         SELECT ?1, printf('00000000-0000-4000-8000-%012d', n), ?3, n FROM nth",
        params![accounts.home.to_string(), kept, LEAD],
    );
    assert_eq!(filled.unwrap(), MAX_CONVERSATION_LINKS);
    accounts.store.rewritten_links().unwrap();
    assert!(!accounts.goes_by(CHILD, Some(LEAD)));
    // Said to have changed, it would be asked for again at once, and for ever.
    assert!(accounts.store.rewritten_links().unwrap().is_empty());
    assert_eq!(accounts.at_home().len(), MAX_CONVERSATION_LINKS);
}

#[test]
fn a_memory_does_not_count_against_what_another_account_was_told() {
    let mut accounts = Accounts::new();
    let work = accounts.work;
    accounts.told(work, CHILD, OTHER, "Review", 1);
    accounts
        .store
        .unlink_conversation(work, SECOND, at(1))
        .unwrap();
    for session in [CHILD, SECOND] {
        assert!(!accounts.remembers(session, LEAD));
    }
    // What the other one goes by itself is nobody's word.
    accounts
        .store
        .go_by_conversation_link(work, THIRD, Some(OTHER), None)
        .unwrap();
    assert!(accounts.remembers(THIRD, LEAD));
    assert_eq!(accounts.at_home(), [row(THIRD, LEAD, Some("Old"))]);

    assert!(accounts.goes_by(CHILD, Some(OTHER)));
    assert!(!accounts.remembers(CHILD, OTHER), "nor its title");
}

#[test]
fn what_goes_on_under_another_id_takes_those_along_that_only_another_account_has_under_it() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    for (session, title) in [(CHILD, "Review"), (SECOND, "Tests"), (THIRD, "Docs")] {
        accounts.told(work, session, LEAD, title, 1);
    }
    // The account was told otherwise of one, and went by an earlier word on the next.
    accounts.told(home, SECOND, OTHER, "Mine", 1);
    assert!(accounts.goes_by(THIRD, Some(LEAD)));
    accounts.told(work, THIRD, OTHER, "Docs", 2);

    let mut hand_over = || {
        accounts
            .store
            .hand_over_conversation_links(home, LEAD, COPY, at(3))
            .unwrap()
    };
    assert!(hand_over());
    assert!(!hand_over(), "said again it changes nothing");
    assert_eq!(
        accounts.at_home(),
        [
            row(CHILD, COPY, Some("Review")),
            row(SECOND, OTHER, Some("Mine"))
        ]
    );
    assert!(!accounts.goes_by(CHILD, Some(LEAD)), "it was told so");
    let links = accounts.store.conversation_links(work).unwrap();
    let under_lead = links.iter().filter(|link| link.parent == LEAD);
    assert_eq!(under_lead.count(), 2, "the other's own stay as they are");
}

#[test]
fn one_above_the_former_is_not_taken_along_as_its_sub_session() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    accounts.told(home, LEAD, CHILD, "Lead", 1);
    accounts.told(work, CHILD, LEAD, "Review", 2);
    accounts
        .store
        .hand_over_conversation_links(home, LEAD, COPY, at(3))
        .unwrap();
    assert_eq!(
        accounts.at_home(),
        [
            row(LEAD, CHILD, Some("Lead")),
            row(COPY, CHILD, Some("Lead"))
        ]
    );
}

#[test]
fn one_that_takes_over_goes_under_none_it_takes_along() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    accounts.told(work, CHILD, LEAD, "Review", 1);
    accounts.told(home, COPY, CHILD, "Copy", 2);
    accounts
        .store
        .hand_over_conversation_links(home, LEAD, COPY, at(3))
        .unwrap();
    assert_eq!(accounts.at_home(), [row(CHILD, COPY, Some("Review"))]);
}

#[test]
fn which_conversations_another_account_was_told_of_itself_is_known() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    accounts.told(work, CHILD, LEAD, "Review", 1);
    accounts
        .store
        .unlink_conversation(work, SECOND, at(1))
        .unwrap();
    accounts
        .store
        .go_by_conversation_link(work, THIRD, Some(OTHER), None)
        .unwrap();
    accounts.told(home, COPY, OTHER, "Mine", 1);
    let sessions =
        |of: &[&str]| -> HashSet<String> { of.iter().map(|&session| session.to_owned()).collect() };
    let told = |asked: &[&str]| {
        let store = &accounts.store;
        store.conversations_told_elsewhere(home, &sessions(asked))
    };
    let all = told(&[LEAD, OTHER, CHILD, SECOND, THIRD, COPY, ""]);
    assert_eq!(all.unwrap(), sessions(&[LEAD, CHILD, SECOND]));
    assert_eq!(told(&[CHILD, THIRD]).unwrap(), sessions(&[CHILD]));
    assert!(told(&[]).unwrap().is_empty());
}

/// Which of the others an account goes by is for when they were told, not for what a window adds.
#[test]
fn told_again_it_is_told_last_and_for_a_title_it_is_not() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    let told_at = |accounts: &Accounts, account: InstanceId| {
        let links = accounts.store.conversation_links(account).unwrap();
        links[0].linked_at
    };
    let link = |accounts: &mut Accounts, account: InstanceId, parent: &str, now: i64| {
        accounts
            .store
            .link_conversation(account, CHILD, parent, None, at(now))
            .unwrap()
    };
    assert!(link(&mut accounts, work, LEAD, 1));
    assert!(!link(&mut accounts, work, LEAD, 2), "nothing new");
    assert!(link(&mut accounts, home, OTHER, 3));
    let filled_in =
        accounts
            .store
            .fill_in_conversation_link(work, CHILD, LEAD, Some("Review"), at(4));
    assert!(filled_in.unwrap());
    assert_eq!(told_at(&accounts, work), at(1));

    assert!(link(&mut accounts, work, LEAD, 5), "told since the other");
    assert_eq!(told_at(&accounts, work), at(5));
    assert!(!link(&mut accounts, work, LEAD, 6));
    let links = accounts.store.conversation_links(work).unwrap();
    assert_eq!(links[0].title.as_deref(), Some("Review"));

    let mut take_out = |account, now| {
        accounts
            .store
            .unlink_conversation(account, CHILD, at(now))
            .unwrap()
    };
    assert!(take_out(work, 7) && take_out(home, 8));
    assert!(take_out(work, 9), "told since the other");
    assert!(!take_out(work, 10));
}

/// Home can't see the one that Work has it under.
#[test]
fn one_only_heard_to_be_nobodys_leaves_no_word_that_it_is() {
    type GoesOn = fn(&mut Store, InstanceId, i64) -> Result<bool, StoreError>;
    let ways: [GoesOn; 2] = [
        |store, account, now| store.hand_over_conversation_links(account, CHILD, COPY, at(now)),
        |store, account, now| store.follow_conversation_links(account, (CHILD, COPY), &[], at(now)),
    ];
    for goes_on in ways {
        let is_told = |tells: &dyn Fn(&mut Store, InstanceId) -> Result<bool, StoreError>| {
            let mut accounts = Accounts::new();
            let (work, home) = (accounts.work, accounts.home);
            accounts.told(work, CHILD, LEAD, "Review", 1);
            let store = &mut accounts.store;
            store
                .go_by_conversation_link(home, CHILD, None, Some("Review"))
                .unwrap();
            assert!(goes_on(store, home, 2).unwrap());
            assert!(!goes_on(store, home, 2).unwrap(), "it changes nothing");
            let written = store.rewritten_links().unwrap();
            let (_, at_home) = written.iter().find(|(id, _)| *id == home).unwrap();
            let copy = &at_home[COPY];
            assert_eq!((&copy.parent, copy.told_at), (&None, None));
            assert_eq!(copy.title.as_deref(), Some("Review"));

            assert!(tells(store, work).unwrap());
            let links = store.conversation_links(work).unwrap();
            let copy = links.iter().find(|link| link.session == COPY).unwrap();
            assert_eq!(copy.parent, LEAD);
        };
        is_told(&|store, work| goes_on(store, work, 3));
        is_told(&|store, work| store.fill_in_conversation_link(work, COPY, LEAD, None, at(3)));
        is_told(&|store, work| store.go_by_conversation_link(work, COPY, Some(LEAD), None));
    }
}

/// Claude Code's own `/resume` goes on in the same terminal as a conversation of long ago.
#[test]
fn an_old_conversation_keeps_the_place_another_account_was_told_of() {
    let mut accounts = Accounts::new();
    let (work, home) = (accounts.work, accounts.home);
    accounts.told(home, CHILD, LEAD, "Review", 1);
    accounts.told(work, SECOND, OTHER, "Tests", 1);
    accounts
        .store
        .unlink_conversation(work, THIRD, at(1))
        .unwrap();
    let mut follows = |session: &str| {
        accounts
            .store
            .follow_conversation_links(home, (CHILD, session), &[], at(2))
            .unwrap()
    };
    assert!(!follows(SECOND) && !follows(THIRD));
    assert!(follows(COPY), "nobody ever said");
    assert_eq!(
        accounts.at_home(),
        [
            row(CHILD, LEAD, Some("Review")),
            row(COPY, LEAD, Some("Review"))
        ]
    );
}
