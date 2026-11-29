//! The gate on its own: what each answer becomes, the time limit, one dialog at a time, and the
//! pause after misses in a row. On a paused clock.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ErrorCode, PRESENCE_TIMEOUT};
use tokio_util::sync::CancellationToken;

use super::{Checked, Confirmed, Gate, Verdict};
use crate::remote::audit::Entry;
use crate::remote::testing::presence::ScriptedPresence;

fn gate() -> (Gate, ScriptedPresence) {
    let presence = ScriptedPresence::default();
    (Gate::new(Arc::new(presence.clone())), presence)
}

async fn confirm(gate: &Gate) -> Checked {
    let asking = gate.begin().expect("no other dialog");
    asking
        .confirm(
            "allow “Pixel” to control this computer",
            &CancellationToken::new(),
        )
        .await
}

fn refused(checked: Checked) -> (ErrorCode, Option<String>, Option<Entry>) {
    let Checked::Refused(refusal) = checked else {
        panic!("not refused: {checked:?}");
    };
    let reason = refusal.error.param("reason").map(str::to_owned);
    (refusal.error.code, reason, refusal.entry)
}

#[tokio::test(start_paused = true)]
async fn the_system_s_answer_decides() {
    let (gate, presence) = gate();
    assert!(matches!(
        confirm(&gate).await,
        Checked::Confirmed(Confirmed::BySystem)
    ));
    presence.say(Verdict::Unavailable);
    assert!(matches!(
        confirm(&gate).await,
        Checked::Confirmed(Confirmed::InAppOnly)
    ));
    presence.say(Verdict::Cancelled);
    assert_eq!(
        refused(confirm(&gate).await),
        (
            ErrorCode::PresenceCancelled,
            None,
            Some(Entry::PresenceCancelled)
        )
    );
    presence.say(Verdict::Failed);
    assert_eq!(
        refused(confirm(&gate).await),
        (
            ErrorCode::PresenceFailed,
            Some("failed".to_owned()),
            Some(Entry::PresenceFailed)
        )
    );
    presence.say(Verdict::NotShown("notShown"));
    assert_eq!(
        refused(confirm(&gate).await),
        (
            ErrorCode::PresenceFailed,
            Some("notShown".to_owned()),
            Some(Entry::PresenceFailed)
        )
    );
    assert_eq!(
        presence.reasons(),
        vec!["allow “Pixel” to control this computer"; 5]
    );
}

#[tokio::test(start_paused = true)]
async fn a_dialog_nobody_answers_times_out_and_closes() {
    let (gate, presence) = gate();
    presence.wait();
    let started = tokio::time::Instant::now();
    let Checked::Refused(refusal) = confirm(&gate).await else {
        panic!("not refused");
    };
    assert_eq!(refusal.error.code, ErrorCode::PresenceTimedOut);
    assert_eq!(refusal.error.param("seconds"), Some("60"));
    assert_eq!(refusal.entry, Some(Entry::PresenceTimedOut));
    assert_eq!(started.elapsed(), PRESENCE_TIMEOUT);
    assert_eq!((presence.showing(), presence.closed()), (0, 1));
}

#[tokio::test(start_paused = true)]
async fn the_dialog_closes_when_its_request_ends() {
    let (gate, presence) = gate();
    presence.wait();
    let ended = CancellationToken::new();
    let asking = gate.begin().unwrap();
    let ending = ended.clone();
    let (checked, ()) = tokio::join!(asking.confirm("give “Pixel” full access", &ended), async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        ending.cancel();
    });
    assert!(matches!(checked, Checked::Ended));
    assert_eq!((presence.showing(), presence.closed()), (0, 1));
}

#[tokio::test(start_paused = true)]
async fn shows_one_dialog_at_a_time() {
    let (gate, presence) = gate();
    let asking = gate.begin().unwrap();
    let refusal = gate.begin().err().expect("busy while one shows");
    assert_eq!(refusal.error.code, ErrorCode::Busy);
    assert_eq!(refusal.error.param("reason"), Some("presence"));
    assert_eq!(refusal.entry, None);
    drop(asking);
    assert!(gate.begin().is_ok());
    assert_eq!(presence.asked(), 0);
}

#[tokio::test(start_paused = true)]
async fn misses_in_a_row_pause_the_next_dialog() {
    let (gate, presence) = gate();
    for verdict in [Verdict::Cancelled, Verdict::Failed] {
        presence.say(verdict);
        refused(confirm(&gate).await);
    }
    presence.wait();
    refused(confirm(&gate).await);
    assert_eq!(presence.asked(), 3);

    let throttled = confirm(&gate).await;
    let Checked::Refused(refusal) = throttled else {
        panic!("not paused");
    };
    assert_eq!(refusal.error.code, ErrorCode::RateLimited);
    assert_eq!(refusal.error.param("retryAfter"), Some("30"));
    assert_eq!(refusal.entry, Some(Entry::PresenceThrottled));
    assert_eq!(presence.asked(), 3, "no dialog while paused");

    tokio::time::advance(Duration::from_secs(30)).await;
    presence.say(Verdict::Cancelled);
    refused(confirm(&gate).await);
    let Checked::Refused(refusal) = confirm(&gate).await else {
        panic!("not paused");
    };
    assert_eq!(refusal.error.param("retryAfter"), Some("60"), "it doubles");

    tokio::time::advance(Duration::from_secs(60)).await;
    assert!(matches!(confirm(&gate).await, Checked::Confirmed(_)));
    presence.say(Verdict::Cancelled);
    assert_eq!(
        refused(confirm(&gate).await).0,
        ErrorCode::PresenceCancelled,
        "a verification starts the count again"
    );
}

#[tokio::test(start_paused = true)]
async fn the_pause_stops_growing_at_five_minutes() {
    let (gate, presence) = gate();
    for _ in 0..12 {
        presence.say(Verdict::Failed);
        refused(confirm(&gate).await);
        tokio::time::advance(Duration::from_secs(10 * 60)).await;
    }
    presence.say(Verdict::Failed);
    refused(confirm(&gate).await);
    let Checked::Refused(refusal) = confirm(&gate).await else {
        panic!("not paused");
    };
    assert_eq!(refusal.error.param("retryAfter"), Some("300"));
}

#[tokio::test(start_paused = true)]
async fn no_way_to_verify_is_no_miss() {
    let (gate, presence) = gate();
    for _ in 0..5 {
        presence.say(Verdict::Unavailable);
        assert!(matches!(
            confirm(&gate).await,
            Checked::Confirmed(Confirmed::InAppOnly)
        ));
        presence.say(Verdict::NotShown("busy"));
        refused(confirm(&gate).await);
    }
    assert_eq!(presence.asked(), 10);
}
