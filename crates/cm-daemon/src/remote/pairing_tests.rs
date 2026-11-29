use std::time::Duration;

use cm_proto::PairingView;
use cm_remote::{
    DeviceId, PairingInvite, PairingOffer, PairingRequest, PhoneHello, Platform, ProtocolVersions,
    StaticKeypair,
};
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;

use super::*;
use crate::connection::ConnectionId;
use crate::remote::presence::Confirmed;
use crate::remote::removals::Known;
use crate::remote::server::MemberDevice;

const CODE: &str = "cmp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// What the member had when the QR code was made: one other phone.
fn known() -> Known {
    Known::listed(&[MemberDevice {
        id: DeviceId::from_bytes([9; 16]).to_string(),
        kind: Some("phone".to_owned()),
        signed_in: true,
    }])
}

fn begun(computer: &StaticKeypair, code_left: i64) -> (Pairing, PairingInvite, Instant) {
    let now = Instant::now();
    let invite = |offer| {
        PairingInvite::new(
            "http://127.0.0.1:1",
            CODE,
            DeviceId::from_bytes([1; 16]),
            offer,
        )
        .unwrap()
    };
    let offer = PairingOffer::new(computer.public()).unwrap();
    let shown = invite(offer);
    let scanned = PairingInvite::decode(&shown.encode(), &["http://127.0.0.1:1"]).unwrap();
    let expires = Timestamp::now()
        .checked_add(SignedDuration::from_secs(code_left))
        .unwrap();
    let begun = Begun {
        by: ConnectionId::for_tests(0),
        confirmed: Confirmed::BySystem,
        known: known(),
    };
    (Pairing::begin(shown, expires, begun, now), scanned, now)
}

fn request(invite: &PairingInvite) -> Vec<u8> {
    let hello = PhoneHello {
        device_name: "Pixel".to_owned(),
        platform: Platform::Android,
        app_version: "2.0".to_owned(),
        protocol_versions: ProtocolVersions::new(&[1]).unwrap(),
    };
    let phone = StaticKeypair::generate().unwrap();
    PairingRequest::start(&phone, invite.offer(), &hello)
        .unwrap()
        .1
}

#[test]
fn the_code_lasts_two_minutes_or_less_if_the_server_says_so() {
    let computer = StaticKeypair::generate().unwrap();
    let (pairing, _, now) = begun(&computer, 600);
    assert_eq!(
        pairing.next_deadline(),
        Some(now + Duration::from_secs(120))
    );
    assert!(pairing.qr().is_some());
    let (pairing, _, now) = begun(&computer, 30);
    let deadline = pairing.next_deadline().unwrap();
    assert!(deadline <= now + Duration::from_secs(30));
}

#[tokio::test]
async fn one_request_takes_the_offer_and_a_second_one_voids_it() {
    let computer = StaticKeypair::generate().unwrap();
    let (mut pairing, invite, now) = begun(&computer, 600);
    let first = DeviceId::from_bytes([2; 16]);
    assert!(matches!(
        pairing.receive(&computer, first, &request(&invite), 1, now),
        Received::Requested { reply } if reply.len() == 48
    ));
    assert!(
        matches!(pairing.view(), PairingView::Requested { name, .. } if name.as_str() == "Pixel")
    );
    assert_eq!(pairing.requester(), Some(first));
    assert!(pairing.qr().is_none());
    let second = DeviceId::from_bytes([3; 16]);
    assert!(matches!(
        pairing.receive(&computer, second, &request(&invite), 1, now),
        Received::Conflict { first: conflicting } if conflicting == first
    ));
    assert_eq!(pairing.view(), &PairingView::Conflict);
    assert!(pairing.take_request().is_none());
    assert!(matches!(
        pairing.receive(&computer, second, &request(&invite), 1, now),
        Received::NoOffer
    ));
}

#[tokio::test]
async fn the_tenth_bad_request_voids_the_offer_and_refuses_the_requester() {
    let computer = StaticKeypair::generate().unwrap();
    let (mut pairing, invite, now) = begun(&computer, 600);
    let phone = DeviceId::from_bytes([2; 16]);
    pairing.receive(&computer, phone, &request(&invite), 1, now);
    for bad in 1..=MAX_BAD_REQUESTS {
        let received = pairing.receive(&computer, phone, b"garbage", 1, now);
        let Received::Invalid { is_voided, voided } = received else {
            panic!("invalid");
        };
        assert_eq!(is_voided, bad == MAX_BAD_REQUESTS);
        assert_eq!(voided, (bad == MAX_BAD_REQUESTS).then_some(phone));
    }
    assert_eq!(pairing.view(), &PairingView::Expired);
}

#[tokio::test]
async fn a_request_times_out_after_two_minutes() {
    let computer = StaticKeypair::generate().unwrap();
    let (mut pairing, invite, now) = begun(&computer, 600);
    let phone = DeviceId::from_bytes([2; 16]);
    pairing.receive(
        &computer,
        phone,
        &request(&invite),
        1,
        now + Duration::from_secs(100),
    );
    assert_eq!(pairing.tick(now + Duration::from_secs(200)), (false, None));
    assert_eq!(
        pairing.tick(now + Duration::from_secs(220)),
        (true, Some(phone))
    );
    assert_eq!(pairing.view(), &PairingView::Expired);
    assert!(!pairing.is_open());
}

/// Every phone that asked with the secret is settled once the pairing ends, the new ones only;
/// nothing while it is open.
#[tokio::test]
async fn the_phones_that_asked_are_settled_once_it_ends() {
    let computer = StaticKeypair::generate().unwrap();
    let (mut pairing, invite, now) = begun(&computer, 600);
    let new = DeviceId::from_bytes([2; 16]);
    let old = DeviceId::from_bytes([9; 16]);
    pairing.receive(&computer, new, &request(&invite), 1, now);
    assert!(pairing.take_unpaired().is_empty(), "still open");
    pairing.receive(&computer, old, &request(&invite), 1, now);
    assert_eq!(pairing.view(), &PairingView::Conflict);
    assert_eq!(pairing.take_unpaired(), vec![new]);
    assert!(pairing.take_unpaired().is_empty(), "only once");
    assert!(pairing.is_new(new) && !pairing.is_new(old));
}

/// A request made with an offer that ended a moment ago still tells whose phone it was, for a
/// while; one made without its secret, or later, does not.
#[tokio::test(start_paused = true)]
async fn an_ended_offer_still_knows_its_requests_for_a_while() {
    let computer = StaticKeypair::generate().unwrap();
    let (mut pairing, invite, now) = begun(&computer, 600);
    assert!(pairing.late().is_none());
    pairing.finish(PairingView::Refused);
    let late = pairing.into_late().expect("the offer is kept");
    let new = DeviceId::from_bytes([2; 16]);
    let old = DeviceId::from_bytes([9; 16]);
    assert_eq!(
        late.admits(&computer, new, &request(&invite), now),
        Some(true)
    );
    assert_eq!(
        late.admits(&computer, old, &request(&invite), now),
        Some(false)
    );
    assert_eq!(late.admits(&computer, new, b"garbage", now), None);
    let after = now + LATE_WINDOW;
    assert_eq!(late.admits(&computer, new, &request(&invite), after), None);
}

#[tokio::test]
async fn it_remembers_who_asked_for_the_qr_code_and_how_the_person_was_verified() {
    let computer = StaticKeypair::generate().unwrap();
    let (pairing, _, _) = begun(&computer, 600);
    assert_eq!(pairing.begun_by(), ConnectionId::for_tests(0));
    assert_eq!(pairing.confirmed(), Confirmed::BySystem);
}
