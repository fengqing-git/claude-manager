use super::*;

const SALT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
const SEAT: &str = "seat@example.com";
const OWN: &str = "own@example.com";

fn listing(emails: &[&str]) -> Restricted {
    Restricted::new(
        SALT.into(),
        emails.iter().map(|email| seat_hash(SALT, email)).collect(),
    )
}

fn watching(id: InstanceId, email: Option<&str>) -> CopyCheckRecord {
    CopyCheckRecord::Watching {
        instance: id,
        email: email.map(str::to_owned),
    }
}

fn blocked(id: InstanceId, email: &str) -> CopyCheckRecord {
    CopyCheckRecord::Blocked {
        instance: id,
        email: email.into(),
    }
}

/// What the loop would write now, written.
fn save(copies: &SeatCopies) -> Vec<CopyCheckRecord> {
    let unsaved = copies.unsaved();
    for record in &unsaved {
        copies.saved(record);
    }
    unsaved
}

#[test]
fn nothing_is_restricted_until_a_list_says_so() {
    let copies = SeatCopies::default();
    let id = InstanceId::generate();
    copies.observe(id, Some(SEAT));
    assert_eq!(copies.restricted(), None);
    assert!(!copies.is_restricted(SEAT));
    assert!(!copies.is_account_restricted(id));
    assert!(copies.set_restricted(listing(&[SEAT])));
    assert!(!copies.set_restricted(listing(&[SEAT])), "the same list");
    assert!(copies.is_restricted(" Seat@Example.com"));
    assert!(!copies.is_restricted("other@example.com"));
    assert!(copies.is_account_restricted(id));
    assert!(
        !copies.is_blocked(id),
        "an account made here is never blocked"
    );
    copies.set_restricted(listing(&[]));
    assert!(!copies.is_account_restricted(id), "a whitelisted user");
}

#[test]
fn signing_out_in_linux_forgets_the_last_sign_in() {
    let copies = SeatCopies::default();
    let (id, other) = (InstanceId::generate(), InstanceId::generate());
    copies.set_restricted(listing(&[SEAT]));
    copies.remember([(id, SEAT.to_owned()), (other, SEAT.to_owned())]);
    assert!(
        copies.is_account_restricted(id),
        "as the sealed state kept it"
    );
    copies.observe(id, None);
    assert_eq!(copies.last_signed_in(id), None);
    assert!(!copies.is_account_restricted(id));
    copies.remember([(id, SEAT.to_owned())]);
    assert!(
        !copies.is_account_restricted(id),
        "what was read this run counts over what was kept"
    );
    assert_eq!(
        copies.last_signed_in(other),
        None,
        "another sign-in's state keeps its own"
    );
    copies.observe(id, Some(" Seat@Example.COM"));
    assert_eq!(copies.last_signed_in(id).as_deref(), Some(SEAT));
}

#[test]
fn a_watched_copy_is_blocked_whenever_it_is_seen_with_a_restricted_seat() {
    let copies = SeatCopies::default();
    let id = InstanceId::generate();
    copies.load(vec![watching(id, Some(OWN))], None);
    assert!(save(&copies).is_empty(), "as the database holds it");
    copies.set_restricted(listing(&[SEAT]));
    assert!(copies.permit(id).is_ok(), "its own account");
    copies.observe(id, Some(SEAT));
    assert_eq!(
        copies.permit(id).unwrap_err().code,
        ErrorCode::AccountCopyRestricted,
        "refused at once, before anything is saved"
    );
    assert!(copies.is_account_restricted(id));
    assert_eq!(copies.blocked(), [id]);
    assert_eq!(save(&copies), [blocked(id, SEAT)]);

    // Nothing Linux says lifts it: only a list that no longer restricts the seat.
    copies.observe(id, None);
    copies.observe(id, Some(OWN));
    assert!(copies.is_blocked(id));
    assert!(save(&copies).is_empty());
    copies.set_restricted(listing(&["other@example.com", SEAT]));
    assert!(copies.is_blocked(id));
    copies.set_restricted(listing(&[]));
    assert!(copies.permit(id).is_ok());
    assert_eq!(save(&copies), [watching(id, Some(SEAT))], "watched again");

    // Still watched: the next restricted sign-in blocks it again.
    copies.set_restricted(listing(&[SEAT]));
    assert!(
        copies.is_blocked(id),
        "a list restricts what it was last seen with"
    );
    assert_eq!(save(&copies), [blocked(id, SEAT)]);
}

#[test]
fn a_second_sign_in_restricts_and_blocks_as_the_first_does() {
    let copies = SeatCopies::default();
    let id = InstanceId::generate();
    copies.load(vec![watching(id, Some(OWN))], None);
    copies.set_restricted(listing(&[SEAT]));
    copies.observe(id, Some(OWN));
    assert!(!copies.is_account_restricted(id));
    copies.observe_second(id, Some(SEAT));
    assert!(copies.is_account_restricted(id));
    assert!(copies.is_blocked(id));
    assert_eq!(save(&copies), [blocked(id, SEAT)]);

    let later = InstanceId::generate();
    let copies = SeatCopies::default();
    copies.load(vec![watching(later, Some(OWN))], None);
    copies.observe_second(later, Some(SEAT));
    assert!(!copies.is_blocked(later), "no list yet");
    copies.set_restricted(listing(&[SEAT]));
    assert!(copies.is_blocked(later), "a list restricts it too");
    copies.observe_second(later, None);
    assert!(copies.is_blocked(later), "only a list lifts it");
}

#[test]
fn a_watched_copy_signed_out_in_linux_is_not_blocked_by_a_list() {
    let copies = SeatCopies::default();
    let id = InstanceId::generate();
    copies.load(vec![watching(id, Some(SEAT))], None);
    copies.observe(id, None);
    assert_eq!(save(&copies), [watching(id, None)]);
    copies.set_restricted(listing(&[SEAT]));
    assert!(!copies.is_blocked(id));
    copies.observe(id, Some(SEAT));
    assert!(copies.is_blocked(id));
}

#[test]
fn the_address_a_copy_names_only_ever_blocks() {
    let copies = SeatCopies::default();
    let (named, unnamed) = (InstanceId::generate(), InstanceId::generate());
    copies.watch(named, Some(SEAT.into()));
    copies.watch(unnamed, None);
    assert!(save(&copies).is_empty(), "the import wrote them");
    copies.set_restricted(listing(&[SEAT]));
    assert!(copies.is_blocked(named), "the list came after the import");
    assert!(!copies.is_blocked(unnamed));
    copies.observe(unnamed, Some(SEAT));
    assert!(copies.is_blocked(unnamed));

    // A copy imported over a blocked account keeps it blocked.
    copies.watch(named, Some(OWN.into()));
    assert!(copies.is_blocked(named));
}

#[test]
fn an_unknown_list_changes_nothing() {
    let copies = SeatCopies::default();
    let (id, other) = (InstanceId::generate(), InstanceId::generate());
    copies.load(vec![blocked(id, SEAT), watching(other, Some(SEAT))], None);
    assert!(copies.is_blocked(id), "still blocked after a restart");
    assert!(!copies.is_blocked(other), "nothing is restricted yet");
    copies.observe(other, Some(SEAT));
    assert!(!copies.is_blocked(other));
    assert!(save(&copies).is_empty());
}

#[test]
fn the_list_kept_applies_at_startup_and_is_saved_when_replaced() {
    let copies = SeatCopies::default();
    let id = InstanceId::generate();
    let kept = listing(&[SEAT]).record();
    copies.load(vec![watching(id, Some(SEAT))], Some(kept));
    assert!(copies.is_blocked(id));
    assert!(copies.is_restricted(SEAT));
    assert_eq!(copies.unsaved_restricted(), None, "loaded, not changed");
    assert_eq!(save(&copies), [blocked(id, SEAT)]);

    copies.set_restricted(listing(&[]));
    let (number, record) = copies.unsaved_restricted().unwrap();
    assert!(record.hashes.is_empty());
    copies.set_restricted(listing(&[OWN]));
    copies.saved_restricted(number);
    let (newer, record) = copies.unsaved_restricted().unwrap();
    assert_eq!(
        record.hashes,
        [seat_hash(SALT, OWN)],
        "the newer one is due"
    );
    copies.saved_restricted(newer);
    assert_eq!(copies.unsaved_restricted(), None);
}

#[test]
fn forgets_an_account_that_is_gone() {
    let copies = SeatCopies::default();
    let id = InstanceId::generate();
    copies.load(vec![blocked(id, SEAT)], None);
    copies.observe(id, Some(SEAT));
    copies.forget(id);
    assert!(copies.permit(id).is_ok());
    assert_eq!(copies.last_signed_in(id), None);
    assert!(copies.unsaved().is_empty());
}
