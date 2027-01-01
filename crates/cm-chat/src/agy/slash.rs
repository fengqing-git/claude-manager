//! Words `agy` takes as orders of its own rather than as something said to the model. Some of them
//! work wherever they stand, in a log that was pasted too, and `/goal` has the model called on
//! until it calls the work done. Only what the person begins a message with is meant so: before any
//! other goes a character that nobody sees.

use cm_chat_proto::desktop::DesktopSlashCommand;
use cm_chat_proto::limits::{MAX_OTHER_CHARS, cut_chars};
use serde_json::Value;

use super::plan::behind_plan;
use super::wire::{list, text};
use crate::conversation::typing::is_command;

const GOAL: &str = "/goal";
/// A name behind it is no command. `agy` takes it out before the model reads the words, and leaves
/// it in the conversation's past.
const GUARD: char = '\u{200b}';
const MAX_COMMANDS: usize = 200;

/// A message that begins a turn of its own.
pub(crate) fn needs_own_turn(words: &str) -> bool {
    is_command(words)
}

/// It has the model called on again and again in one turn.
pub(crate) fn is_goal(words: &str) -> bool {
    words.split_whitespace().next() == Some(GOAL)
}

/// Whether `word`, with nothing white in it, is a command, or was one before it was guarded.
fn is_name(word: &str) -> bool {
    is_command(word.trim_start_matches(GUARD))
}

/// `words` as `agy` is given them: none of them is a command but the first, and that only where
/// `may_command`.
pub(crate) fn guarded(words: &str, may_command: bool) -> String {
    let mut told = String::with_capacity(words.len());
    let mut is_first = true;
    // Each with the one white character behind it.
    for piece in words.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        let is_meant = is_first && may_command && word.starts_with('/');
        if is_name(word) && !is_meant {
            told.push(GUARD);
        }
        told.push_str(piece);
        is_first &= word.is_empty();
    }
    told
}

/// What [`guarded`] made `told` of.
pub(crate) fn unguarded(told: &str) -> String {
    let pieces = told.split_inclusive(char::is_whitespace);
    let words = pieces.map(|piece| match piece.strip_prefix(GUARD) {
        Some(rest) if is_name(rest.trim_end()) => rest,
        _ => piece,
    });
    words.collect()
}

/// A message of the conversation's past as whoever sent it knows it, without what was put into it on
/// its way to the model.
pub fn as_sent(told: &str) -> String {
    let words = unguarded(told);
    let rest = behind_plan(&words).filter(|rest| !rest.is_empty());
    rest.map(str::to_owned).unwrap_or(words)
}

/// Whether `before` and `next` are pieces of one message in a conversation's past: a command, and
/// what stands on either side of it, are told apart there.
pub(crate) fn is_cut_after(before: &str, next: &str) -> bool {
    let last = before.rsplit(char::is_whitespace).next();
    let is_behind = last.is_some_and(is_command) && next.starts_with(char::is_whitespace);
    let is_bare = is_command(next) && !next.contains(char::is_whitespace);
    is_behind || (is_bare && before.ends_with(char::is_whitespace))
}

/// What a message can begin with, for the menu: whatever `agy` lists, in its order. Which of them
/// are skills it does not say.
pub(crate) fn offered(told: &Value) -> Vec<DesktopSlashCommand> {
    let command = |entry: &Value| {
        let name = text(entry, "name").filter(|name| !name.contains(char::is_whitespace))?;
        let words = text(entry, "description").unwrap_or_default();
        let words: Vec<&str> = words.split_whitespace().collect();
        is_command(&format!("/{name}")).then(|| DesktopSlashCommand {
            name: name.to_owned(),
            description: cut_chars(&words.join(" "), MAX_OTHER_CHARS).to_owned(),
            is_skill: false,
        })
    };
    let listed = list(told, "availableCommands").iter();
    listed.filter_map(command).take(MAX_COMMANDS).collect()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn only_what_the_person_begins_with_is_a_command() {
        for (words, told) in [
            ("/goal make it green", "/goal make it green"),
            ("  /goal it", "  /goal it"),
            ("/goal a\n/goal b", "/goal a\n\u{200b}/goal b"),
            ("see /goal", "see \u{200b}/goal"),
            ("see\u{3000}/plan\tnow", "see\u{3000}\u{200b}/plan\tnow"),
            ("```\n/goal\n```", "```\n\u{200b}/goal\n```"),
            ("in /tmp and /etc/hosts", "in \u{200b}/tmp and /etc/hosts"),
            ("a/goal (/goal) /", "a/goal (/goal) /"),
            ("看/goal", "看/goal"),
            ("", ""),
        ] {
            assert_eq!(guarded(words, true), told, "{words}");
        }
        assert_eq!(
            guarded("/goal a /goal", false),
            "\u{200b}/goal a \u{200b}/goal"
        );
    }

    /// Whatever was said, also with the character in it already.
    #[test]
    fn what_was_said_is_known_again() {
        let parts = ["/goal", "\u{200b}", " ", "\n", "a", "/", "/tmp/x", "\u{a0}"];
        let count = parts.len();
        for number in 0..count.pow(5) {
            let part = |place| parts[number / count.pow(place) % count];
            let words: String = (0..5).map(part).collect();
            for may_command in [true, false] {
                let told = guarded(&words, may_command);
                assert_eq!(unguarded(&told), words);
                let mut taken = told.split_whitespace().map(|word| word == GOAL);
                let first = taken.next() == Some(true);
                assert!(!first || (may_command && is_goal(&words)), "{words:?}");
                assert!(taken.all(|is_taken| !is_taken), "{words:?}");
            }
        }
    }

    #[test]
    fn a_message_is_told_as_it_was_sent() {
        for (told, sent) in [
            ("/plan Fix the page", "Fix the page"),
            ("/plan \u{200b}/tmp is full", "/tmp is full"),
            ("see \u{200b}/goal", "see /goal"),
            ("/plan", "/plan"),
            ("/planet earth", "/planet earth"),
            ("", ""),
        ] {
            assert_eq!(as_sent(told), sent, "{told}");
        }
    }

    #[test]
    fn the_pieces_of_a_message_are_put_together() {
        for (before, next) in [
            ("/plan", " now"),
            ("see ", "/plan"),
            ("see /plan", "\nnow"),
            ("one\n", "/goal"),
        ] {
            assert!(is_cut_after(before, next), "{before:?} {next:?}");
        }
        for (before, next) in [
            ("/plan", "Now."),
            ("/plan it", " now"),
            ("see", "/plan"),
            ("see ", "/plan it"),
            ("One.", "Two."),
        ] {
            assert!(!is_cut_after(before, next), "{before:?} {next:?}");
        }
    }

    #[test]
    fn the_menu_lists_what_agy_does() {
        let told = json!({ "availableCommands": [
            { "name": "goal", "description": "Run until\nit is done." },
            { "name": "tidy" },
            { "name": "" },
            { "name": "two words" },
            { "description": "nameless" },
            7,
        ] });
        let listed = offered(&told);
        let listed: Vec<_> = listed
            .iter()
            .map(|one| (one.name.as_str(), one.description.as_str()))
            .collect();
        let expected = [("goal", "Run until it is done."), ("tidy", "")];
        assert_eq!(listed, expected);
        assert_eq!(offered(&Value::Null), []);
    }
}
