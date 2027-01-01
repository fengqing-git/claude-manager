//! What somebody said in a terminal, of which this app kept nothing: `agy`'s own record says when
//! that was, and what is kept of it from then on names it as before.

use cm_chat::agy::AgySaid;
use cm_chat::agy::past::{AgyPast, AgyPastRead, AgyPastReader, AgyTimes};
use cm_chat_proto::{ItemBody, Timestamp, TurnEndReason};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const QUOTA: &str = "⚠ agent executor error: Error 429, Message: You exceeded your current quota, \
                     Status: RESOURCE_EXHAUSTED";

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + second).expect("a time")
}

fn asked(words: &str) -> Value {
    json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": words } })
}

fn answered(step: u64, words: &str) -> Value {
    json!({
        "sessionUpdate": "agent_message_chunk",
        "messageId": format!("step-{step}"),
        "content": { "type": "text", "text": words },
    })
}

/// Each step a minute after the one before; the person's are the ones named.
fn times(steps: u64, persons: &[u64]) -> AgyTimes {
    let mut times = AgyTimes::default();
    for step in 0..steps {
        let second = i64::try_from(step).expect("few") * 60;
        times.note(step, at(second), persons.contains(&step));
    }
    times
}

fn read(told: &[Value], said: &[AgySaid], times: AgyTimes) -> AgyPastRead {
    let mut reader = AgyPastReader::new(&[]);
    for update in told {
        reader.take(&json!({ "update": update }));
    }
    reader.finish(said, times)
}

/// Every row's name and time.
fn rows(past: &AgyPast) -> Vec<(String, Timestamp)> {
    let items = past.turns.iter().flat_map(|turn| &turn.items);
    items.map(|item| (item.id.clone(), item.at)).collect()
}

fn in_a_terminal() -> Vec<Value> {
    vec![
        asked("First."),
        answered(1, "One."),
        asked("Second."),
        answered(3, "I look."),
        answered(5, "Two."),
        asked("Third."),
        answered(7, QUOTA),
        asked("No answer."),
    ]
}

#[test]
fn a_terminals_messages_have_their_own_times() {
    let first = read(&in_a_terminal(), &[], times(9, &[0, 2, 6, 8]));
    let shown = rows(&first.past);
    let of = |name: &str| {
        let found = shown.iter().find(|(id, _)| id == name);
        found.unwrap_or_else(|| panic!("{name}: {shown:?}")).1
    };
    assert_eq!((of("asked-0"), of("text-step-1")), (at(0), at(60)));
    assert_eq!((of("asked-2"), of("text-step-5")), (at(120), at(300)));
    assert_eq!(of("asked-7"), at(480));
    assert!(shown.iter().all(|(_, at)| *at > Timestamp::UNIX_EPOCH));
    assert_eq!(first.said.len(), 4);
    assert!(first.said.iter().all(|said| said.turn.is_some()));
    let ends = first.past.turns.iter().filter_map(|turn| turn.items.last());
    let ends: Vec<_> = ends
        .map(|item| match &item.body {
            ItemBody::TurnEnd {
                reason,
                duration_ms,
                ..
            } => (*reason, *duration_ms),
            body => panic!("{body:?}"),
        })
        .collect();
    assert_eq!(
        ends,
        [
            (TurnEndReason::Unknown, Some(60_000)),
            (TurnEndReason::Unknown, Some(180_000)),
            (TurnEndReason::Error, Some(60_000)),
            (TurnEndReason::Unknown, Some(0)),
        ]
    );
}

/// Read, kept, and read again: by whoever asks `agy` for all of it, and by an engine, which has no
/// times but those that were kept.
#[test]
fn what_was_kept_of_them_names_them_the_same() {
    let steps = || times(9, &[0, 2, 6, 8]);
    let first = read(&in_a_terminal(), &[], steps());
    let again = read(&in_a_terminal(), &first.said, steps());
    assert_eq!(again, first);
    let by_an_engine = read(&in_a_terminal(), &first.said, AgyTimes::default());
    assert_eq!(by_an_engine.said, first.said);
    let ids = |past: &AgyPast| -> Vec<String> { rows(past).into_iter().map(|row| row.0).collect() };
    assert_eq!(ids(&by_an_engine.past), ids(&first.past));
    let ends = |past: &AgyPast| -> Vec<_> {
        let turns = past.turns.iter();
        turns
            .filter_map(|turn| turn.items.last().cloned())
            .collect()
    };
    assert_eq!(ends(&by_an_engine.past), ends(&first.past));

    // More was said there since.
    let mut more = in_a_terminal();
    more.extend([asked("First."), answered(10, "Once more.")]);
    let more = read(&more, &first.said, times(11, &[0, 2, 6, 8, 9]));
    let before = rows(&first.past);
    assert_eq!(rows(&more.past)[..before.len()], before[..]);
    assert_eq!((more.said.len(), &more.said[..4]), (5, &first.said[..]));
    assert_eq!(more.said[4].at, at(540));
}

/// The app's own messages keep the time they were sent at, wherever the others stand.
#[test]
fn those_of_the_app_stay_as_they_were() {
    let all = read(&in_a_terminal(), &[], times(9, &[0, 2, 6, 8]));
    // The second one was the app's, a second before Linux wrote it down.
    let mut own = all.said[1].clone();
    (own.id, own.at) = ("m-app".to_owned(), at(119));
    let kept = [own.clone()];
    let read = read(&in_a_terminal(), &kept, times(9, &[0, 2, 6, 8]));
    let ids: Vec<&str> = read.said.iter().map(|said| said.id.as_str()).collect();
    assert_eq!(ids, ["asked-0", "m-app", "asked-5", "asked-7"]);
    assert_eq!(read.said[1], own);
    assert_eq!(rows(&read.past)[3], ("m-app".to_owned(), at(119)));
    // Where nobody read the times nothing is made up, and nothing kept of it.
    let untimed = self::read(&in_a_terminal(), &kept, AgyTimes::default());
    assert_eq!(untimed.said, kept);
}

/// The same words twice, and somebody took the first of them back since.
#[test]
fn the_same_words_are_the_ones_said_at_the_same_place() {
    let twice = [
        asked("Go on."),
        answered(1, "One."),
        asked("Go on."),
        answered(3, "Two."),
        asked("Go on."),
        answered(5, "Three."),
    ];
    let first = read(&twice, &[], times(6, &[0, 2, 4]));
    let after: Vec<_> = first
        .said
        .iter()
        .map(|said| said.after.as_deref())
        .collect();
    assert_eq!(after, [None, Some("step-1"), Some("step-3")]);
    // What is kept lacks the one in the middle.
    let kept = [first.said[0].clone(), first.said[2].clone()];
    let again = read(&twice, &kept, times(6, &[0, 2, 4]));
    assert_eq!(again, first);
}
