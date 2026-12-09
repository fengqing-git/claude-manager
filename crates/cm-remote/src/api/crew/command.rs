//! A command that runs on the computer, as a phone shows it: whatever a reader would not see is
//! named where it stands, so that nothing is approved, or taken for what it is not, unread. The
//! same marks as the computer's own approval card (`task/commandText.ts`).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::api::limits::MAX_CREW_COMMAND_CHARS;
use crate::redact::Length;

/// A command, verbatim but for its hidden characters, each written `⟨U+XXXX⟩`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewCommandText {
    #[serde(default)]
    pub text: String,
    /// It was longer than [`MAX_CREW_COMMAND_CHARS`]: `text` is its start, and a phone
    /// approves none of it (「指令太長，要在電腦上看完再核准」).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_cut: bool,
    /// It holds characters a reader would not see, which `text` names.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_hidden: bool,
}

impl CrewCommandText {
    /// `command` as a phone is shown it: its first [`MAX_CREW_COMMAND_CHARS`] characters, each
    /// hidden one marked.
    pub fn of(command: &str) -> Self {
        let is_cut = command.chars().nth(MAX_CREW_COMMAND_CHARS).is_some();
        let kept: String = command.chars().take(MAX_CREW_COMMAND_CHARS).collect();
        let text = mark_hidden(&kept);
        let has_hidden = text != kept;
        Self {
            text,
            is_cut,
            has_hidden,
        }
    }

    /// Whether a phone may approve it: all of it is shown.
    pub fn is_whole(&self) -> bool {
        !self.is_cut
    }
}

impl fmt::Debug for CrewCommandText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CrewCommandText")
            .field("text", &Length(self.text.len()))
            .field("is_cut", &self.is_cut)
            .field("has_hidden", &self.has_hidden)
            .finish()
    }
}

/// `command` with every character a reader would not see written as its code point,
/// `⟨U+200B⟩`: every space but the plain one, line breaks but `\n`, tabs but `\t`, controls,
/// format characters, private use, the default-ignorable ones and blank letters. An emoji's own
/// presentation selector is let through. Unassigned code points are left as they are: they show
/// as a box.
pub fn mark_hidden(command: &str) -> String {
    let mut marked = String::with_capacity(command.len());
    let mut previous: Option<char> = None;
    for character in command.chars() {
        if is_hidden(character, previous) {
            marked.push_str(&format!("⟨U+{:04X}⟩", u32::from(character)));
        } else {
            marked.push(character);
        }
        previous = Some(character);
    }
    marked
}

fn is_hidden(character: char, previous: Option<char>) -> bool {
    if matches!(character, '\n' | '\t' | ' ') {
        return false;
    }
    if character == '\u{FE0F}' {
        return !previous.is_some_and(is_pictographic);
    }
    character.is_whitespace()
        || character.is_control()
        || is_format(character)
        || is_private_use(character)
        || is_default_ignorable(character)
        || matches!(
            character,
            '\u{2800}' | '\u{3164}' | '\u{FFA0}' | '\u{115F}' | '\u{1160}'
        )
}

/// Unicode's `Cf`.
fn is_format(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

/// Unicode's `Co`.
fn is_private_use(character: char) -> bool {
    matches!(
        character,
        '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{FFFFD}' | '\u{100000}'..='\u{10FFFD}'
    )
}

/// What Unicode's `Default_Ignorable_Code_Point` adds to the above: variation selectors,
/// Mongolian free variation selectors, and the reserved ranges that render as nothing.
fn is_default_ignorable(character: char) -> bool {
    matches!(
        character,
        '\u{034F}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{2065}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Near enough to `Extended_Pictographic` for a presentation selector to follow: the symbols and
/// emoji blocks it covers.
fn is_pictographic(character: char) -> bool {
    matches!(
        character,
        '\u{00A9}'
            | '\u{00AE}'
            | '\u{203C}'
            | '\u{2049}'
            | '\u{2122}'
            | '\u{2139}'
            | '\u{2194}'..='\u{2199}'
            | '\u{21A9}'..='\u{21AA}'
            | '\u{231A}'..='\u{23FF}'
            | '\u{24C2}'
            | '\u{25AA}'..='\u{27BF}'
            | '\u{2934}'..='\u{2935}'
            | '\u{2B05}'..='\u{2B55}'
            | '\u{3030}'
            | '\u{303D}'
            | '\u{3297}'
            | '\u{3299}'
            | '\u{1F000}'..='\u{1FAFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_as_written_when_everything_in_it_is_seen() {
        let command = "pnpm run deploy -- --site \"登入 ☕\u{fe0f}\"\n\tgit status";
        assert_eq!(mark_hidden(command), command);
        let shown = CrewCommandText::of(command);
        assert!(!shown.has_hidden && !shown.is_cut && shown.is_whole());
    }

    #[test]
    fn names_what_would_not_be_seen_where_it_stands() {
        assert_eq!(
            mark_hidden("rm\u{a0}-rf\u{200b} /tmp/x"),
            "rm⟨U+00A0⟩-rf⟨U+200B⟩ /tmp/x"
        );
        assert_eq!(
            mark_hidden("echo ok\r\u{1b}[2K\u{202e}gnp.exe"),
            "echo ok⟨U+000D⟩⟨U+001B⟩[2K⟨U+202E⟩gnp.exe"
        );
        assert_eq!(
            mark_hidden("a\u{fe0f}\u{2800}\u{3000}b"),
            "a⟨U+FE0F⟩⟨U+2800⟩⟨U+3000⟩b"
        );
        assert_eq!(mark_hidden("x\u{e0041}\u{e000}"), "x⟨U+E0041⟩⟨U+E000⟩");
        assert!(CrewCommandText::of("a\u{200d}b").has_hidden);
    }

    #[test]
    fn a_command_too_long_to_read_whole_is_cut_and_not_approved_here() {
        let long = "x".repeat(MAX_CREW_COMMAND_CHARS + 1);
        let shown = CrewCommandText::of(&long);
        assert!(shown.is_cut && !shown.is_whole());
        assert_eq!(shown.text.chars().count(), MAX_CREW_COMMAND_CHARS);
        let exact = CrewCommandText::of(&"登".repeat(MAX_CREW_COMMAND_CHARS));
        assert!(exact.is_whole());
        assert!(!format!("{exact:?}").contains('登'));
    }
}
