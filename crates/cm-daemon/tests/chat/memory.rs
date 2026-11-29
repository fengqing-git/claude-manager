//! Thirty-two conversations filled to what memory keeps of each (2,000 items, 4,096 events,
//! 8 MiB of full texts, a full queue), measured as this process's footprint; and one nobody
//! watches that holds more than 24 MiB told to drop its full texts. Run alone, for the figures:
//! `cargo test -p cm-daemon --features fake --test chat memory -- --nocapture`.

use std::time::Duration;

use cm_client::ChatWatchItem;
use cm_daemon::testing::ScriptedConversation;
use cm_proto::ViewerPlace;
use cm_proto::chat::ChatCommandResult;
use serde_json::json;
use tempfile::TempDir;

use crate::common::fast_timing;
use crate::support::{
    Chats, Started, TICK, alone, eventually, launch, next, text, turn_end, turn_start, user,
};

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

/// Turns enough for more items than are kept, and four replies of the longest full text.
fn fill(script: &ScriptedConversation, index: usize) {
    let seed = index as u64 * 1_000_003;
    let turns: Vec<_> = (0..TURNS)
        .flat_map(|turn| {
            let name = format!("t{turn}");
            [
                user(&format!("message {turn} {}", words(seed + turn as u64, 40))),
                turn_start(&name),
                text(&name, &format!("{name}-b"), &words(seed ^ turn as u64, 200)),
                turn_end(&name),
            ]
        })
        .collect();
    script.lines(turns);
    let mut long = vec![turn_start("long")];
    for block in 0..4 {
        for part in 0..4 {
            let chunk = words(seed + 7 * block + part, 512 * 1024);
            long.push(text("long", &format!("long-{block}"), &chunk));
        }
    }
    script.lines(long);
}

async fn queue_up(chats: &Chats, started: &Started) {
    for entry in 0..20 {
        let send = json!({"kind": "send", "text": format!("later {entry}")});
        let queued = chats
            .command(&started.chat, &format!("q{entry}"), send, None)
            .await
            .unwrap();
        assert!(
            matches!(queued, ChatCommandResult::Queued { .. }),
            "{queued:?}"
        );
    }
}

#[tokio::test]
async fn thirty_two_full_conversations_and_dropping_full_texts_nobody_reads() {
    let _alone = alone().await;
    let daemon = launch(TempDir::new().unwrap(), fast_timing()).await;
    let chats = Chats::on(daemon).await;
    let first = chats.start_chat().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let before = footprint();
    let mut started = vec![first];
    for _ in 1..CONVERSATIONS {
        started.push(chats.start_chat().await);
    }
    let at = std::time::Instant::now();
    for (index, conversation) in started.iter().enumerate() {
        fill(&conversation.script, index);
        queue_up(&chats, conversation).await;
    }
    let filled_in = at.elapsed();
    tokio::time::sleep(TICK * 5).await;
    let after = footprint();
    let grown = after.saturating_sub(before);
    let estimated: usize = started.iter().map(|one| one.script.approx_bytes()).sum();
    eprintln!(
        "chat memory: {CONVERSATIONS} full conversations grew the footprint by {} MiB ({} MiB each; \
         {} MiB before, {} MiB after); the runners' estimate {} MiB; filled in {:.1} s",
        grown / MIB,
        grown / MIB / CONVERSATIONS as u64,
        before / MIB,
        after / MIB,
        estimated as u64 / MIB,
        filled_in.as_secs_f64(),
    );
    assert!(
        grown < CONVERSATIONS as u64 * 24 * MIB,
        "more than 24 MiB a conversation: {} MiB",
        grown / MIB
    );
    let seen = started[0].chat.clone();
    let mut watch = chats.watch(&seen, "main", ViewerPlace::Tab).await;
    assert!(matches!(next(&mut watch).await, ChatWatchItem::Opened(_)));

    // Past 24 MiB: the one nobody watches drops its full texts, the watched one keeps them.
    for one in &started[..2] {
        one.script.set_bytes(25 * MIB as usize);
    }
    eventually(|| async { started[1].script.sheds() > 0 }).await;
    assert_eq!(started[0].script.sheds(), 0, "watched");
    assert!(started[2..].iter().all(|one| one.script.sheds() == 0));
    drop(watch);
    chats.stop().await;
}
