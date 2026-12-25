//! A notification that rings and that the server did not take is tried again, whether the phone's
//! Live Activity was asked first or not: so often that none is lost, and as the same one, so that
//! a phone that has it already makes no second sound.

use cm_remote::Platform;
use pretty_assertions::assert_eq;

use super::*;
use crate::remote::live::alert::TRIES_AGAIN;
use crate::remote::push::send::PushRefusal;
use crate::remote::relay::frame;
use crate::remote::testing::phone::FakePhone;
use crate::remote::testing::server::{COMPUTER, Fate};

/// What came again and makes no sound, as the phone has it.
const AGAIN: (bool, bool) = QUIET;

impl Api {
    /// The computer loses its connection: whatever it sends goes nowhere.
    async fn goes_offline(&mut self, refusal: PushRefusal) {
        self.harness.server.pushes_are(Fate::Refused(refusal));
        self.conn.close(4000).await;
    }

    async fn comes_back(&mut self) {
        self.harness.server.pushes_are(Fate::Taken);
        let mut conn = loop {
            if let Some(conn) = self.harness.relay.accept().await {
                break conn;
            }
        };
        conn.send(frame::server::hello(COMPUTER, 65_536, 60)).await;
        conn.send(frame::server::presence(&[])).await;
        self.conn = conn;
    }

    /// When each notification the phone got says that it was made.
    fn made(&self) -> Vec<u64> {
        let told = self.told().into_iter();
        told.map(|message| message.created_at_millis).collect()
    }
}

/// As the first need since the daemon started may, whose server said nothing yet of what it knows.
#[tokio::test(start_paused = true)]
async fn one_that_rang_at_once_and_did_not_go_is_tried_again() {
    for refusal in [
        PushRefusal::Failed,
        PushRefusal::RateLimited,
        PushRefusal::Other,
    ] {
        let mut api = given(&["quickApprove"], Alerting::Unknown).await;
        api.harness.server.refuse_next_push(refusal);
        api.asks_to_run("pnpm test");
        api.idle(LONG).await;
        assert_eq!(api.rung(), [ALOUD], "{refusal:?}");
        assert_eq!(api.alerts(), 0);
    }

    // A phone that takes none is left alone.
    let mut api = given(&["quickApprove"], Alerting::Unknown).await;
    let server = Arc::clone(&api.harness.server);
    server.refuse_next_push(PushRefusal::NotRegistered);
    api.asks_to_run("pnpm test");
    api.idle(LONG).await;
    assert_eq!(api.rung(), []);
}

/// The server takes no summaries for a while.
#[tokio::test(start_paused = true)]
async fn one_that_did_not_go_while_the_activity_is_limited_is_tried_again() {
    let mut api = quick(Alerting::TAKEN).await;
    let server = Arc::clone(&api.harness.server);
    server.refuse_next_live(LiveRefusal::RateLimited(Duration::from_secs(60)));
    api.replies("Running the tests");
    api.passes(20).await;
    server.refuse_next_push(PushRefusal::Failed);
    api.asks_to_run("pnpm test");
    api.idle(LONG).await;
    assert_eq!((api.alerts(), api.rung()), (0, vec![ALOUD]));
}

/// What was answered meanwhile is not.
#[tokio::test(start_paused = true)]
async fn one_that_did_not_go_and_was_answered_is_not_tried_again() {
    let mut api = given(&["quickApprove"], Alerting::Unknown).await;
    api.harness.server.refuse_next_push(PushRefusal::Failed);
    api.asks_to_run("pnpm test");
    api.passes(20).await;
    api.replies("Running the tests");
    api.idle(LONG).await;
    assert!(!api.rung().contains(&ALOUD));
}

/// An Android phone's is tried again too, an older phone's is not.
#[tokio::test(start_paused = true)]
async fn an_android_phones_is_tried_again_and_an_older_phones_goes_once() {
    for (features, times) in [("quickApprove", 1), ("crew2", 0)] {
        let mut api = given(&["crew2"], Alerting::TAKEN).await;
        let mut phone = FakePhone::new(3);
        phone.platform = Platform::Android;
        let id = api.harness.pair(&mut api.conn, &mut phone).await;
        api.notes.set_features(id, vec![features.to_owned()]);
        let server = Arc::clone(&api.harness.server);
        // Both phones' first ones do not go.
        server.refuse_next_push(PushRefusal::Failed);
        server.refuse_next_push(PushRefusal::Failed);
        api.asks_to_run("pnpm test");
        api.idle(LONG).await;
        let pushes = server.pushes();
        let device = phone.device.to_string();
        assert!(pushes.iter().all(|push| push.device == device));
        assert_eq!(pushes.len(), times, "{features}");
    }
}

/// The push service's word is lost each time, as where it takes longer than the server waits: the
/// phone has rung, and is not to again.
#[tokio::test(start_paused = true)]
async fn one_whose_word_is_lost_each_time_makes_one_sound() {
    let mut api = quick(Alerting::TAKEN).await;
    api.harness.server.pushes_are(Fate::WordLost);
    api.asks_to_run("pnpm test");
    api.idle(3 * LONG).await;
    assert_eq!(api.alerts(), 1);
    let rung = api.rung();
    assert_eq!(rung[..2], [QUIET, ALOUD]);
    assert_eq!(rung[2..], [AGAIN; TRIES_AGAIN]);
    let made = api.made();
    assert!(made[0] < made[1], "{made:?}");
    assert!(made[2..].iter().all(|again| *again == made[1]), "{made:?}");

    // The phone may have it, so it is taken down there as ever, and the next card is news.
    api.harness.server.pushes_are(Fate::Taken);
    api.replies("Running the tests");
    api.passes(40).await;
    assert_eq!(api.rung().last(), Some(&GONE));
    api.asks("request-2", "pnpm lint");
    api.idle(LONG).await;
    let (rung, made) = (api.rung(), api.made());
    assert_eq!(rung[rung.len() - 3..], [GONE, QUIET, ALOUD]);
    let last = &made[made.len() - 4..];
    assert!(last.is_sorted_by(|one, next| one < next), "{last:?}");
}

/// Whatever the server answers that it did not take it, it does so of five more, and no more
/// come until something else needs the person.
#[tokio::test(start_paused = true)]
async fn one_the_server_never_takes_is_tried_five_times_more() {
    for refusal in [
        PushRefusal::Failed,
        PushRefusal::RateLimited,
        PushRefusal::Other,
    ] {
        let mut api = given(&["quickApprove"], Alerting::Unknown).await;
        let server = Arc::clone(&api.harness.server);
        server.pushes_are(Fate::Refused(refusal));
        api.asks_to_run("pnpm test");
        api.idle(3 * LONG).await;
        let tried = server.tried_at();
        let waits = tried.windows(2).map(|pair| (pair[1] - pair[0]).as_secs());
        let waits: Vec<u64> = waits.collect();
        assert_eq!(waits, [30, 60, 120, 300, 300], "{refusal:?}");
        server.pushes_are(Fate::Taken);
        api.replies("Running the tests");
        api.passes(40).await;
        api.asks("request-2", "pnpm lint");
        api.passes(40).await;
        assert_eq!(api.rung().last(), Some(&ALOUD), "{refusal:?}");
    }
}

/// The one without a sound came, and the one that rings never does: what needs no answer any more
/// is taken down all the same, and until then the activity offers its answers.
#[tokio::test(start_paused = true)]
async fn what_came_is_taken_down_after_the_one_that_rings_was_given_up() {
    let mut api = quick(Alerting::TAKEN).await;
    let server = Arc::clone(&api.harness.server);
    api.asks_to_run("pnpm test");
    api.passes(10).await;
    assert_eq!(api.rung(), [QUIET]);
    server.pushes_are(Fate::Refused(PushRefusal::RateLimited));
    api.idle(3 * LONG).await;
    assert_eq!(server.tried_at().len(), 2 + TRIES_AGAIN);
    let need = api.last_summary().y.expect("it still needs the person");
    assert_eq!(need.act, LIVE_ACT_ALLOW | LIVE_ACT_DENY);
    server.pushes_are(Fate::Taken);
    api.replies("Running the tests");
    api.passes(40).await;
    assert_eq!(api.rung(), [QUIET, GONE]);
}

/// Without a connection to the server none of the tries counts, whether nothing goes out or it
/// goes nowhere: it comes once there is one.
#[tokio::test(start_paused = true)]
async fn what_waits_for_the_connection_waits_for_as_long_as_it_takes() {
    for refusal in [PushRefusal::Unreachable, PushRefusal::Other] {
        let mut api = quick(Alerting::TAKEN).await;
        let server = Arc::clone(&api.harness.server);
        api.goes_offline(refusal).await;
        api.asks_to_run("pnpm test");
        tokio::time::sleep(2 * LONG).await;
        assert!(server.tried_at().len() > 2 + TRIES_AGAIN, "{refusal:?}");
        api.comes_back().await;
        api.idle(LONG).await;
        assert_eq!(api.rung().last(), Some(&ALOUD), "{refusal:?}");
        let tried = server.tried_at().len();
        api.idle(LONG).await;
        assert_eq!(server.tried_at().len(), tried, "{refusal:?}: once");
    }
}

/// It goes as soon as the computer is connected again, however long it was not, and however
/// little ago the last try was.
#[tokio::test(start_paused = true)]
async fn what_did_not_go_goes_as_the_computer_is_connected_again() {
    for away in [Duration::from_secs(8), 2 * LONG] {
        let mut api = quick(Alerting::NOT_TAKEN).await;
        let server = Arc::clone(&api.harness.server);
        api.goes_offline(PushRefusal::Unreachable).await;
        api.asks_to_run("pnpm test");
        tokio::time::sleep(away).await;
        api.comes_back().await;
        let (back, tried) = (Instant::now(), server.tried_at());
        let last = *tried.last().expect("it was tried");
        if away < LONG {
            assert!(back - last < Duration::from_secs(25), "{:?}", back - last);
        }
        api.idle(LONG).await;
        assert_eq!(api.rung(), [ALOUD], "{away:?}");
        let went = server.pushed_at()[0] - back;
        assert!(went < Duration::from_secs(1), "{away:?}: {went:?}");
        assert_eq!(server.tried_at().len(), tried.len() + 1);
    }
}
