//! Thirty-two conversations on the daemon's own runners (the most hosts there may be), each
//! filled by its bridge to what memory keeps (2,000 items, 4,096 events, 8 MiB of full texts)
//! and a full queue, measured as this process's footprint: the engine, each runner's screen and
//! each host's keepers together. For the figures, run it alone:
//! `cargo test -p cm-daemon --features fake --test chat_runner memory_served -- --nocapture`.

use std::time::{Duration, Instant};

use cm_proto::chat::ChatCommandResult;
use serde_json::{Value, json};

use crate::served::Served;
use crate::support::{commands_until, event};

const CONVERSATIONS: usize = 32;
const TURNS: usize = 700;
const MIB: u64 = 1024 * 1024;

fn footprint() -> u64 {
    cm_platform::process_footprint(std::process::id())
        .unwrap()
        .unwrap()
}

/// Letters that do not compress, so that the footprint counts them whole.
fn words(seed: u64, length: usize) -> String {
    let mut state = seed | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            char::from(b'a' + (state % 26) as u8)
        })
        .collect()
}

fn turn(session: &str, name: &str, said: String, answered: String) -> [Value; 4] {
    [
        event(json!({"kind": "turn_start", "turn": name, "session": session})),
        event(json!({"kind": "user", "text": said, "origin": "composer", "images": 0})),
        event(
            json!({"kind": "text", "turn": name, "block": format!("{name}-b"), "text": answered}),
        ),
        event(json!({"kind": "turn_end", "turn": name, "reason": "end_turn", "detail": ""})),
    ]
}

/// More turns than memory keeps, then a turn still running with four replies of 2 MiB.
fn fill(session: &str, index: usize) -> Vec<Value> {
    let seed = index as u64 * 1_000_003;
    let mut lines: Vec<Value> = (0..TURNS)
        .flat_map(|at| {
            let name = format!("t{at}");
            turn(
                session,
                &name,
                format!("message {at} {}", words(seed + at as u64, 40)),
                words(seed ^ at as u64, 200),
            )
        })
        .collect();
    lines.push(event(
        json!({"kind": "turn_start", "turn": "long", "session": session}),
    ));
    for block in 0..4 {
        for part in 0..4 {
            let chunk = words(seed + 7 * block + part, 512 * 1024);
            lines.push(event(json!({"kind": "text", "turn": "long",
                "block": format!("long-{block}"), "text": chunk})));
        }
    }
    lines
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thirty_two_full_conversations_on_the_daemons_runners() {
    let served = Served::start().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let before = footprint();
    let at = Instant::now();
    let mut started = Vec::new();
    for index in 0..CONVERSATIONS {
        let session = uuid::Uuid::new_v4().to_string();
        let resume = json!({"resume": {"session": session, "isFork": false}});
        let (host, chat) = served.start_chat(resume).await;
        served.hello(&host, index as u32 + 1, &session).await;
        served.run.say(&host, &fill(&session, index));
        started.push((host, chat.chat));
    }
    for (index, (host, chat)) in started.iter().enumerate() {
        // The long turn still runs: everything sent waits in the queue.
        commands_until(&served.run.bridge(host), |command| {
            command["type"] == "read_modes"
        })
        .await;
        for entry in 0..20 {
            let send = json!({"kind": "send", "text": format!("later {index} {entry}")});
            let key = format!("q{entry}");
            let mut queued = served.command(chat, &key, send.clone(), None).await;
            let deadline = tokio::time::Instant::now() + crate::support::WAIT;
            while matches!(queued, Ok(ChatCommandResult::Done)) {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "the long turn never began"
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
                queued = served
                    .command(chat, &format!("{key}-again"), send.clone(), None)
                    .await;
            }
            assert!(
                matches!(queued, Ok(ChatCommandResult::Queued { .. })),
                "{queued:?}"
            );
        }
    }
    let filled_in = at.elapsed();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let after = footprint();
    let grown = after.saturating_sub(before);
    eprintln!(
        "chat memory on the daemon's runners: {CONVERSATIONS} full conversations grew the \
         footprint by {} MiB ({} MiB each; {} MiB before, {} MiB after); filled in {:.1} s",
        grown / MIB,
        grown / MIB / CONVERSATIONS as u64,
        before / MIB,
        after / MIB,
        filled_in.as_secs_f64(),
    );
    assert!(
        grown < CONVERSATIONS as u64 * 32 * MIB,
        "more than 32 MiB a conversation: {} MiB",
        grown / MIB
    );
    served.stop().await;
}
