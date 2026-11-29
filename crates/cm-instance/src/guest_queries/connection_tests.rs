//! The connection's bookkeeping against a scripted helper: replies by id, callers that give up,
//! deadlines, and every way a helper is dropped.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{ExitStatus, SessionEvent};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::connection::{Connection, Failure, Life, MAX_PENDING};
use super::frame::Query;

struct Harness {
    connection: Connection,
    events: mpsc::Sender<SessionEvent>,
    frames: mpsc::Receiver<Bytes>,
}

fn harness() -> Harness {
    let (events, receiver) = mpsc::channel(16);
    let life = Life::new(CancellationToken::new(), Arc::default());
    let (connection, frames) = Connection::new(receiver, life);
    Harness {
        connection,
        events,
        frames,
    }
}

fn reply(id: u64, stdout: &str) -> SessionEvent {
    SessionEvent::Stdout(Bytes::from(format!(
        "{id} 0 0 {} 0\n{stdout}",
        stdout.len()
    )))
}

fn later() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

/// Lets the reader take what was sent so far.
async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn matches_replies_to_their_requests_in_any_order() {
    let mut harness = harness();
    let first = harness
        .connection
        .ask(Query::List, b"known\n", 100, later());
    let second = harness.connection.ask(Query::Open, b"", 100, later());
    let events = harness.events.clone();
    let answer = async move {
        settle().await;
        events.send(reply(2, "open\n")).await.unwrap();
        events.send(reply(1, "listed\n")).await.unwrap();
    };
    let (first, second, ()) = tokio::join!(first, second, answer);
    assert_eq!(first.unwrap().stdout, b"listed\n");
    assert_eq!(second.unwrap().stdout, b"open\n");
    assert_eq!(
        &harness.frames.recv().await.unwrap()[..],
        b"1 list 100 6\nknown\n"
    );
    assert_eq!(&harness.frames.recv().await.unwrap()[..], b"2 open 100 0\n");
    assert!(!harness.connection.is_ended());
}

#[tokio::test]
async fn a_caller_that_gives_up_leaves_the_others_their_replies() {
    let harness = harness();
    let given_up = tokio::time::timeout(
        Duration::from_millis(1),
        harness.connection.ask(Query::List, b"", 100, later()),
    );
    assert!(given_up.await.is_err());
    let next = harness.connection.ask(Query::Open, b"", 100, later());
    let events = harness.events.clone();
    let answer = async move {
        settle().await;
        events.send(reply(1, "late\n")).await.unwrap();
        events.send(reply(2, "mine\n")).await.unwrap();
    };
    let (next, ()) = tokio::join!(next, answer);
    assert_eq!(next.unwrap().stdout, b"mine\n");
    assert!(!harness.connection.is_ended());
}

#[tokio::test(start_paused = true)]
async fn an_overdue_request_ends_the_helper_even_after_its_caller_left() {
    let harness = harness();
    let deadline = Instant::now() + Duration::from_secs(5);
    let given_up = tokio::time::timeout(
        Duration::from_secs(1),
        harness.connection.ask(Query::Open, b"", 100, deadline),
    );
    assert!(given_up.await.is_err());
    assert!(!harness.connection.is_ended());
    tokio::time::sleep_until(deadline).await;
    settle().await;
    assert!(harness.connection.is_ended());
    let after = harness.connection.ask(Query::Open, b"", 100, later()).await;
    assert_eq!(after, Err(Failure::Ended));
}

#[tokio::test]
async fn a_malformed_reply_ends_the_helper_for_everyone_waiting() {
    let harness = harness();
    let first = harness.connection.ask(Query::List, b"", 100, later());
    let second = harness.connection.ask(Query::Open, b"", 100, later());
    let events = harness.events.clone();
    let answer = async move {
        settle().await;
        events
            .send(SessionEvent::Stdout(Bytes::from_static(b"9 0 0 0 0\n")))
            .await
            .unwrap();
    };
    let (first, second, ()) = tokio::join!(first, second, answer);
    assert_eq!(first, Err(Failure::Ended));
    assert_eq!(second, Err(Failure::Ended));
    assert!(harness.connection.is_ended());
}

#[tokio::test]
async fn a_reply_over_its_limit_ends_the_helper() {
    let harness = harness();
    let asked = harness.connection.ask(Query::Open, b"", 4, later());
    let events = harness.events.clone();
    let answer = async move {
        settle().await;
        events.send(reply(1, "too long\n")).await.unwrap();
    };
    let (asked, ()) = tokio::join!(asked, answer);
    assert_eq!(asked, Err(Failure::Ended));
    assert!(harness.connection.is_ended());
}

#[tokio::test]
async fn the_helper_exiting_fails_what_is_waiting() {
    let harness = harness();
    let asked = harness.connection.ask(Query::Open, b"", 100, later());
    let events = harness.events.clone();
    let exit = async move {
        settle().await;
        events
            .send(SessionEvent::Exit(ExitStatus::Code(127)))
            .await
            .unwrap();
    };
    let (asked, ()) = tokio::join!(asked, exit);
    assert_eq!(asked, Err(Failure::Ended));
    assert!(harness.connection.is_ended());
}

#[tokio::test]
async fn more_requests_than_allowed_wait_for_no_one() {
    let harness = harness();
    let mut waiting = Vec::new();
    for _ in 0..MAX_PENDING {
        let mut asked = Box::pin(harness.connection.ask(Query::Open, b"", 100, later()));
        assert!(poll_once(asked.as_mut()).await.is_none());
        waiting.push(asked);
    }
    let extra = harness.connection.ask(Query::Open, b"", 100, later()).await;
    assert_eq!(extra, Err(Failure::Busy));
    assert!(!harness.connection.is_ended(), "busy is no failure");
}

async fn poll_once<F: std::future::Future + Unpin>(future: F) -> Option<F::Output> {
    tokio::time::timeout(Duration::ZERO, future).await.ok()
}

#[tokio::test]
async fn letting_go_ends_the_helper_and_its_frames() {
    let mut harness = harness();
    harness
        .connection
        .send_sources(Bytes::from_static(b"sources 0 0\n"));
    drop(harness.connection);
    assert_eq!(&harness.frames.recv().await.unwrap()[..], b"sources 0 0\n");
    assert!(harness.frames.recv().await.is_none());
    settle().await;
    assert!(harness.events.is_closed(), "the reader let its events go");
}
