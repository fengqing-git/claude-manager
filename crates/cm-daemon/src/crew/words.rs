//! The person's words before they reach a conversation, from the app or a phone, held to what its
//! box takes: line breaks and tabs and no other control character. A word it refuses would stand
//! at the head of the goal's queue for good, before everything said after it.

use cm_chat_proto::is_slash_command;
use cm_proto::ApiError;

use super::directory::validate::invalid;

/// `text` with its line breaks made plain and no byte order mark, which JavaScript trims as a
/// space and Rust does not.
fn unified(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\u{feff}', "")
}

fn is_key(character: char) -> bool {
    character.is_control() && !matches!(character, '\n' | '\t')
}

/// `text` as a conversation takes it; refused with a control character in it.
pub(crate) fn plain(field: &str, text: &str) -> Result<String, ApiError> {
    let text = unified(text);
    if text.chars().any(is_key) {
        return Err(invalid(
            field,
            "control",
            format!("{field} has control characters"),
        ));
    }
    Ok(text)
}

/// Refuses what a goal's conversation would take for a command of Claude Code's: only a
/// conversation that runs takes those. What opens with a path is words.
pub(crate) fn no_command(text: &str) -> Result<(), ApiError> {
    if is_slash_command(text) {
        return Err(ApiError::invalid_request(
            "a slash command goes to the goal's conversation, not to the goal",
        )
        .with_param("reason", "command"));
    }
    Ok(())
}

/// Words kept before they were held to this, as a conversation takes them all the same.
pub(crate) fn takeable(text: &str, has_pictures: bool) -> String {
    let mut text = unified(text);
    text.retain(|character| !is_key(character));
    if is_slash_command(&text) {
        return format!("[Claude Manager] {}", text.trim_start());
    }
    if text.trim().is_empty() && !has_pictures {
        return "[Claude Manager] The message had no words in it.".to_owned();
    }
    text
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn line_breaks_are_plain_and_a_control_character_is_refused_where_it_is() {
        assert_eq!(
            plain("text", "\u{feff}one\r\ntwo\rthree\tx").unwrap(),
            "one\ntwo\nthree\tx"
        );
        for text in ["\u{7}", "a\u{1b}[201~b", "x\u{0}", "\u{85}"] {
            let error = plain("answer", text).unwrap_err();
            assert_eq!(
                (error.param("field"), error.param("reason")),
                (Some("answer"), Some("control")),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_command_is_not_said_to_a_goal() {
        for text in ["/clear", " \n/model opus"] {
            let error = no_command(text).unwrap_err();
            assert_eq!(error.param("reason"), Some("command"), "{text:?}");
        }
        for words in ["fix /login", "/Users/me/app/out.log says why"] {
            assert!(no_command(words).is_ok(), "{words:?}");
        }
        assert!(no_command("").is_ok(), "pictures alone");
    }

    #[test]
    fn what_was_kept_before_goes_in_as_words() {
        assert_eq!(takeable("ring\u{7}\r\nit", false), "ring\nit");
        assert_eq!(takeable("\u{feff}/clear", false), "[Claude Manager] /clear");
        assert_eq!(
            takeable("/srv/site/ is empty", false),
            "/srv/site/ is empty"
        );
        assert!(takeable("\u{1b}", false).contains("no words"));
        assert_eq!(takeable("", true), "");
    }
}
