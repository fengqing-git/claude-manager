use uuid::Uuid;

use super::{Standing, of};
use crate::chat::session_owner::{Consent, Login, Owners};

const ACME: Uuid = Uuid::from_u128(1);
const OTHER: Uuid = Uuid::from_u128(2);

/// Agrees for one organization, or for none.
struct Agrees(Option<Uuid>);

impl Consent for Agrees {
    fn has_agreed(&self, organization: Uuid) -> bool {
        self.0 == Some(organization)
    }
}

fn login(account: u128, organization: Uuid) -> Login {
    Login {
        account: Uuid::from_u128(account),
        organization,
    }
}

fn owned_by(owner: Login) -> Owners {
    Owners {
        logins: vec![owner],
        ..Owners::default()
    }
}

#[test]
fn another_sign_in_of_an_agreed_organization_is_copied_to() {
    let owners = owned_by(login(10, ACME));
    let found = of(&owners, Some(login(11, ACME)), &Agrees(Some(ACME)));
    assert_eq!(found, Standing::Agreed { organization: ACME });
}

#[test]
fn without_consent_it_names_the_organization_to_agree_for() {
    let owners = owned_by(login(10, ACME));
    for consent in [Agrees(None), Agrees(Some(OTHER))] {
        let found = of(&owners, Some(login(11, ACME)), &consent);
        assert_eq!(found, Standing::NotAgreed { organization: ACME });
    }
}

#[test]
fn another_organization_is_never_answered_even_where_agreed() {
    let agreed = Agrees(Some(ACME));
    let owners = owned_by(login(10, OTHER));
    assert_eq!(
        of(&owners, Some(login(11, ACME)), &agreed),
        Standing::OtherOrganization
    );
    let mixed = Owners {
        organizations: vec![OTHER],
        ..owned_by(login(10, ACME))
    };
    assert_eq!(
        of(&mixed, Some(login(11, ACME)), &agreed),
        Standing::OtherOrganization
    );
}

#[test]
fn what_cannot_be_told_is_left_to_the_person() {
    let agreed = Agrees(Some(ACME));
    let owners = owned_by(login(10, ACME));
    assert_eq!(of(&owners, None, &agreed), Standing::Unknown);
    let withheld = Owners {
        is_withheld: true,
        ..owned_by(login(10, ACME))
    };
    let unreadable = Owners {
        is_unreadable: true,
        ..owned_by(login(10, ACME))
    };
    let two = Owners {
        logins: vec![login(10, ACME), login(12, ACME)],
        ..Owners::default()
    };
    for owners in [withheld, unreadable, two] {
        assert_eq!(
            of(&owners, Some(login(11, ACME)), &agreed),
            Standing::Unknown
        );
    }
}
