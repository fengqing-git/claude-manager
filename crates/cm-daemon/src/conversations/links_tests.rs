use jiff::Timestamp;

use super::*;

const LEAD: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const OTHER: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const CHILD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";

/// Of one account: a conversation, what it is under, and the second it was told so. 0 where it
/// goes by what another one was told, and the second below it where that one is gone.
type Told = (InstanceId, &'static str, Option<&'static str>, i64);

impl Links {
    /// Where the accounts have these conversations.
    pub(crate) fn of(
        places: impl IntoIterator<Item = (InstanceId, &'static str, ConversationPlace)>,
    ) -> Self {
        let mut accounts = Accounts::new();
        for (instance, session, place) in places {
            let of = accounts.entry(instance).or_default();
            of.insert(session.to_owned(), place);
        }
        Self {
            accounts: RwLock::new(accounts),
            ..Self::new()
        }
    }

    fn told<const N: usize>(told: [Told; N]) -> Self {
        let at = |second: i64| (second > 0).then(|| Timestamp::from_second(second).unwrap());
        Self::of(told.map(|(instance, session, parent, second)| {
            let place = ConversationPlace {
                parent: parent.map(str::to_owned),
                title: None,
                told_at: at(second),
                left_at: at(-second),
            };
            (instance, session, place)
        }))
    }

    fn parent_from(&self, instance: InstanceId, session: &str) -> Option<(Option<String>, bool)> {
        let seen = self.seen_from(instance, session)?;
        Some((seen.parent, seen.is_anothers))
    }
}

fn under(parent: &str) -> Option<String> {
    Some(parent.to_owned())
}

#[test]
fn an_accounts_own_word_counts_and_else_the_one_given_last() {
    let [work, home, third] = [(); 3].map(|()| InstanceId::generate());
    let links = Links::told([
        (work, CHILD, Some(LEAD), 5),
        (third, CHILD, Some(OTHER), 7),
        (work, OTHER, Some(LEAD), 1),
        (home, OTHER, None, 1),
    ]);
    assert_eq!(links.parent_from(work, CHILD), Some((under(LEAD), false)));
    assert_eq!(links.parent_from(home, CHILD), Some((under(OTHER), true)));
    assert_eq!(links.parent_from(home, OTHER), Some((None, false)));
    assert_eq!(links.parent_from(home, LEAD), None, "nobody ever said");
    assert_eq!(links.whose(home, CHILD), Whose::Unheard, "not written down");
}

#[test]
fn a_copy_is_under_another_by_the_id_it_goes_by_unless_it_was_gone_on_from() {
    const COPY: &str = "3eaf9c51-b04d-4f6e-a182-4d5e6f708192";
    const LATER: &str = "4fb0ad62-c15e-4a7f-b293-5e6f708192a3";
    let [work, home] = [(); 2].map(|()| InstanceId::generate());
    // Goes by what another account was told.
    let mut links = Links::told([(work, COPY, Some(LEAD), 0), (work, LATER, Some(OTHER), 5)]);
    let copies = [(COPY, CHILD), (LATER, COPY)].map(|(copy, original)| KnownCopy {
        session: copy.to_owned(),
        copied_from: original.to_owned(),
        known_as: CHILD.to_owned(),
    });
    links.copies = RwLock::new(copies.into());
    let has =
        |id: &str, parent: &str, past: &[&str]| links.has_copy_under(work, (id, parent), past);
    assert!(has(CHILD, LEAD, &[]) && has(CHILD, OTHER, &[]));
    assert!(has(CHILD, LEAD, &[CHILD]));
    assert!(!has(CHILD, LEAD, &[COPY]));
    assert!(!has(CHILD, LEAD, &[LATER]), "it went on from there");
    assert!(has(CHILD, OTHER, &[COPY]));
    assert!(!has(COPY, LEAD, &[]) && !has(CHILD, CHILD, &[]));
    assert!(!links.has_copy_under(home, (CHILD, LEAD), &[]));
}

#[test]
fn taken_out_in_the_account_told_last_it_is_nobodys() {
    let [work, home, third] = [(); 3].map(|()| InstanceId::generate());
    let links = Links::told([(work, CHILD, Some(LEAD), 5), (third, CHILD, None, 7)]);
    assert_eq!(links.parent_from(home, CHILD), Some((None, true)));
}

#[test]
fn what_an_account_only_goes_by_gives_way_to_what_another_was_told_since() {
    let [work, home, third] = [(); 3].map(|()| InstanceId::generate());
    let links = Links::told([
        (work, CHILD, Some(OTHER), 5),
        (home, CHILD, Some(LEAD), 0),
        (home, OTHER, Some(LEAD), 0),
    ]);
    assert_eq!(links.parent_from(home, CHILD), Some((under(OTHER), true)));
    assert_eq!(links.whose(home, CHILD), Whose::Of(LEAD.to_owned()));
    assert!(!links.is_left(home, CHILD));
    // The other account says nothing of it any more, or was never told either.
    assert_eq!(links.parent_from(home, OTHER), Some((under(LEAD), true)));
    assert!(links.is_left(home, OTHER));
    assert_eq!(links.parent_from(third, OTHER), None);
}

#[test]
fn the_word_of_an_account_that_is_gone_counts_by_when_it_was_told() {
    let [work, home, third] = [(); 3].map(|()| InstanceId::generate());
    for (left, parent, is_left) in [(7, LEAD, true), (3, OTHER, false), (5, OTHER, false)] {
        let links = Links::told([
            (work, CHILD, Some(OTHER), 5),
            (home, CHILD, Some(LEAD), -left),
        ]);
        let seen = Some((under(parent), true));
        assert_eq!(links.parent_from(home, CHILD), seen, "told at {left}");
        assert_eq!(links.is_left(home, CHILD), is_left);
        // It was left to that one alone.
        assert_eq!(links.parent_from(third, CHILD), Some((under(OTHER), true)));
        assert_eq!(links.parent_from(work, CHILD), Some((under(OTHER), false)));
        assert!(!links.is_left(work, CHILD));
    }
}

#[test]
fn anothers_word_closes_no_circle() {
    let [work, home, third] = [(); 3].map(|()| InstanceId::generate());
    let links = Links::told([
        (work, CHILD, Some(LEAD), 5),
        (home, LEAD, Some(OTHER), 5),
        (home, OTHER, Some(CHILD), 5),
        (work, OTHER, Some(OTHER), 5),
    ]);
    assert_eq!(links.parent_from(home, CHILD), Some((None, true)));
    assert_eq!(links.parent_from(home, LEAD), Some((under(OTHER), false)));
    assert_eq!(links.parent_from(work, LEAD), Some((under(OTHER), true)));
    assert_eq!(links.parent_from(third, OTHER), Some((None, true)));
}

/// What the account's own links say is what the tools go by: the list says the same.
#[test]
fn what_is_left_stays_where_another_word_would_close_a_circle() {
    let [work, home] = [(); 2].map(|()| InstanceId::generate());
    let links = Links::told([
        (home, CHILD, Some(LEAD), -7),
        (work, LEAD, Some(CHILD), 5),
        (home, LEAD, None, 0),
    ]);
    assert_eq!(links.parent_from(home, CHILD), Some((under(LEAD), true)));
    assert_eq!(links.parent_from(home, LEAD), Some((None, true)));
}
