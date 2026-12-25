//! Made-up days with a Claude Code that stands still, a plugin that is deaf, Enters that do nothing
//! and somebody at the terminal: whatever comes together, each message is read, and once. Only
//! where the plugin was away for longer than anyone waits for it may one be read twice. Where it
//! is gone for good nobody can tell what was read: what was on its way then may go twice, and
//! nothing after it.

mod support;

#[path = "conversation_random_box/day.rs"]
mod day;

use cm_chat::conversation::PersonMessages;
use day::Day;

const DAYS: u64 = 1000;
/// The plugin is waited for as long as this, and a little more.
const AWAY_MS: i64 = 25_000;

fn wrongs(day: &Day) -> Vec<String> {
    let mut wrongs = day.wrongs.clone();
    let mut twice_from = None;
    let mut told = day.told.clone();
    told.extend(day.not_started());
    let queue = day.harness.viewer().queue;
    for (words, is_persons) in &day.sent {
        if day.has_broken && !is_persons {
            // The daemon has its own way to know what became of them.
            continue;
        }
        let copies = day.copies(words);
        let is_known = told.iter().any(|told| told.contains(words))
            || queue.iter().any(|entry| entry.text.contains(words));
        let is_refused = day.refused.iter().any(|refused| refused.contains(words));
        let is_right = match copies {
            0 if is_refused => day.has_died() || day.was_mute() || is_known || !is_persons,
            0 => day.has_died() || (day.person == PersonMessages::AfterTurn && is_known),
            1 => true,
            _ if day.away_ms() > AWAY_MS => true,
            2 if day.has_died() => {
                let first = day.first_copy(words);
                *twice_from.get_or_insert(first) == first
            }
            _ => false,
        };
        if !is_right {
            wrongs.push(format!("{copies} copies of {words:?}"));
        }
    }
    wrongs
}

fn live(person: PersonMessages) {
    let mut bad = Vec::new();
    for seed in 0..DAYS {
        let mut day = Day::new(seed, person);
        day.pass();
        let wrongs = wrongs(&day);
        if !wrongs.is_empty() {
            bad.push((day.story.len(), seed, wrongs, day.story));
        }
    }
    bad.sort();
    let all: Vec<_> = bad
        .iter()
        .map(|(_, seed, wrongs, _)| format!("{seed}: {wrongs:?}"))
        .take(60)
        .collect();
    let stories: Vec<_> = bad
        .iter()
        .map(|(_, seed, wrongs, story)| format!("{seed} {wrongs:?}\n{}", story.join("\n")))
        .take(12)
        .collect();
    assert!(
        bad.is_empty(),
        "{} of {DAYS} days:\n{}\n\n{}",
        bad.len(),
        all.join("\n"),
        stories.join("\n\n")
    );
}

#[test]
fn in_a_conversation_of_the_persons() {
    live(PersonMessages::AfterTurn);
}

#[test]
fn in_a_members_conversation() {
    live(PersonMessages::NextStep);
}

#[test]
fn in_a_leads_conversation() {
    live(PersonMessages::AtOnce);
}
