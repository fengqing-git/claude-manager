//! What comes in between: while the server is asked, and in the minute before the notification
//! rings by itself, the card is answered or shown, another one comes, or it cannot be sent.

use pretty_assertions::assert_eq;

use super::*;
use crate::remote::push::send::PushRefusal;
use crate::remote::testing::phone::FakePhone;
use cm_remote::Platform;

fn another() -> ChatRef {
    ChatRef {
        session: "44444444-2222-4333-8444-555555555555".to_owned(),
        ..chat()
    }
}

/// Which card each notification that needs the person names.
fn cards(api: &Api) -> Vec<Option<String>> {
    let needs = api.told().into_iter();
    needs
        .filter(|message| message.kind.needs_person())
        .map(|message| message.card)
        .collect()
}

#[tokio::test(start_paused = true)]
async fn answered_while_the_server_is_asked_nothing_comes() {
    for is_taken in [true, false] {
        let mut api = quick(Alerting::Known {
            is_taken,
            after: Duration::from_secs(2),
        })
        .await;
        api.asks_to_run("pnpm test");
        api.passes(6).await;
        assert_eq!((api.alerts(), api.told().len()), (1, 0));
        api.replies("Running the tests");
        api.passes(2).await;
        let shown = [None, Some(Hurry::Alert), Some(Hurry::Now)];
        assert_eq!(api.hurried(), shown, "and it is off the activity at once");
        assert!(api.last_summary().y.is_none());
        api.idle(LONG).await;
        assert_eq!(api.told().len(), 0, "{is_taken}");
    }
}

#[tokio::test(start_paused = true)]
async fn answered_within_the_minute_it_is_taken_down_and_rings_no_more() {
    let mut api = quick(Alerting::TAKEN).await;
    api.asks_to_run("pnpm test");
    api.passes(10).await;
    assert_eq!(api.rung(), [QUIET]);
    api.replies("Running the tests");
    let answered = Instant::now();
    api.passes(2).await;
    assert_eq!(api.hurried()[1..], [Some(Hurry::Alert), Some(Hurry::Now)]);
    let at = *api.harness.server.lives_at().last().unwrap();
    assert!(at - answered <= Duration::from_secs(1));
    assert!(api.last_summary().y.is_none());
    api.idle(LONG).await;
    assert_eq!(api.rung(), [QUIET, GONE]);
}

#[tokio::test(start_paused = true)]
async fn shown_on_the_phone_as_the_minute_is_over_it_rings_no_more() {
    let mut api = quick(Alerting::TAKEN).await;
    api.asks_to_run("pnpm test");
    api.passes(40).await;
    let shown = json!({"chat": crate::remote::tests::api::chat_json()});
    api.call("viewer.visible", shown).await.unwrap();
    api.passes(30).await;
    api.call("viewer.visible", json!({})).await.unwrap();
    api.idle(LONG).await;
    assert_eq!(api.rung(), [QUIET]);
}

/// A card after the one that was just answered comes without a wait, on the activity and as a
/// notification; one that goes and comes back keeps to the thirty seconds.
#[tokio::test(start_paused = true)]
async fn the_next_card_does_not_wait_its_turn_and_the_same_one_again_does() {
    let mut api = quick(Alerting::TAKEN).await;
    let start = Instant::now();
    api.asks("request-1", "pnpm test");
    api.idle(TOLD).await;
    api.replies("Running the tests");
    api.asks("request-2", "pnpm lint");
    api.idle(TOLD).await;
    assert_eq!((api.alerts(), api.rung()), (2, vec![QUIET, QUIET]));
    let need = api.last_summary().y.expect("a need");
    assert_eq!(need.q.as_deref(), Some("pnpm lint"));

    api.replies("Running the linter");
    api.asks("request-2", "pnpm lint");
    api.passes(20).await;
    assert_eq!(api.told().len(), 2, "it is no news");
    api.passes(20).await;
    let at = api.harness.server.pushed_at();
    let seconds: Vec<u64> = at.iter().map(|at| (*at - start).as_secs()).collect();
    assert_eq!(seconds, [5, 10, 40]);
    assert_eq!((api.alerts(), api.rung()), (3, vec![QUIET; 3]));
    let named = ["request-1", "request-2", "request-2"].map(|card| Some(card.to_owned()));
    assert_eq!(cards(&api), named);
    api.idle(LONG).await;
    assert_eq!(api.rung()[3..], [ALOUD]);
}

/// The server says that it did not take the first card's notification after the next one's came:
/// that says nothing of what the phone has, which is answered there and taken down as ever.
#[tokio::test(start_paused = true)]
async fn the_late_word_on_one_card_changes_nothing_of_the_next() {
    let mut api = quick(Alerting::NOT_TAKEN).await;
    let server = Arc::clone(&api.harness.server);
    server.takes_pushes_in(Duration::from_secs(20));
    api.asks("request-1", "pnpm test");
    api.passes(6).await;
    server.takes_pushes_in(Duration::ZERO);
    api.replies("Running the tests");
    api.asks("request-2", "pnpm lint");
    api.passes(6).await;
    assert_eq!(cards(&api), [Some("request-2".to_owned())]);
    server.refuse_next_push(PushRefusal::Failed);
    api.passes(20).await;
    assert_eq!(api.rung(), [ALOUD]);
    let need = api.last_summary().y.expect("a need");
    assert_eq!(need.act, LIVE_ACT_ALLOW | LIVE_ACT_DENY);
    api.replies("Running the linter");
    api.idle(LONG).await;
    assert_eq!(api.rung(), [ALOUD, GONE]);
}

/// The next card came before the server answered for this one, whose place it takes: nothing of
/// this one comes. That one is told in its own time; the same command once more is no other need
/// to the list of conversations, so its card is told at once in the place of the first.
#[tokio::test(start_paused = true)]
async fn a_card_another_one_took_the_place_of_says_nothing() {
    let slow = Alerting::Known {
        is_taken: true,
        after: Duration::from_millis(2_500),
    };
    let mut api = quick(slow).await;
    api.asks("request-1", "pnpm test");
    api.passes(6).await;
    api.asks("request-2", "pnpm lint");
    api.passes(4).await;
    assert_eq!((api.alerts(), api.told().len()), (1, 0));
    api.passes(6).await;
    assert_eq!((api.alerts(), api.rung()), (2, vec![QUIET]));
    api.idle(LONG).await;
    assert_eq!(api.rung(), [QUIET, ALOUD]);
    assert_eq!(cards(&api), [(); 2].map(|()| Some("request-2".to_owned())));

    let mut api = quick(slow).await;
    api.asks("request-1", "pnpm test");
    api.passes(6).await;
    api.asks("request-2", "pnpm test");
    api.passes(2).await;
    assert_eq!((api.alerts(), api.rung()), (1, vec![ALOUD]));
    api.idle(LONG).await;
    assert_eq!(api.rung(), [ALOUD]);
    assert_eq!(cards(&api), [Some("request-2".to_owned())]);
}

/// Two conversations wait: the later one is what the activity shows first and rings for; one it
/// rings for no more, as another came since, makes its sound by itself.
#[tokio::test(start_paused = true)]
async fn only_what_came_last_rings_there() {
    let mut api = quick(Alerting::TAKEN).await;
    let start = Instant::now();
    api.asks("request-1", "pnpm test");
    api.passes(6).await;
    // It goes and comes back as it was, so that it is told at its pace, in its thirtieth second.
    api.replies("Running the tests");
    api.passes(1).await;
    api.asks("request-1", "pnpm test");
    api.passes(8).await;
    api.asks_in(&another(), "request-9", "pnpm lint");
    api.passes(8).await;
    assert_eq!((api.alerts(), api.rung()), (2, vec![QUIET, QUIET]));
    let summary = api.last_summary();
    let need = summary.y.expect("a need");
    assert_eq!((need.i, need.q.as_deref()), (0, Some("pnpm lint")));
    assert_eq!(summary.i.len(), 2);
    assert!(summary.i.iter().all(|item| item.s == LiveItemState::You));

    api.passes(15).await;
    assert_eq!((api.alerts(), api.rung()), (2, vec![QUIET, QUIET, ALOUD]));
    let last = api.harness.server.pushed_at()[2] - start;
    assert_eq!(last.as_secs(), 35);
    assert_eq!(cards(&api)[2].as_deref(), Some("request-1"));
    api.idle(LONG).await;
    assert_eq!(api.rung()[3..], [ALOUD], "the other one after its minute");
    assert_eq!(cards(&api)[3].as_deref(), Some("request-9"));
}

/// Two that come together ring there one after the other.
#[tokio::test(start_paused = true)]
async fn two_at_once_both_ring_there() {
    let mut api = quick(Alerting::Known {
        is_taken: true,
        after: Duration::from_secs(1),
    })
    .await;
    api.asks("request-1", "pnpm test");
    api.idle(Duration::from_millis(400)).await;
    api.asks_in(&another(), "request-9", "pnpm lint");
    api.passes(9).await;
    assert_eq!((api.alerts(), api.rung()), (2, vec![QUIET, QUIET]));
    api.idle(LONG).await;
    assert_eq!(api.rung(), [QUIET, QUIET, ALOUD, ALOUD]);
}

/// The server takes twenty submissions a minute: some of them are kept for what is no alert, and
/// what is over that makes its sound by itself.
#[tokio::test(start_paused = true)]
async fn more_in_a_minute_than_the_server_takes_ring_by_themselves() {
    let mut api = quick(Alerting::TAKEN).await;
    for nth in 0..24 {
        let session = format!("{nth:08}-2222-4333-8444-555555555555");
        let chat = ChatRef { session, ..chat() };
        api.asks_in(&chat, &format!("request-{nth}"), "pnpm test");
        api.passes(1).await;
    }
    api.passes(8).await;
    let count = |rung: Vec<(bool, bool)>, how| rung.iter().filter(|rang| **rang == how).count();
    let (quiet, aloud) = (count(api.rung(), QUIET), count(api.rung(), ALOUD));
    assert_eq!((quiet, quiet + aloud), (api.alerts(), 24));
    assert!((10..=16).contains(&quiet), "{quiet}");
    let at = api.harness.server.lives_at();
    let minutes = at.iter().enumerate().map(|(nth, from)| {
        let later = at[nth..].iter();
        later.filter(|at| (**at - *from).as_secs() < 60).count()
    });
    assert!(minutes.max() <= Some(20));
    api.idle(LONG).await;
    assert_eq!(count(api.rung(), ALOUD), 24, "each made its sound once");
}

/// Without a connection neither the activity nor the notification goes: it is tried until it
/// does, and then no more.
#[tokio::test(start_paused = true)]
async fn one_that_could_not_be_sent_is_tried_until_it_went() {
    let mut api = quick(Alerting::TAKEN).await;
    let server = Arc::clone(&api.harness.server);
    let start = Instant::now();
    api.asks_to_run("pnpm test");
    server.refuse_next_live(LiveRefusal::Other);
    for refusal in [
        PushRefusal::Failed,
        PushRefusal::RateLimited,
        PushRefusal::Other,
    ] {
        server.refuse_next_push(refusal);
    }
    api.idle(LONG).await;
    assert_eq!(api.rung(), [ALOUD]);
    let tried_for = server.pushed_at()[0] - start;
    assert_eq!(tried_for.as_secs(), 5 + 30 + 60 + 120);

    // The quiet one did not go; the other comes in its time all the same.
    let mut api = quick(Alerting::TAKEN).await;
    api.harness.server.refuse_next_push(PushRefusal::Failed);
    api.asks_to_run("pnpm test");
    api.passes(30).await;
    assert_eq!((api.alerts(), api.told().len()), (1, 0));
    api.idle(LONG).await;
    assert_eq!(api.rung(), [ALOUD]);

    // A phone that takes none is left alone.
    let mut api = quick(Alerting::TAKEN).await;
    let server = Arc::clone(&api.harness.server);
    server.refuse_next_push(PushRefusal::NotRegistered);
    api.asks_to_run("pnpm test");
    api.idle(LONG).await;
    assert_eq!((api.alerts(), api.told().len()), (1, 0));
}

/// Beside an iPhone that rings first, an older one and an Android phone are told as ever: with a
/// sound, once.
#[tokio::test(start_paused = true)]
async fn a_phone_beside_it_without_an_activity_or_the_feature_rings_as_ever() {
    let mut api = given(&["quickApprove"], Alerting::TAKEN).await;
    let mut others = Vec::new();
    for (device, platform, features) in [
        (2, Platform::Ios, vec!["crew2".to_owned()]),
        (3, Platform::Android, vec!["quickApprove".to_owned()]),
    ] {
        let mut phone = FakePhone::new(device);
        phone.platform = platform;
        let id = api.harness.pair(&mut api.conn, &mut phone).await;
        api.notes.set_features(id, features);
        others.push(phone);
    }
    api.replies("Reading the tests");
    api.passes(2).await;
    api.asks_to_run("pnpm test");
    api.idle(LONG).await;
    let pushes = api.harness.server.pushes();
    let rung = |phone: &FakePhone| {
        let of = pushes
            .iter()
            .filter(|push| push.device == phone.device.to_string());
        of.map(|push| {
            let mut ring = PushKeyRing::new(phone.push_key.clone().unwrap());
            let message = ring.open_message(&push.payload).unwrap();
            (message.kind.needs_person(), !message.is_quiet)
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(rung(&api.phone), [QUIET, ALOUD]);
    for phone in &others {
        assert_eq!(rung(phone), [ALOUD], "{:?}", phone.platform);
    }
    let older = others[0].device.to_string();
    let android = others[1].device.to_string();
    for phone in api.lives().into_iter().flat_map(|sent| sent.phones) {
        assert_ne!(phone.device, android);
        assert!(phone.device != older || phone.hurry != Some(Hurry::Alert));
    }
}
