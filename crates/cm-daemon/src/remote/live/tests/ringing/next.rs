//! What of 協作 a daemon told, and what it did not, as it goes and the next one starts: what was
//! not told yet, is yet to ring or was on its way rings then, once, and nothing else does.

use std::pin::pin;

use cm_platform::SecretStore;
use cm_remote::PushCrewNeed;
use pretty_assertions::assert_eq;

use super::crew::{PUSH, told_of};
use super::whole::{Whole, asks_for};
use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::accounts::NoAccounts;
use crate::remote::api::{Notes, PhoneApi, Shared};
use crate::remote::push::send::PushRefusal;
use crate::remote::testing::chats::{FakeChats, FakeMachine};
use crate::remote::testing::lists::FakeLists;
use crate::remote::testing::secrets::FlakyKeychain;
use crate::remote::testing::server::FakeServer;
use crate::remote::testing::{Harness, Options};

/// What a phone hears that knows 協作 and rings by its notifications alone.
const OLDER: [&str; 3] = ["crew2", "crew3", "crew4"];

/// A daemon that starts on what `api`'s left, with the same crew; its server is one of its own.
async fn the_next_daemon(api: &Api, fixture: &Fixture) -> Harness {
    starts_with(api, fixture, Arc::clone(&api.harness.secrets)).await
}

async fn starts_with(api: &Api, fixture: &Fixture, secrets: Arc<dyn SecretStore>) -> Harness {
    let shared = Arc::new(Shared {
        chats: Arc::new(FakeChats::default()),
        machine: Arc::new(FakeMachine::default()),
        notes: Arc::new(Notes::default()),
        accounts: Arc::new(NoAccounts::default()),
        crews: Whole::of(fixture),
        lists: Arc::new(FakeLists::default()).feeds(),
        answers: crate::remote::api::Answers::default(),
        terminals: Arc::default(),
    });
    Harness::with(Options {
        secrets,
        store: api.harness.store.clone(),
        server: Arc::new(FakeServer::signed_in()),
        services: Box::new(PhoneApi::new(Arc::clone(&shared))),
        shared,
        ..Options::default()
    })
    .await
}

async fn stops(harness: &Harness) {
    harness.shutdown.cancel();
    harness.remote.stopped().await;
}

/// What the notifications `server` was sent say, as `api`'s phone opens them.
fn opened(api: &Api, server: &FakeServer) -> Vec<PushMessage> {
    let pushes = server.pushes();
    let open = |payload: &str| {
        let mut ring = PushKeyRing::new(api.phone.push_key.clone().unwrap());
        ring.open_message(payload).unwrap()
    };
    pushes.iter().map(|push| open(&push.payload)).collect()
}

/// Of each, whether it makes no sound, and which question it asks.
fn sent_to(api: &Api, server: &FakeServer) -> Vec<(bool, Option<String>)> {
    opened(api, server)
        .into_iter()
        .map(|message| {
            (
                message.is_quiet,
                message.crew.and_then(|crew| crew.question),
            )
        })
        .collect()
}

/// The needs it rang for.
fn needs_of(api: &Api, server: &FakeServer) -> Vec<Option<PushCrewNeed>> {
    let told = opened(api, server);
    let mut needs: Vec<Option<PushCrewNeed>> = told
        .into_iter()
        .filter(|message| message.kind != PushMessageKind::Withdraw)
        .map(|message| message.crew.and_then(|crew| crew.need))
        .collect();
    needs.sort_by_key(|need| need.map(PushCrewNeed::code));
    needs
}

/// The daemon went without a word, or what it said last did not go: the next one rings for what
/// still stands, once.
#[tokio::test(start_paused = true)]
async fn what_is_yet_to_ring_outlives_the_daemon() {
    let fixture = fixture().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    let task = fixture.start("Front").await;
    let question = asks_for(&fixture, &task, PUSH).await;
    api.passes(10).await;
    assert_eq!(api.rung(), [QUIET]);

    // As after a crash: this one is not told to stop.
    let next = the_next_daemon(&api, &fixture).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(sent_to(&api, &next.server), []);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let rings = [(false, Some(question.clone()))];
    assert_eq!(sent_to(&api, &next.server), rings);
    tokio::time::sleep(LONG).await;
    assert_eq!(sent_to(&api, &next.server), rings, "once");
    drop(next);

    // The daemon stops, and no longer has a connection.
    let second = fixture.start("Codex").await;
    let asked = asks_for(&fixture, &second, "make").await;
    api.passes(10).await;
    let already = api.rung().len();
    api.harness.server.refuse_next_push(PushRefusal::Failed);
    api.harness.shutdown.cancel();
    api.harness.remote.stopped().await;
    assert_eq!(api.rung().len(), already);
    let next = the_next_daemon(&api, &fixture).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(sent_to(&api, &next.server), [(false, Some(asked))]);
}

/// The daemon stops while the notification without a sound is on its way, and the one that rings
/// does not arrive after it: the next one rings.
#[tokio::test(start_paused = true)]
async fn what_did_not_ring_after_the_one_without_a_sound_rings_in_the_next_daemon() {
    let fixture = fixture().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    let server = Arc::clone(&api.harness.server);
    server.takes_pushes_in(Duration::from_millis(500));
    let task = fixture.start("Front").await;
    let question = asks_for(&fixture, &task, PUSH).await;
    api.rings_there().await;
    api.idle(Duration::from_millis(200)).await;
    assert_eq!(api.told().len(), 0, "it is on its way");
    let stopping = Instant::now();
    api.harness.shutdown.cancel();
    // The one without a sound is there after 300 ms, the other would be after 500.
    let refuses = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        server.refuse_next_push(PushRefusal::Failed);
    };
    tokio::join!(api.harness.remote.stopped(), refuses);
    assert!(stopping.elapsed() >= Duration::from_millis(500));
    assert_eq!(api.rung(), [QUIET]);
    let next = the_next_daemon(&api, &fixture).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(sent_to(&api, &next.server), [(false, Some(question))]);
}

/// The daemon stops and its last word went: the next one has nothing left to say. Neither has it
/// where what was asked is decided by then.
#[tokio::test(start_paused = true)]
async fn what_rang_or_was_decided_does_not_ring_in_the_next_daemon() {
    let fixture = fixture().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    let task = fixture.start("Front").await;
    let question = asks_for(&fixture, &task, PUSH).await;
    api.passes(10).await;
    let next = the_next_daemon(&api, &fixture).await;
    api.decides(&task, &question, true).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(sent_to(&api, &next.server), []);
    drop(next);

    let second = fixture.start("Codex").await;
    asks_for(&fixture, &second, "make").await;
    api.passes(10).await;
    api.harness.shutdown.cancel();
    api.harness.remote.stopped().await;
    assert_eq!(api.rung().last(), Some(&ALOUD));
    let next = the_next_daemon(&api, &fixture).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(sent_to(&api, &next.server), []);
}

/// Asked seconds before the daemon went, so that nobody was told of it.
#[tokio::test(start_paused = true)]
async fn what_was_just_asked_rings_in_the_next_daemon() {
    for (features, is_told_to_stop) in [
        (&["quickApprove"][..], true),
        (&["quickApprove"], false),
        (&OLDER, true),
        (&OLDER, false),
    ] {
        let of = format!("{features:?}, told to stop: {is_told_to_stop}");
        let fixture = fixture().await;
        let mut api = told_of(&fixture, features, Alerting::TAKEN).await;
        let task = fixture.start("Front").await;
        asks_for(&fixture, &task, PUSH).await;
        api.passes(3).await;
        assert_eq!((api.alerts(), api.told().len()), (0, 0), "{of}");
        if is_told_to_stop {
            stops(&api.harness).await;
            assert_eq!(api.told().len(), 0, "{of}");
        }
        let next = the_next_daemon(&api, &fixture).await;
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert_eq!(opened(&api, &next.server).len(), 0, "{of}");
        tokio::time::sleep(LONG).await;
        assert_eq!(opened(&api, &next.server).len(), 1, "{of}");
        assert!(!opened(&api, &next.server)[0].is_quiet, "{of}");
        if is_told_to_stop {
            stops(&next).await;
            let last = the_next_daemon(&api, &fixture).await;
            tokio::time::sleep(LONG).await;
            assert_eq!(opened(&api, &last.server).len(), 0, "{of}: told");
        }
    }
}

/// An older phone hears of one matter every thirty seconds: the next question waits for that.
#[tokio::test(start_paused = true)]
async fn what_waited_for_its_turn_rings_in_the_next_daemon() {
    for is_told_to_stop in [true, false] {
        let fixture = fixture().await;
        let mut api = told_of(&fixture, &OLDER, Alerting::TAKEN).await;
        let task = fixture.start("Front").await;
        let first = asks_for(&fixture, &task, PUSH).await;
        api.passes(6).await;
        api.decides(&task, &first, true).await;
        asks_for(&fixture, &task, "make").await;
        api.passes(8).await;
        let before = api.rung();
        assert_eq!(before.iter().filter(|rang| **rang == ALOUD).count(), 1);
        if is_told_to_stop {
            stops(&api.harness).await;
            assert_eq!(api.rung(), before);
        }
        let next = the_next_daemon(&api, &fixture).await;
        tokio::time::sleep(LONG).await;
        assert_eq!(opened(&api, &next.server).len(), 1, "{is_told_to_stop}");
    }
}

/// A daemon that crashes says nothing of whether the server took what was on its way; one that
/// stops waits for that.
#[tokio::test(start_paused = true)]
async fn what_was_on_its_way_rings_in_the_next_daemon_unless_the_server_took_it() {
    for (is_told_to_stop, times) in [(true, 0), (false, 1)] {
        let fixture = fixture().await;
        let mut api = told_of(&fixture, &OLDER, Alerting::TAKEN).await;
        let task = fixture.start("Front").await;
        let server = Arc::clone(&api.harness.server);
        server.takes_pushes_in(Duration::from_millis(1_500));
        asks_for(&fixture, &task, PUSH).await;
        api.passes(6).await;
        assert_eq!(api.told().len(), 0, "it is on its way");
        if is_told_to_stop {
            stops(&api.harness).await;
            assert_eq!(api.rung(), [ALOUD]);
        }
        let next = the_next_daemon(&api, &fixture).await;
        tokio::time::sleep(LONG).await;
        let sent = opened(&api, &next.server).len();
        assert_eq!(sent, times, "told to stop: {is_told_to_stop}");
    }
}

/// No daemon before this one kept what it told, as an older version did not: not all that waits
/// rings as that is brought up to date, and what comes from then on does.
#[tokio::test(start_paused = true)]
async fn what_waited_before_any_of_it_was_kept_does_not_ring() {
    let fixture = fixture().await;
    let task = fixture.start("Front").await;
    asks_for(&fixture, &task, PUSH).await;
    let ask = json!({"question": "Ship it on Friday?", "options": ["Yes", "Next week"]});
    fixture.lead("ask_user", ask).await.unwrap();
    // The clock of both is the computer's.
    let asked = jiff::Timestamp::now().as_millisecond();
    while jiff::Timestamp::now().as_millisecond() <= asked {
        std::thread::yield_now();
    }
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    api.idle(LONG).await;
    assert_eq!((api.alerts(), api.told().len()), (0, 0));
    let second = fixture.start("Codex").await;
    asks_for(&fixture, &second, "make").await;
    api.passes(10).await;
    assert_eq!((api.alerts(), api.rung()), (1, vec![QUIET]));

    // Nor does it in the one after that.
    stops(&api.harness).await;
    let next = the_next_daemon(&api, &fixture).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(opened(&api, &next.server).len(), 0);
}

/// A question of 駕駛員's, a lineup and a thread of the board, through a crew that is read from
/// the store again each time, as with a daemon that starts.
#[tokio::test(start_paused = true)]
async fn what_a_goal_asks_rings_in_one_daemon_only() {
    let lineup = json!({"intro": "A tester is missing", "cards": [
        {"name": "QA", "worker": "agent:a0001", "reason": "Tests"},
    ]});
    let thread = json!({"op": "post", "kind": "question", "to": ["you"],
        "text": "May the members use Redis?"});
    let ask = json!({"question": "Ship it on Friday?", "options": ["Yes", "Next week"]});
    for (tool, arguments, need) in [
        ("ask_user", ask, PushCrewNeed::Question),
        ("propose_lineup", lineup, PushCrewNeed::Lineup),
        ("board", thread, PushCrewNeed::Thread),
    ] {
        let mut fixture = fixture().await;
        let mut api = told_of(&fixture, &OLDER, Alerting::TAKEN).await;
        fixture.lead(tool, arguments).await.unwrap();
        api.passes(3).await;
        assert_eq!(api.told().len(), 0, "{tool}");
        stops(&api.harness).await;
        fixture.restart().await;
        let next = the_next_daemon(&api, &fixture).await;
        tokio::time::sleep(LONG).await;
        let needs = needs_of(&api, &next.server);
        let of_it = needs.iter().filter(|told| **told == Some(need)).count();
        assert_eq!(of_it, 1, "{tool}: {needs:?}");
        stops(&next).await;
        fixture.restart().await;
        let last = the_next_daemon(&api, &fixture).await;
        tokio::time::sleep(LONG).await;
        assert_eq!(needs_of(&api, &last.server), [], "{tool}");
    }
}

/// The next daemon still reads what 協作 left, and has not come to what 駕駛員 asks: what is owed
/// waits until it has, and rings then.
#[tokio::test(start_paused = true)]
async fn what_is_yet_to_ring_waits_for_the_crew() {
    let mut fixture = fixture().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    let ask = json!({"question": "Ship it on Friday?", "options": ["Yes", "Next week"]});
    fixture.lead("ask_user", ask).await.unwrap();
    api.passes(10).await;
    // What it says last does not go.
    api.harness.server.refuse_next_push(PushRefusal::Failed);
    stops(&api.harness).await;
    assert_eq!(api.rung(), [QUIET]);

    let crew = fixture.unread();
    fixture.crew = Arc::clone(&crew);
    let mut reading = pin!(crew.load());
    while !crew.was_loaded() {
        assert!(futures::poll!(reading.as_mut()).is_pending());
        tokio::task::yield_now().await;
    }
    let next = the_next_daemon(&api, &fixture).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(needs_of(&api, &next.server), []);
    reading.await.unwrap();
    tokio::time::sleep(LONG).await;
    let asked = Some(PushCrewNeed::Question);
    assert_eq!(needs_of(&api, &next.server), [asked]);
}

/// The pairings cannot be read as the next daemon starts, so that no phone can be named: what is
/// owed waits until they can.
#[tokio::test(start_paused = true)]
async fn what_is_yet_to_ring_waits_for_the_pairings() {
    let fixture = fixture().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    let task = fixture.start("Front").await;
    let question = asks_for(&fixture, &task, PUSH).await;
    api.passes(10).await;
    assert_eq!(api.rung(), [QUIET]);
    let keychain = Arc::new(FlakyKeychain::default());
    let pairings = api.harness.secrets.pairings().unwrap().unwrap();
    keychain.set_pairings(&pairings).unwrap();
    keychain.fail_reads(true);
    let secrets = Arc::clone(&keychain) as Arc<dyn SecretStore>;
    let next = starts_with(&api, &fixture, secrets).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(sent_to(&api, &next.server), []);
    keychain.fail_reads(false);
    next.remote.reconnect().await.unwrap();
    tokio::time::sleep(LONG).await;
    assert_eq!(sent_to(&api, &next.server), [(false, Some(question))]);
}
