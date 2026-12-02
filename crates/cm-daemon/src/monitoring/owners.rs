//! Whose seat each Claude session of a monitored account counts for, by the sign-in it runs with.
//! Nearly always the account's own; a Code tab session of a Claude Desktop signed in to another
//! account counts for that one's seat when it is listed, and for nobody's otherwise: what that
//! person does there is not the account's seat's use. Where the account itself is no seat's, its
//! own sessions are nobody's (`docs/monitoring.md`〈桌面版〉).

use std::collections::VecDeque;

use cm_instance::SessionAccount;

use super::list::{self, Mailboxes};

/// Sessions of other accounts remembered, the oldest going first.
const MAX_OTHERS: usize = 320;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Owner {
    /// The account's own seat.
    Seat,
    /// Another listed seat, by its address as it is reported.
    Listed(String),
    Nobody,
}

/// The sessions that are not the account's own seat's.
#[derive(Debug, Default)]
pub(crate) struct Owners {
    others: VecDeque<(String, Owner)>,
}

impl Owners {
    pub(crate) fn of(&self, session: &str) -> &Owner {
        self.others
            .iter()
            .find(|(id, _)| id == session)
            .map_or(&Owner::Seat, |(_, owner)| owner)
    }

    pub(crate) fn set(&mut self, session: &str, owner: Owner) {
        self.others.retain(|(id, _)| id != session);
        if owner == Owner::Seat {
            return;
        }
        if self.others.len() == MAX_OTHERS {
            self.others.pop_front();
        }
        self.others.push_back((session.to_owned(), owner));
    }

    /// The other listed seats, each with its session.
    pub(crate) fn listed(&self) -> impl Iterator<Item = (&str, &str)> {
        self.others
            .iter()
            .filter_map(|(session, owner)| match owner {
                Owner::Listed(email) => Some((session.as_str(), email.as_str())),
                Owner::Seat | Owner::Nobody => None,
            })
    }
}

/// Whose a line about a session is: `account` as the line says, `known` from the lines before
/// when it does not. `seat` is the account's own, if it is one's. While the list is not known,
/// another account's counts for nobody.
pub(crate) fn owner(
    account: &SessionAccount,
    seat: Option<&str>,
    known: &Owner,
    mailboxes: Option<&Mailboxes>,
) -> Owner {
    match account {
        SessionAccount::Unsaid => known.clone(),
        SessionAccount::Own if seat.is_some() => Owner::Seat,
        SessionAccount::Own => Owner::Nobody,
        SessionAccount::Desktop(email) if seat == Some(list::normalize(email).as_str()) => {
            Owner::Seat
        }
        SessionAccount::Desktop(email) => mailboxes
            .and_then(|mailboxes| mailboxes.find(email))
            .map_or(Owner::Nobody, Owner::Listed),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::list::ListAnswer;
    use super::*;
    use crate::auth::SigningKeys;

    const SALT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const SEAT: &str = "seat@example.com";
    const OTHER: &str = "other@example.com";

    fn mailboxes() -> Mailboxes {
        let answer: ListAnswer = serde_json::from_value(serde_json::json!({
            "salt": SALT,
            "hashes": [list::hash(SALT, SEAT), list::hash(SALT, OTHER)],
            "refreshSeconds": 300,
        }))
        .unwrap();
        Mailboxes::parse(answer, Duration::ZERO, &SigningKeys::default()).unwrap()
    }

    fn desktop(email: &str) -> SessionAccount {
        SessionAccount::Desktop(email.to_owned())
    }

    #[test]
    fn a_session_counts_for_the_seat_it_is_signed_in_to() {
        let list = mailboxes();
        let decide =
            |account: &SessionAccount| owner(account, Some(SEAT), &Owner::Seat, Some(&list));
        assert_eq!(decide(&SessionAccount::Own), Owner::Seat);
        assert_eq!(decide(&desktop("  SEAT@Example.com ")), Owner::Seat);
        assert_eq!(
            decide(&desktop("Other@Example.com")),
            Owner::Listed(OTHER.to_owned())
        );
        assert_eq!(decide(&desktop("me@home.example")), Owner::Nobody);
        // Another account's is nobody's until the list is known.
        assert_eq!(
            owner(&desktop(OTHER), Some(SEAT), &Owner::Seat, None),
            Owner::Nobody
        );
        assert_eq!(
            owner(&desktop(SEAT), Some(SEAT), &Owner::Nobody, None),
            Owner::Seat
        );
    }

    #[test]
    fn without_a_seat_of_its_own_only_claude_desktops_sessions_count() {
        let list = mailboxes();
        let decide = |account: &SessionAccount| owner(account, None, &Owner::Nobody, Some(&list));
        assert_eq!(decide(&SessionAccount::Own), Owner::Nobody);
        assert_eq!(decide(&SessionAccount::Unsaid), Owner::Nobody);
        assert_eq!(decide(&desktop("me@home.example")), Owner::Nobody);
        assert_eq!(
            decide(&desktop("Seat@Example.com")),
            Owner::Listed(SEAT.to_owned())
        );
    }

    #[test]
    fn a_line_that_does_not_say_is_as_the_lines_before_it() {
        let list = mailboxes();
        for known in [Owner::Seat, Owner::Listed(OTHER.to_owned()), Owner::Nobody] {
            let found = owner(&SessionAccount::Unsaid, Some(SEAT), &known, Some(&list));
            assert_eq!(found, known);
        }
    }

    #[test]
    fn sessions_are_the_seats_unless_set_otherwise_and_the_oldest_are_forgotten() {
        let mut owners = Owners::default();
        assert_eq!(owners.of("s"), &Owner::Seat);
        owners.set("s", Owner::Nobody);
        owners.set("t", Owner::Listed(OTHER.to_owned()));
        assert_eq!(owners.of("s"), &Owner::Nobody);
        assert_eq!(owners.listed().collect::<Vec<_>>(), [("t", OTHER)]);
        owners.set("s", Owner::Seat);
        assert_eq!(owners.of("s"), &Owner::Seat);
        for index in 0..MAX_OTHERS {
            owners.set(&format!("more-{index}"), Owner::Nobody);
        }
        assert_eq!(owners.others.len(), MAX_OTHERS);
        assert_eq!(owners.of("t"), &Owner::Seat);
    }
}
