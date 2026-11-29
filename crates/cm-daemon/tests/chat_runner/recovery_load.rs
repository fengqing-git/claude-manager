//! Thirty-two conversations on the daemon's own runners (the most hosts there may be), eight of
//! which break at once (two runners panic, two stop by themselves, two bridges and two
//! `claude`s are killed): the other twenty-four answer as quickly while the eight are rebuilt,
//! their logs go on without a snapshot, and the daemon's footprint after the rebuilds is
//! measured. For the figures, run it alone:
//! `cargo test -p cm-daemon --features fake --test chat_runner recovery_load -- --nocapture`.

use std::time::{Duration, Instant};

use cm_client::{ChatWatch, ChatWatchItem};
use cm_daemon::testing::ChatFault;
use cm_proto::ViewerPlace;
use cm_proto::chat::{ChatOpened, ChatRef};
use futures::future::join_all;
use serde_json::json;

use crate::recovery_support::{QUICK, rebuilt};
use crate::served::{Served, has, next, until};
use crate::support::{event, file_until, hello, parse_lines};

const CONVERSATIONS: usize = 32;
const BROKEN: usize = 8;
const MIB: u64 = 1024 * 1024;

struct Conversation {
    host: String,
    chat: ChatRef,
    tab: ChatWatch,
    epoch: String,
}

fn footprint() -> u64 {
    cm_platform::process_footprint(std::process::id())
        .unwrap()
        .unwrap()
}

fn session_of(index: usize) -> String {
    format!("{index:08x}-7b3d-4e5f-8a9b-1c2d3e4f5a6b")
}

/// How long a turn the bridge reports takes to reach the tab, whole.
async fn answer_time(served: &Served, conversation: &mut Conversation, turn: &str) -> Duration {
    let session = &conversation.chat.session;
    let at = Instant::now();
    served.run.say(
        &conversation.host,
        &[
            event(json!({"kind": "turn_start", "turn": turn, "session": session})),
            event(
                json!({"kind": "text", "turn": turn, "block": format!("{turn}-b"), "text": "ok"}),
            ),
            event(json!({"kind": "turn_end", "turn": turn, "reason": "end_turn", "detail": ""})),
        ],
    );
    let items = until(&mut conversation.tab, |item| {
        has(item, |event| {
            event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "turnEnd"
        })
    })
    .await;
    assert!(
        !items
            .iter()
            .any(|item| matches!(item, ChatWatchItem::Opened(_))),
        "a conversation that did not break goes on in its own log"
    );
    at.elapsed()
}

/// Waits for a `claude` started after the first ones that resumes `session`.
async fn until_resumed(ctl: &std::path::Path, session: &str) {
    let resumes = |run: &usize| {
        std::fs::read(ctl.join(format!("claude-{run}.args")))
            .is_ok_and(|args| String::from_utf8_lossy(&args).contains(session))
    };
    let deadline = tokio::time::Instant::now() + crate::support::WAIT;
    while !(CONVERSATIONS + 1..=CONVERSATIONS * 2).any(|run| resumes(&run)) {
        if tokio::time::Instant::now() > deadline {
            let started: Vec<usize> = (1..=CONVERSATIONS * 2)
                .filter(|run| ctl.join(format!("claude-{run}.args")).exists())
                .collect();
            panic!("no claude resumed {session}; runs started: {started:?}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn summary(times: &mut [Duration]) -> String {
    times.sort();
    let at = |share: f64| times[((times.len() as f64 - 1.0) * share).round() as usize];
    format!(
        "median {:.0} ms, p95 {:.0} ms, longest {:.0} ms",
        at(0.5).as_secs_f64() * 1000.0,
        at(0.95).as_secs_f64() * 1000.0,
        at(1.0).as_secs_f64() * 1000.0
    )
}

/// Every healthy conversation answers one turn, all at once.
async fn round(served: &Served, healthy: &mut [Conversation], turn: &str) -> Vec<Duration> {
    join_all(
        healthy
            .iter_mut()
            .map(|conversation| answer_time(served, conversation, turn)),
    )
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn eight_of_thirty_two_breaking_leave_the_others_answering() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut conversations = Vec::new();
    for index in 0..CONVERSATIONS {
        let session = session_of(index);
        let resume = json!({"resume": {"session": session, "isFork": false}});
        let (host, started) = served.start_chat(resume).await;
        served.hello(&host, index as u32 + 1, &session).await;
        let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
        let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
            panic!("a snapshot");
        };
        conversations.push(Conversation {
            host,
            chat: started.chat,
            tab,
            epoch: snapshot.epoch,
        });
    }
    let mut healthy = conversations.split_off(BROKEN);
    let mut broken = conversations;
    let mut calm = round(&served, &mut healthy, "calm").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before = footprint();

    let data = served.run.daemon.paths.data_dir();
    for (index, conversation) in broken.iter().enumerate() {
        match index % 4 {
            0 => {
                cm_daemon::testing::break_chat(data, &conversation.chat, ChatFault::Panic)
                    .await
                    .unwrap()
                    .unwrap();
            }
            1 => {
                cm_daemon::testing::break_chat(data, &conversation.chat, ChatFault::Stop)
                    .await
                    .unwrap()
                    .unwrap();
            }
            2 => std::fs::write(served.run.bridge(&conversation.host).join("kill"), "").unwrap(),
            _ => std::fs::write(
                served.run.ctl_file(&format!("claude-{}.kill", index + 1)),
                "",
            )
            .unwrap(),
        }
    }
    let during_at = Instant::now();
    let mut during = round(&served, &mut healthy, "during").await;
    let during_took = during_at.elapsed();

    // The eight come back, each with a `claude` of its own that resumes its session.
    let rebuilt_at = Instant::now();
    join_all(
        broken
            .iter_mut()
            .map(|conversation| rebuilt(&mut conversation.tab, &conversation.epoch)),
    )
    .await;
    for conversation in &broken {
        let session = conversation.chat.session.clone();
        until_resumed(served.run.ctl.path(), &session).await;
        served.run.say(&conversation.host, &[hello(&session)]);
        file_until(
            &served.run.bridge(&conversation.host).join("commands.jsonl"),
            |bytes| {
                parse_lines(bytes)
                    .iter()
                    .filter(|command| command["type"] == "read_modes")
                    .count()
                    >= 2
            },
        )
        .await;
    }
    let rebuilt_in = rebuilt_at.elapsed();
    let mut after_rounds = round(&served, &mut healthy, "after").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let after = footprint();

    eprintln!(
        "{BROKEN} of {CONVERSATIONS} broken at once; the other {}: before {}; while rebuilt {} \
         (the round took {:.0} ms); after {}. The {BROKEN} were back in {:.1} s. Footprint \
         {} MiB before the breaks, {} MiB after the rebuilds.",
        healthy.len(),
        summary(&mut calm),
        summary(&mut during),
        during_took.as_secs_f64() * 1000.0,
        summary(&mut after_rounds),
        rebuilt_in.as_secs_f64(),
        before / MIB,
        after / MIB,
    );
    let slowest = during.iter().max().copied().unwrap_or_default();
    assert!(
        slowest < Duration::from_secs(5),
        "a conversation that did not break waited {slowest:?}"
    );
    assert!(
        after < before + BROKEN as u64 * 32 * MIB,
        "rebuilds kept what they replaced: {} MiB to {} MiB",
        before / MIB,
        after / MIB
    );
    served.stop().await;
}
