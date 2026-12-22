//! The terminal role: kept running without a window, replayed without gaps, sizes in order,
//! and a snapshot once the output outgrew what is kept.

use bytes::Bytes;
use cm_chat_screen::Screen;
use cm_proto::{ChatHostRole, TtySize};

use crate::support::{Held, Piece, contains, counted, is_counting, output_until, watch};

/// Counts for a minute at least, ten numbers to a nap: each nap is a program of its own to
/// start, which a busy machine is slow at.
const COUNTER: &[&str] = &[
    "sh",
    "-c",
    "i=0; while [ $i -lt 30000 ]; do i=$((i+1)); echo $i; [ $((i%10)) -ne 0 ] || sleep 0.02; done",
];

#[tokio::test]
async fn programs_go_on_without_a_window_and_replays_join_live_output() {
    let held = Held::start().await;
    let host = held.create().await;
    let mut first = held
        .start_role(
            &host.id,
            ChatHostRole::Terminal,
            held.program(COUNTER, Some((80, 24))),
        )
        .await;
    let seen = output_until(&mut first, |bytes| counted(bytes).len() >= 20).await;
    drop(first);

    let kept = seen.len() as u64;
    let left = held
        .until(&host.id, |host| {
            host.terminal
                .as_ref()
                .is_some_and(|terminal| !terminal.has_viewer && terminal.next > kept + 2000)
        })
        .await;
    assert!(matches!(left.state, cm_proto::ChatHostState::Live));

    let mut again = held
        .attach(&host.id, ChatHostRole::Terminal, Some(kept))
        .await
        .unwrap();
    let watched = watch(&mut again, |bytes| counted(bytes).len() >= 20).await;
    let replay = watched.replay.expect("a replay comes first");
    assert_eq!((replay.from, replay.snapshot), (kept, 0));
    assert_eq!(
        watched.pieces.first(),
        Some(&Piece::Resize(TtySize { cols: 80, rows: 24 }))
    );
    let whole = [seen.clone(), watched.replayed(), watched.output.clone()].concat();
    let numbers = counted(&whole);
    assert!(numbers.len() > 200, "{}", numbers.len());
    assert!(is_counting(&numbers), "nothing lost or repeated");
    assert_eq!(watched.live, Some(kept + watched.replayed().len() as u64));
    drop(again);

    let mut afresh = held
        .attach(&host.id, ChatHostRole::Terminal, None)
        .await
        .unwrap();
    let watched = watch(&mut afresh, |bytes| !bytes.is_empty()).await;
    assert_eq!(watched.replay.map(|replay| replay.from), Some(0));
    let whole = [watched.replayed(), watched.output].concat();
    assert!(is_counting(&counted(&whole)));
    held.stop().await;
}

#[tokio::test]
async fn sizes_replay_in_order_and_stay_while_nobody_watches() {
    let held = Held::start().await;
    let host = held.create().await;
    let program = [
        "sh",
        "-c",
        "printf a; read x; printf b; read y; printf c; exec sleep 60",
    ];
    let mut first = held
        .start_role(
            &host.id,
            ChatHostRole::Terminal,
            held.program(&program, Some((80, 24))),
        )
        .await;
    let control = first.control();
    output_until(&mut first, |bytes| contains(bytes, "a")).await;
    control.resize(100, 30).await.unwrap();
    control.send_input(Bytes::from_static(b"\n")).await.unwrap();
    output_until(&mut first, |bytes| contains(bytes, "b")).await;
    // Wider than a held terminal may be: kept to the bound.
    control.resize(1000, 500).await.unwrap();
    control.send_input(Bytes::from_static(b"\n")).await.unwrap();
    output_until(&mut first, |bytes| contains(bytes, "c")).await;
    control.detach().await.unwrap();
    drop(first);

    let bound = TtySize {
        cols: 400,
        rows: 200,
    };
    let kept = held
        .until(&host.id, |host| {
            host.terminal
                .as_ref()
                .is_some_and(|terminal| !terminal.has_viewer)
        })
        .await;
    assert_eq!(kept.terminal.unwrap().size, Some(bound));

    for _ in 0..2 {
        let mut again = held
            .attach(&host.id, ChatHostRole::Terminal, None)
            .await
            .unwrap();
        let watched = watch(&mut again, |_| true).await;
        let shape: Vec<String> = watched
            .pieces
            .iter()
            .map(|piece| match piece {
                Piece::Resize(size) => format!("{}x{}", size.cols, size.rows),
                Piece::Output(bytes) => String::from_utf8_lossy(bytes).replace("\r\n", "|"),
            })
            .collect();
        assert_eq!(shape, ["80x24", "a", "100x30", "|b", "400x200", "|c"]);
        let host = held.host(&host.id).await.unwrap();
        assert_eq!(
            host.terminal.unwrap().size,
            Some(bound),
            "no window, no change"
        );
    }
    held.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn past_the_limit_a_snapshot_draws_the_same_screen() {
    let held = Held::start().await;
    let host = held.create().await;
    let program = [
        "sh",
        "-c",
        "seq 1 400000; printf '\\033[1;32mdone\\033[0m'; exec sleep 60",
    ];
    let mut first = held
        .start_role(
            &host.id,
            ChatHostRole::Terminal,
            held.program(&program, Some((80, 24))),
        )
        .await;
    let everything = output_until(&mut first, |bytes| bytes.ends_with(b"done\x1b[0m")).await;
    assert!(
        everything.len() > 2 * 1024 * 1024 + 100_000,
        "{}",
        everything.len()
    );

    let mut again = held
        .attach(&host.id, ChatHostRole::Terminal, None)
        .await
        .unwrap();
    let watched = watch(&mut again, |_| true).await;
    let replay = watched.replay.unwrap();
    assert!(replay.from > 0 && replay.snapshot > 0, "{replay:?}");
    assert_eq!(replay.next, everything.len() as u64);

    let mut original = Screen::with_scrollback(80, 24, 1000).unwrap();
    original.feed(&everything);
    let mut replayed: Option<Screen> = None;
    for piece in &watched.pieces {
        match piece {
            Piece::Resize(size) => match &mut replayed {
                Some(screen) => screen.resize(size.cols, size.rows).unwrap(),
                None => {
                    replayed = Some(Screen::with_scrollback(size.cols, size.rows, 1000).unwrap())
                }
            },
            Piece::Output(bytes) => replayed.as_mut().unwrap().feed(bytes),
        }
    }
    let replayed = replayed.unwrap();
    assert_eq!(replayed.tail(24), original.tail(24));
    assert!(replayed.tail(24).contains("399999"));
    held.stop().await;
}
