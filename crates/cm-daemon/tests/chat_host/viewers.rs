//! One viewer per role: a new one takes over, and one that stops reading is let go after the
//! program was held up for at most five seconds.

use std::time::Duration;

use cm_client::HeldEvent;
use cm_proto::{ChatHostDetachReason, ChatHostRole, ClientKind, ErrorCode};
use tokio::time::Instant;

use crate::support::{Held, contains, output_until, rest, watch};

#[tokio::test]
async fn a_new_viewer_takes_over_and_the_old_one_is_told() {
    let held = Held::start().await;
    let host = held.create().await;
    let program = ["sh", "-c", "echo up; exec sleep 60"];
    for (role, tty) in [
        (ChatHostRole::Terminal, Some((80, 24))),
        (ChatHostRole::Bridge, None),
    ] {
        let mut starter = held
            .start_role(&host.id, role, held.program(&program, tty))
            .await;
        // The end of the line may come by itself.
        output_until(&mut starter, |bytes| contains(bytes, "\n")).await;
        let mut second = held.attach(&host.id, role, None).await.unwrap();
        let watched = watch(&mut second, |_| true).await;
        assert!(contains(&watched.replayed(), "up"));
        assert_eq!(
            rest(&mut starter).await,
            [HeldEvent::Detached(ChatHostDetachReason::TakenOver)]
        );
        let mut third = held.attach(&host.id, role, None).await.unwrap();
        watch(&mut third, |_| true).await;
        assert_eq!(
            rest(&mut second).await,
            [HeldEvent::Detached(ChatHostDetachReason::TakenOver)]
        );
        let watching = held.host(&host.id).await.unwrap();
        let status = match role {
            ChatHostRole::Terminal => watching.terminal,
            ChatHostRole::Bridge => watching.bridge,
        };
        assert!(status.unwrap().has_viewer);
        drop(third);
    }
    held.stop().await;
}

#[tokio::test]
async fn only_the_app_watches_and_unknown_hosts_are_refused() {
    let held = Held::start().await;
    let host = held.create().await;
    let refused = held
        .attach(&host.id, ChatHostRole::Terminal, None)
        .await
        .err()
        .unwrap();
    assert_eq!(
        refused.code,
        ErrorCode::NotFound,
        "no session fills the role yet"
    );
    let unknown = held
        .attach(&"0".repeat(32), ChatHostRole::Terminal, None)
        .await
        .err()
        .unwrap();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let options = cm_client::ConnectOptions::existing(ClientKind::Cli, held.daemon.paths.socket());
    let params = cm_proto::AttachChatHost {
        host: host.id.clone(),
        role: ChatHostRole::Terminal,
        after: None,
    };
    let cli = cm_client::attach_chat_host(&options, params)
        .await
        .err()
        .unwrap();
    assert_eq!(cli.code, ErrorCode::InvalidRequest);
    held.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_viewer_that_stops_reading_holds_the_program_up_five_seconds_at_most() {
    let held = Held::start().await;
    let host = held.create().await;
    let program = [
        "sh",
        "-c",
        "yes 0123456789abcdefghijklmnopqrstuvwxyz | head -c 300000000",
    ];
    let starter = held
        .start_role(
            &host.id,
            ChatHostRole::Terminal,
            held.program(&program, Some((80, 24))),
        )
        .await;
    drop(starter);
    let mut stalled = held
        .attach(&host.id, ChatHostRole::Terminal, None)
        .await
        .unwrap();

    // While the stalled viewer's queue is full, the output stops moving, then goes on.
    let started = Instant::now();
    let mut last = (0, Instant::now());
    let mut longest = Duration::ZERO;
    while started.elapsed() < Duration::from_secs(9) {
        let next = held.host(&host.id).await.unwrap().terminal.unwrap().next;
        if next != last.0 {
            longest = longest.max(last.1.elapsed());
            last = (next, Instant::now());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    longest = longest.max(last.1.elapsed());
    assert!(
        longest >= Duration::from_secs(2),
        "the program was held up: {longest:?}"
    );
    assert!(
        longest <= Duration::from_secs(7),
        "but not for long: {longest:?}"
    );

    let events = rest(&mut stalled).await;
    assert_eq!(
        events.last(),
        Some(&HeldEvent::Detached(ChatHostDetachReason::Lagged))
    );
    let host = held.host(&host.id).await.unwrap();
    assert!(!host.terminal.unwrap().has_viewer);
    held.stop().await;
}
