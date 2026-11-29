//! How Claude Code ran a conversation, by the `entrypoint` each of its records carries:
//! `sdk-…` when it ran headless (`claude -p`, the Agent SDK), anything else (`cli`,
//! `claude-desktop`, an editor's) when a person had it open. The guest's `history.py` and the
//! Linux list helper decide the same way.

/// What every `entrypoint` seen so far says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Launch {
    /// None seen: older Claude Code wrote none.
    #[default]
    Unknown,
    /// Only `sdk-…` ones.
    Headless,
    /// At least one other: taken up interactively, for good.
    Interactive,
}

const KEY: &str = "\"entrypoint\"";
const MAX_ENTRYPOINT: usize = 64;

impl Launch {
    /// Takes in one record's `entrypoint`.
    pub fn see(&mut self, entrypoint: &str) {
        *self = match self {
            Self::Interactive => Self::Interactive,
            _ if entrypoint.starts_with("sdk-") => Self::Headless,
            _ => Self::Interactive,
        };
    }

    /// Takes in the `entrypoint` of every record in `text`, a run of records, found by the key
    /// alone without reading the records. A quote inside a string comes escaped (`\"`), so
    /// nothing in a message can pass for the key.
    pub fn read(&mut self, text: &str) {
        for (at, _) in text.match_indices(KEY) {
            if *self == Self::Interactive {
                return;
            }
            if let Some(entrypoint) = value_after(&text[at + KEY.len()..]) {
                self.see(entrypoint);
            }
        }
    }
}

/// The value of the key `rest` follows: a short plain name in quotes after `:`, with any
/// whitespace between.
fn value_after(rest: &str) -> Option<&str> {
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c');
    let value = rest
        .trim_start_matches(is_space)
        .strip_prefix(':')?
        .trim_start_matches(is_space)
        .strip_prefix('"')?;
    let is_name = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-');
    let len = value
        .bytes()
        .take_while(is_name)
        .take(MAX_ENTRYPOINT + 1)
        .count();
    ((1..=MAX_ENTRYPOINT).contains(&len) && value.as_bytes().get(len) == Some(&b'"'))
        .then(|| &value[..len])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(text: &str) -> Launch {
        let mut launch = Launch::default();
        launch.read(text);
        launch
    }

    fn records(entrypoints: &[&str]) -> String {
        entrypoints
            .iter()
            .map(|entrypoint| {
                let record = json!({"type": "user", "entrypoint": entrypoint, "message": {}});
                format!("{record}\n")
            })
            .collect()
    }

    #[test]
    fn only_sdk_entrypoints_make_it_headless() {
        assert_eq!(read(&records(&["sdk-cli", "sdk-ts"])), Launch::Headless);
        assert_eq!(read(&records(&["cli"])), Launch::Interactive);
        assert_eq!(read(&records(&["claude-desktop"])), Launch::Interactive);
        assert_eq!(read(&records(&["sdk-cli", "cli"])), Launch::Interactive);
        assert_eq!(read(&records(&["cli", "sdk-cli"])), Launch::Interactive);
        assert_eq!(read(r#"{"type":"user","message":{}}"#), Launch::Unknown);
    }

    #[test]
    fn interactive_is_for_good() {
        let mut launch = Launch::default();
        launch.see("sdk-py");
        assert_eq!(launch, Launch::Headless);
        launch.see("claude-vscode");
        launch.see("sdk-cli");
        assert_eq!(launch, Launch::Interactive);
    }

    #[test]
    fn the_key_is_found_with_whitespace_around_its_colon() {
        assert_eq!(read("{\"entrypoint\" :\t \"sdk-cli\"}\n"), Launch::Headless);
        assert_eq!(read("{\"entrypoint\": \"cli\"}"), Launch::Interactive);
    }

    #[test]
    fn words_in_a_message_are_no_entrypoint() {
        let message = json!({
            "type": "user",
            "entrypoint": "sdk-cli",
            "message": {"content": "{\"entrypoint\":\"cli\"} and \"entrypoint\": \"cli\""}
        });
        assert!(message.to_string().contains(r#"\"entrypoint\":\"cli\""#));
        assert_eq!(read(&format!("{message}\n")), Launch::Headless);
    }

    #[test]
    fn only_a_whole_short_name_counts() {
        // Cut while it was written: read again once whole.
        assert_eq!(read("{\"entrypoint\":\"cl"), Launch::Unknown);
        assert_eq!(read("{\"entrypoint\":\"\"}"), Launch::Unknown);
        assert_eq!(read("{\"entrypoint\":null}"), Launch::Unknown);
        assert_eq!(read("{\"entrypoint\":\"c\\u006ci\"}"), Launch::Unknown);
        let long = format!("{{\"entrypoint\":\"{}\"}}", "x".repeat(MAX_ENTRYPOINT + 1));
        assert_eq!(read(&long), Launch::Unknown);
        let longest = format!("{{\"entrypoint\":\"{}\"}}", "x".repeat(MAX_ENTRYPOINT));
        assert_eq!(read(&longest), Launch::Interactive);
    }
}
