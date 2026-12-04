//! Thirty-two full conversations on the daemon's runners (as `chat_runner/memory_served.rs`
//! fills them), each with a phone watching it, measured as this process's footprint against
//! the service's 24 MiB a conversation, and what one `chat.list` takes through a phone's
//! session and the relay. Heavy; for the figures, run it alone:
//! `cargo test -p cm-daemon --features fake --test remote_chats load -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::setup::{Computer, PhoneLink};
use crate::support::event;

const CONVERSATIONS: usize = 32;
const TURNS: usize = 700;
const MIB: u64 = 1024 * 1024;
/// `chat::service::MAX_UNWATCHED_BYTES`.
const BUDGET: u64 = 24 * MIB;

fn footprint() -> u64 {
    cm_platform::process_footprint(std::process::id())
        .unwrap()
        .unwrap()
}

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

fn fill(session: &str, index: usize) -> Vec<Value> {
    let seed = index as u64 * 1_000_003;
    let mut lines = Vec::new();
    for at in 0..TURNS {
        let name = format!("t{at}");
        lines.extend([
            event(json!({"kind": "turn_start", "turn": name, "session": session})),
            event(json!({"kind": "user", "text": format!("message {at} {}",
                words(seed + at as u64, 40)), "origin": "composer", "images": 0})),
            event(
                json!({"kind": "text", "turn": name, "block": format!("{name}-b"),
                "text": words(seed ^ at as u64, 200)}),
            ),
            event(json!({"kind": "turn_end", "turn": name, "reason": "end_turn", "detail": ""})),
        ]);
    }
    lines.push(event(
        json!({"kind": "turn_start", "turn": "long", "session": session}),
    ));
    for block in 0..4 {
        for part in 0..4 {
            lines.push(event(json!({"kind": "text", "turn": "long",
                "block": format!("long-{block}"),
                "text": words(seed + 7 * block + part, 512 * 1024)})));
        }
    }
    lines
}

/// Until the footprint holds still: every line the bridges were given is taken in. The phone
/// answers the computer's pings meanwhile.
async fn settle(phone: &mut PhoneLink) {
    let mut last = footprint();
    let mut still = 0;
    for _ in 0..180 {
        phone.idle(Duration::from_secs(1)).await;
        let now = footprint();
        still = if now.abs_diff(last) < 2 * MIB {
            still + 1
        } else {
            0
        };
        last = now;
        if still >= 3 {
            return;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "heavy: run alone for the figures"]
async fn thirty_two_conversations_each_watched_by_a_phone() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let before = footprint();
    let mut chats = Vec::new();
    for index in 0..CONVERSATIONS {
        let session = uuid::Uuid::new_v4().to_string();
        let resume = json!({"resume": {"session": session, "isFork": false}});
        let (host, started) = computer.served.start_chat(resume).await;
        computer
            .served
            .hello(&host, index as u32 + 1, &session)
            .await;
        computer.served.run.say(&host, &fill(&session, index));
        chats.push(started.chat);
    }
    settle(&mut phone).await;
    let filled = footprint();
    let data = computer.data().to_owned();
    let mut watching = Vec::new();
    for (index, chat) in chats.iter().enumerate() {
        let phone_id = format!("00000000-0000-4000-8000-{index:012}");
        let watch = cm_daemon::testing::watch_chat_as_phone(&data, &phone_id, chat.clone())
            .await
            .unwrap()
            .unwrap();
        watching.push(watch);
    }
    // The paired phone itself follows as many as one session may.
    for chat in chats.iter().take(cm_remote::api::limits::MAX_OPEN_CHATS) {
        let opened = phone
            .call("chat.open", json!({"chat": chat}))
            .await
            .unwrap();
        assert!(opened["subscription"].is_u64());
    }
    phone.idle(Duration::from_secs(2)).await;
    settle(&mut phone).await;
    let after = footprint();
    let mut timings = Vec::new();
    let mut listed = 0;
    for _ in 0..5 {
        let at = Instant::now();
        let list = phone.call("chat.list", json!({})).await.unwrap();
        timings.push(at.elapsed());
        listed = list["live"].as_array().unwrap().len();
    }
    timings.sort();
    let grown = after.saturating_sub(before);
    eprintln!(
        "remote chats: {CONVERSATIONS} full conversations, each watched by a phone, grew the \
         footprint by {} MiB ({} MiB each, budget {} MiB; {} MiB before, {} MiB filled, {} MiB \
         watched); chat.list through the phone's session: {} live, median {:.1} ms, slowest \
         {:.1} ms",
        grown / MIB,
        grown / MIB / CONVERSATIONS as u64,
        BUDGET / MIB,
        before / MIB,
        filled / MIB,
        after / MIB,
        listed,
        timings[timings.len() / 2].as_secs_f64() * 1000.0,
        timings[timings.len() - 1].as_secs_f64() * 1000.0,
    );
    assert_eq!(listed, CONVERSATIONS);
    assert!(
        grown < CONVERSATIONS as u64 * BUDGET,
        "more than the budget: {} MiB",
        grown / MIB
    );
    drop(watching);
    computer.served.stop().await;
}
