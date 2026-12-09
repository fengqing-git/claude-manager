//! The system's verification at the moments that need it: showing a QR code, turning a phone's
//! switches on and turning phone remote control on. What each answer leaves behind, that an
//! answer counts only for its own request, that allowing the request a QR code took asks no
//! more but only from the connection that showed it, that nothing else asks, and the audit log.

use cm_model::{Language, LanguagePreference};
use cm_proto::{AnswerPairing, ErrorCode, PairingView, UpdatePairedPhone};

use crate::remote::actor::Target;
use crate::remote::presence::{Confirmed, Purpose, Verdict, reason};
use crate::remote::switches::{Raised, SwitchChange};
use crate::remote::testing::phone::{FakePhone, NAME};
use crate::remote::testing::relay::RelayConn;
use crate::remote::testing::server::SERVER;
use crate::remote::testing::{self, Harness};
use crate::remote::{Answer, Command, Grant};

/// Every audit entry about these moments, oldest first.
const MOMENTS: &[&str] = &[
    "paired",
    "presenceVerified",
    "presenceUnavailable",
    "presenceCancelled",
    "presenceFailed",
    "presenceTimedOut",
    "presenceThrottled",
    "localRefused",
    "turnedOn",
    "sendGranted",
    "sendRevoked",
    "answerGranted",
    "answerRevoked",
    "fullAccessGranted",
    "fullAccessRevoked",
];

const SEND: Raised = Raised {
    send: true,
    answer: false,
    full_access: false,
    start_stop: false,
    terminal: false,
};

async fn started() -> Harness {
    let harness = Harness::start().await;
    harness
        .preferences
        .send_modify(|preferences| preferences.language = LanguagePreference::ZhTw);
    harness
}

/// A phone asks to pair, reads the reply and waits for the answer.
async fn requested(harness: &mut Harness, conn: &mut RelayConn, phone: &mut FakePhone) {
    let qr = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .expect("a QR code");
    conn.deliver(phone.device, &phone.scan(qr.qr.expose(), SERVER))
        .await;
    Harness::reply(conn, phone).await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
}

fn is_requested(view: Option<PairingView>) -> bool {
    matches!(view, Some(PairingView::Requested { .. }))
}

/// The audit entries for `phone`, or those for no phone with `None`, oldest first.
async fn audit(harness: &Harness, phone: Option<&str>) -> Vec<String> {
    // The subsystem writes its audit entries before it answers the next command.
    harness.status().await;
    let phone = phone.map(str::to_owned);
    let records = harness
        .store
        .call(|store| store.remote_audit(MOMENTS, 200))
        .await
        .unwrap();
    records
        .into_iter()
        .rev()
        .filter(|record| record.phone == phone)
        .map(|record| format!("{}:{}", record.action, record.outcome))
        .collect()
}

fn switches(
    phone: &str,
    send: Option<bool>,
    answer: Option<bool>,
    full: Option<bool>,
) -> UpdatePairedPhone {
    UpdatePairedPhone {
        phone: phone.to_owned(),
        name: None,
        can_send: send,
        can_answer: answer,
        can_use_full_access: full,
        can_start_stop: None,
        can_use_terminal: None,
    }
}

fn full_access(phone: &str, is_on: bool) -> UpdatePairedPhone {
    switches(phone, None, None, Some(is_on))
}

#[tokio::test(start_paused = true)]
async fn a_qr_code_shows_only_after_the_system_verified_the_person_and_allowing_asks_no_more() {
    let mut harness = started().await;
    let codes = harness.server.codes();
    let listings = harness.server.listings();
    harness.presence.say(Verdict::Cancelled);
    let error = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PresenceCancelled);
    assert!(harness.status().await.pairing.is_none());
    assert_eq!(
        (harness.server.codes(), harness.server.listings()),
        (codes, listings),
        "nothing was asked of the server"
    );

    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    requested(&mut harness, &mut conn, &mut phone).await;
    let asked = harness.presence.asked();
    let view = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap();
    let PairingView::Paired {
        phone: id,
        is_unverified,
        ..
    } = view
    else {
        panic!("paired: {view:?}");
    };
    assert!(!is_unverified);
    assert_eq!(
        harness.presence.asked(),
        asked,
        "the QR code's verification holds"
    );
    assert_eq!(
        harness.presence.reasons().last(),
        Some(&reason(Purpose::AddPhone, "", Language::ZhTw))
    );
    let status = harness.status().await;
    assert!(status.phones[0].can_send && status.phones[0].can_answer);
    assert!(!status.phones[0].can_use_full_access);
    assert_eq!(audit(&harness, Some(&id)).await, ["paired:succeeded"]);
}

#[tokio::test(start_paused = true)]
async fn only_the_connection_that_showed_the_qr_code_allows_its_request() {
    let mut harness = started().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    requested(&mut harness, &mut conn, &mut phone).await;
    for answer in [
        testing::allow(),
        AnswerPairing {
            allow: true,
            can_use_full_access: true,
        },
    ] {
        let error = harness
            .remote
            .answer_pairing(answer, testing::OTHER)
            .await
            .unwrap_err();
        assert_eq!(
            (error.code, error.param("reason")),
            (ErrorCode::InvalidRequest, Some("otherConnection"))
        );
        assert!(is_requested(harness.status().await.pairing), "still asking");
    }
    let asked = harness.presence.asked();
    let view = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap();
    assert!(matches!(view, PairingView::Paired { .. }));
    assert_eq!(
        harness.presence.asked(),
        asked,
        "no dialog for the refused ones"
    );
    assert_eq!(
        audit(&harness, None).await,
        [
            "presenceVerified:succeeded",
            "presenceVerified:succeeded",
            "localRefused:refused",
            "localRefused:refused"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_verification_nobody_answers_times_out_and_shows_nothing() {
    let harness = started().await;
    harness.presence.wait();
    let error = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PresenceTimedOut);
    assert_eq!(harness.presence.closed(), 1);
    assert!(harness.status().await.pairing.is_none());
}

#[tokio::test(start_paused = true)]
async fn without_a_system_verification_the_app_alone_allows_and_says_so() {
    let mut harness = started().await;
    // Both QR codes: the one that opens the link and the one the phone scans.
    harness.presence.say(Verdict::Unavailable);
    harness.presence.say(Verdict::Unavailable);
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    requested(&mut harness, &mut conn, &mut phone).await;

    let view = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap();
    let PairingView::Paired {
        phone: id,
        is_unverified,
        ..
    } = view.clone()
    else {
        panic!("paired: {view:?}");
    };
    assert!(is_unverified, "marked unverified");
    assert_eq!(harness.status().await.pairing, Some(view));

    harness.presence.say(Verdict::Unavailable);
    let phone = harness
        .remote
        .set_phone(full_access(&id, true))
        .await
        .unwrap();
    assert!(phone.can_use_full_access && phone.is_unverified);
    assert!(
        !harness.status().await.phones[0].is_unverified,
        "only the answer says so"
    );
    assert_eq!(
        audit(&harness, Some(&id)).await,
        [
            "paired:succeeded",
            "presenceUnavailable:succeeded",
            "fullAccessGranted:succeeded"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn pairing_with_full_access_asks_once_more_for_it() {
    let mut harness = started().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    requested(&mut harness, &mut conn, &mut phone).await;
    let asked = harness.presence.asked();

    let view = harness
        .remote
        .answer_pairing(
            AnswerPairing {
                allow: true,
                can_use_full_access: true,
            },
            testing::APP,
        )
        .await
        .unwrap();
    let PairingView::Paired { phone: id, .. } = view else {
        panic!("paired: {view:?}");
    };
    assert_eq!(
        harness.presence.reasons()[asked..],
        [reason(
            Purpose::Raise(Raised::FULL_ACCESS),
            NAME,
            Language::ZhTw
        )]
    );
    assert!(harness.status().await.phones[0].can_use_full_access);
    assert_eq!(
        audit(&harness, Some(&id)).await,
        [
            "presenceVerified:succeeded",
            "paired:succeeded",
            "fullAccessGranted:succeeded"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn turning_any_switch_on_asks_once_and_turning_one_off_does_not() {
    let mut harness = started().await;
    let (_conn, _phone) = harness.paired().await;
    let id = harness.status().await.phones[0].id.clone();
    let asked = harness.presence.asked();

    let off = harness
        .remote
        .set_phone(switches(&id, Some(false), Some(false), None))
        .await
        .unwrap();
    assert!(!off.can_send && !off.can_answer);
    assert_eq!(harness.presence.asked(), asked, "turning off asks nothing");

    harness.presence.say(Verdict::Cancelled);
    let error = harness
        .remote
        .set_phone(UpdatePairedPhone {
            name: Some(cm_proto::PhoneName::new("Work phone")),
            ..switches(&id, Some(true), None, None)
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PresenceCancelled);
    let unchanged = &harness.status().await.phones[0];
    assert!(!unchanged.can_send);
    assert_eq!(
        unchanged.name.as_str(),
        NAME,
        "nothing of the change is kept"
    );

    let both = harness
        .remote
        .set_phone(switches(&id, Some(true), Some(true), Some(true)))
        .await
        .unwrap();
    assert!(both.can_send && both.can_answer && both.can_use_full_access);
    let all = Raised {
        send: true,
        answer: true,
        full_access: true,
        start_stop: false,
        terminal: false,
    };
    assert_eq!(
        harness.presence.reasons()[asked..],
        [
            reason(Purpose::Raise(SEND), NAME, Language::ZhTw),
            reason(Purpose::Raise(all), NAME, Language::ZhTw)
        ],
        "one dialog for all three"
    );
    let again = harness
        .remote
        .set_phone(switches(&id, Some(true), Some(true), Some(true)))
        .await
        .unwrap();
    assert!(again.can_send);
    assert_eq!(
        harness.presence.asked(),
        asked + 2,
        "already on: nothing to verify"
    );
    assert_eq!(
        audit(&harness, Some(&id)).await,
        [
            "paired:succeeded",
            "sendRevoked:succeeded",
            "answerRevoked:succeeded",
            "presenceCancelled:refused",
            "presenceVerified:succeeded",
            "sendGranted:succeeded",
            "answerGranted:succeeded",
            "fullAccessGranted:succeeded"
        ]
    );
}

/// Each of the three switches turned on alone asks the system for that one, and nothing of it
/// holds until the system said yes.
#[tokio::test(start_paused = true)]
async fn each_switch_turned_on_alone_asks_for_itself() {
    let mut harness = started().await;
    let (_conn, _phone) = harness.paired().await;
    let id = harness.status().await.phones[0].id.clone();
    harness
        .remote
        .set_phone(switches(&id, Some(false), Some(false), Some(false)))
        .await
        .unwrap();
    let asked = harness.presence.asked();
    let raised = |send, answer, full_access| Raised {
        send,
        answer,
        full_access,
        start_stop: false,
        terminal: false,
    };
    let each = [
        (
            switches(&id, Some(true), None, None),
            raised(true, false, false),
        ),
        (
            switches(&id, None, Some(true), None),
            raised(false, true, false),
        ),
        (full_access(&id, true), raised(false, false, true)),
    ];
    let mut expected = Vec::new();
    for (update, raised) in each {
        harness.presence.say(Verdict::Cancelled);
        let error = harness.remote.set_phone(update.clone()).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PresenceCancelled, "{raised:?}");
        let before = &harness.status().await.phones[0];
        let is_on = (raised.send && before.can_send)
            || (raised.answer && before.can_answer)
            || (raised.full_access && before.can_use_full_access);
        assert!(!is_on, "{raised:?}: nothing changed");
        harness.remote.set_phone(update).await.unwrap();
        let reason = reason(Purpose::Raise(raised), NAME, Language::ZhTw);
        expected.extend([reason.clone(), reason]);
    }
    assert_eq!(harness.presence.reasons()[asked..], expected);
    let phone = &harness.status().await.phones[0];
    assert!(phone.can_send && phone.can_answer && phone.can_use_full_access);
}

#[tokio::test(start_paused = true)]
async fn turning_phone_remote_on_asks_and_turning_it_off_does_not() {
    let mut harness = started().await;
    let (_conn, _phone) = harness.paired().await;
    let asked = harness.presence.asked();
    assert_eq!(
        harness.remote.confirm_turning_on().await.unwrap(),
        None,
        "on already: nothing to verify"
    );
    harness.remote.set_enabled(false, None).await.unwrap();
    assert_eq!(harness.presence.asked(), asked);

    // The preference alone cannot turn it back on: the keychain says the person turned it off.
    let error = harness.remote.set_enabled(true, None).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert!(!harness.status().await.is_enabled);

    harness.presence.say(Verdict::Cancelled);
    let error = harness.remote.confirm_turning_on().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PresenceCancelled);
    let confirmed = harness.remote.confirm_turning_on().await.unwrap();
    assert_eq!(confirmed, Some(Confirmed::BySystem));
    assert_eq!(
        harness.presence.reasons()[asked..],
        [
            reason(Purpose::TurnOn, "", Language::ZhTw),
            reason(Purpose::TurnOn, "", Language::ZhTw)
        ]
    );
    let status = harness.remote.set_enabled(true, confirmed).await.unwrap();
    assert!(status.is_enabled);
    // Off and on once more: the verification cleared the keychain's word only for that time.
    harness.remote.set_enabled(false, None).await.unwrap();
    assert!(harness.remote.set_enabled(true, None).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn nothing_else_asks_the_system() {
    let mut harness = started().await;
    let (mut conn, _phone) = harness.paired().await;
    let id = harness.status().await.phones[0].id.clone();
    let mut other = FakePhone::new(2);
    requested(&mut harness, &mut conn, &mut other).await;
    let asked = harness.presence.asked();

    harness
        .remote
        .set_phone(UpdatePairedPhone {
            name: Some(cm_proto::PhoneName::new("Work phone")),
            ..switches(&id, Some(false), Some(false), Some(false))
        })
        .await
        .unwrap();
    assert_eq!(
        harness
            .remote
            .answer_pairing(testing::refuse(), testing::APP)
            .await
            .unwrap(),
        PairingView::Refused
    );
    harness.remote.cancel_pairing().await.unwrap();
    harness.remote.set_enabled(false, None).await.unwrap();
    harness.remote.remove_phone(id, false).await.unwrap();
    assert_eq!(harness.presence.asked(), asked);
}

#[tokio::test(start_paused = true)]
async fn an_answer_counts_only_for_the_request_it_was_given_for() {
    let mut harness = started().await;
    let (mut conn, _first) = harness.paired().await;
    let mut second = FakePhone::new(2);
    harness.pair(&mut conn, &mut second).await;
    let status = harness.status().await;
    let (first, second_id) = (status.phones[0].id.clone(), status.phones[1].id.clone());
    let remote = harness.remote.clone();
    let confirm = |target| {
        let remote = remote.clone();
        async move {
            remote
                .ask(|reply| Command::Confirm(target, reply))
                .await
                .unwrap()
                .unwrap()
                .unwrap()
        }
    };
    let grant = |ticket: u64| Grant {
        ticket,
        confirmed: Confirmed::BySystem,
    };
    let set = |update, grant| {
        let remote = remote.clone();
        async move {
            remote
                .ask(|reply| Command::SetPhone(update, grant, reply))
                .await
                .unwrap()
        }
    };
    let raise =
        |phone: &str, raised| Target::Raise(phone.to_owned(), SwitchChange::raising(raised));

    let error = set(full_access(&first, true), None).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Internal, "never without one");
    let ticket = confirm(raise(&first, Raised::FULL_ACCESS)).await;
    let error = set(full_access(&second_id, true), Some(grant(ticket.id)))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled, "not for another phone");
    assert!(
        set(full_access(&first, true), Some(grant(ticket.id)))
            .await
            .unwrap()
            .can_use_full_access
    );
    set(full_access(&first, false), None).await.unwrap();
    let error = set(full_access(&first, true), Some(grant(ticket.id)))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled, "not twice");
    let ticket = confirm(raise(&first, Raised::FULL_ACCESS)).await;
    // Sending off turns answering off with it.
    set(switches(&first, Some(false), None, None), None)
        .await
        .unwrap();
    let error = set(
        switches(&first, Some(true), None, None),
        Some(grant(ticket.id)),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled, "not for another switch");
    let error = set(full_access(&first, true), Some(grant(ticket.id)))
        .await
        .unwrap_err();
    assert_eq!(
        (error.code, error.param("needs")),
        (ErrorCode::InvalidRequest, Some("canSend")),
        "nor over the switches it builds on, once they are off"
    );
    let back = confirm(raise(
        &first,
        Raised {
            send: true,
            answer: true,
            full_access: false,
            start_stop: false,
            terminal: false,
        },
    ))
    .await;
    set(
        switches(&first, Some(true), Some(true), None),
        Some(grant(back.id)),
    )
    .await
    .unwrap();
    let older = confirm(raise(&first, Raised::FULL_ACCESS)).await;
    let newer = confirm(raise(&first, Raised::FULL_ACCESS)).await;
    assert!(older.ended.is_cancelled(), "a newer one replaces it");
    let error = set(full_access(&first, true), Some(grant(older.id)))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
    harness
        .remote
        .remove_phone(first.clone(), false)
        .await
        .unwrap();
    assert!(newer.ended.is_cancelled(), "its phone went");

    let mut third = FakePhone::new(3);
    requested(&mut harness, &mut conn, &mut third).await;
    let pairing = confirm(Target::Pairing(testing::APP)).await;
    let error = set(full_access(&second_id, true), Some(grant(pairing.id)))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled, "not for another kind");
    harness.remote.cancel_pairing().await.unwrap();
    assert!(pairing.ended.is_cancelled(), "its request ended");
    let mut fourth = FakePhone::new(4);
    requested(&mut harness, &mut conn, &mut fourth).await;
    let allow = Answer::Allow {
        connection: testing::APP,
        full_access: Some(grant(pairing.id)),
    };
    let error = harness
        .remote
        .ask(|reply| Command::Answer(allow, reply))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound, "not for a later request");
    assert!(is_requested(harness.status().await.pairing));
    assert_eq!(harness.status().await.phones.len(), 1);

    // A QR code's verification is for that QR code alone.
    let begin = confirm(Target::Begin).await;
    let later = confirm(Target::Begin).await;
    assert!(begin.ended.is_cancelled(), "a newer one replaces it");
    let error = harness
        .remote
        .ask(|reply| Command::PrepareBegin(begin.id, reply))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
    harness.remote.cancel_pairing().await.unwrap();
    assert!(later.ended.is_cancelled(), "cancelling closes it");
}

#[tokio::test(start_paused = true)]
async fn the_dialog_closes_when_what_it_is_for_ends() {
    let mut harness = started().await;
    harness.presence.wait();
    let remote = harness.remote.clone();
    let beginning = tokio::spawn(async move { remote.begin_pairing(testing::APP).await });
    while harness.presence.showing() == 0 {
        tokio::task::yield_now().await;
    }
    let busy = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy, "one dialog at a time");
    harness.remote.cancel_pairing().await.unwrap();
    let error = beginning.await.unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert_eq!(harness.presence.closed(), 1);
    assert!(harness.status().await.pairing.is_none());

    harness.presence.say(Verdict::Verified);
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    requested(&mut harness, &mut conn, &mut phone).await;
    harness.presence.wait();
    let remote = harness.remote.clone();
    let answering = tokio::spawn(async move {
        remote
            .answer_pairing(
                AnswerPairing {
                    allow: true,
                    can_use_full_access: true,
                },
                testing::APP,
            )
            .await
    });
    while harness.presence.showing() == 0 {
        tokio::task::yield_now().await;
    }
    conn.deliver(phone.device, &phone.withdraw()).await;
    let error = answering.await.unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(harness.presence.closed(), 2);
    let status = harness.status().await;
    assert_eq!(status.pairing, Some(PairingView::Withdrawn));
    assert!(status.phones.is_empty());
}

#[tokio::test(start_paused = true)]
async fn misses_in_a_row_pause_the_dialog_and_are_recorded() {
    let mut harness = started().await;
    let (_conn, _phone) = harness.paired().await;
    let id = harness.status().await.phones[0].id.clone();
    for verdict in [Verdict::Cancelled, Verdict::Failed, Verdict::Cancelled] {
        harness.presence.say(verdict);
        harness
            .remote
            .set_phone(full_access(&id, true))
            .await
            .unwrap_err();
    }
    let asked = harness.presence.asked();
    let paused = harness
        .remote
        .set_phone(full_access(&id, true))
        .await
        .unwrap_err();
    assert_eq!(paused.code, ErrorCode::RateLimited);
    assert_eq!(paused.param("retryAfter"), Some("30"));
    assert_eq!(harness.presence.asked(), asked, "no dialog while paused");
    assert!(!harness.status().await.phones[0].can_use_full_access);
    assert_eq!(
        audit(&harness, Some(&id)).await[1..],
        [
            "presenceCancelled:refused",
            "presenceFailed:failed",
            "presenceCancelled:refused",
            "presenceThrottled:refused"
        ]
    );
    let error = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(
        error.code,
        ErrorCode::RateLimited,
        "the pause holds for every dialog"
    );

    tokio::time::advance(std::time::Duration::from_secs(30)).await;
    assert!(
        harness
            .remote
            .set_phone(full_access(&id, true))
            .await
            .unwrap()
            .can_use_full_access
    );
}
