//! Which records of a transcript a person wrote, by the rules of the guest's `history.py`
//! (`person_prompt`): not Claude Code's own notes, sidechains, summaries, peers' messages or tool
//! results, and not the text it puts in for slash commands, shell input or an interruption.

use serde_json::Value;

const HIDDEN_FLAGS: [&str; 4] = [
    "isMeta",
    "isSidechain",
    "isCompactSummary",
    "isVisibleInTranscriptOnly",
];
const HIDDEN_ORIGINS: [&str; 2] = ["peer", "task-notification"];
/// Tags a message starts with when Claude Code wrote it for a command, shell input or a
/// reminder rather than a person.
const HIDDEN_TAGS: [&str; 11] = [
    "command-name",
    "command-message",
    "command-args",
    "local-command-stdout",
    "local-command-stderr",
    "local-command-caveat",
    "bash-input",
    "bash-stdout",
    "bash-stderr",
    "task-notification",
    "system-reminder",
];
const CAVEAT: &str = "Caveat: The messages below were generated";
const STOPPED: [&str; 2] = [
    "[Request interrupted by user]",
    "[Request interrupted by user for tool use]",
];

/// What a person wrote in this record, without image markers; `None` when no person wrote it.
/// A message of images alone is an empty text.
pub fn person_prompt(record: &Value) -> Option<String> {
    person_message(record).map(|message| message.text)
}

/// A person's message: its words, and the image blocks it carries in order.
pub(crate) struct PersonMessage<'a> {
    pub(crate) text: String,
    pub(crate) images: Vec<&'a Value>,
}

/// [`person_prompt`] with the message's image blocks.
pub(crate) fn person_message(record: &Value) -> Option<PersonMessage<'_>> {
    message_of(sent(record)?)
}

/// What a person wrote while Claude was working, when Claude Code says it was them: it puts that
/// in among the work, in a record of a kind of its own. No conversation opens with one, so
/// [`person_prompt`] leaves it out.
pub(crate) fn put_in_message(record: &Value) -> Option<PersonMessage<'_>> {
    let put_in = record.get("attachment")?;
    let says = |field: &str, word: &str| put_in.get(field).and_then(Value::as_str) == Some(word);
    if !says("type", "queued_command")
        || !says("commandMode", "prompt")
        || is_flagged(record)
        || is_flagged(put_in)
        || !is_persons(put_in)
    {
        return None;
    }
    message_of(written(put_in.get("prompt"))?)
}

fn message_of((text, images): (String, Vec<&Value>)) -> Option<PersonMessage<'_>> {
    if is_hidden(&text) || STOPPED.contains(&text.trim()) {
        return None;
    }
    let text = without_image_marks(&text);
    let text = text.trim();
    (!text.is_empty() || !images.is_empty()).then(|| PersonMessage {
        text: text.to_owned(),
        images,
    })
}

/// The text and image blocks of a `user` record, unless it brings a tool result or Claude Code
/// marks it as its own note, a sidechain, a summary or a peer's message: what a person wrote, or
/// what Claude Code writes down for their command, its output or an interruption.
pub(crate) fn sent(record: &Value) -> Option<(String, Vec<&Value>)> {
    if record.get("type").and_then(Value::as_str) != Some("user")
        || is_flagged(record)
        || is_from_elsewhere(record)
    {
        return None;
    }
    let message = record.get("message").and_then(Value::as_object)?;
    written(message.get("content"))
}

/// Whether Claude Code marks it as its own note, a sidechain or a summary.
fn is_flagged(said: &Value) -> bool {
    HIDDEN_FLAGS
        .iter()
        .any(|flag| said.get(*flag).is_some_and(is_truthy))
}

/// Whether Claude Code says a person wrote it, themselves or through the app.
fn is_persons(said: &Value) -> bool {
    let origin = said.get("origin").and_then(Value::as_object);
    origin.is_some_and(|origin| match origin.get("kind").and_then(Value::as_str) {
        Some("human") => true,
        Some("plugin") => origin.get("asUser") == Some(&Value::Bool(true)),
        _ => false,
    })
}

/// The text and image blocks of a message's content, unless it brings a tool result.
fn written(content: Option<&Value>) -> Option<(String, Vec<&Value>)> {
    let mut texts: Vec<&str> = Vec::new();
    let mut images = Vec::new();
    match content {
        Some(Value::String(text)) => texts.push(text),
        Some(Value::Array(blocks)) => {
            for block in blocks {
                match block.get("type").and_then(Value::as_str) {
                    Some("tool_result") => return None,
                    Some("image") => images.push(block),
                    Some("text") => {
                        if let Some(text) = block.get("text").and_then(Value::as_str) {
                            texts.push(text);
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => return None,
    }
    Some((texts.join("\n"), images))
}

/// Whether another conversation or a background task sent this for Claude to answer.
pub(crate) fn is_from_elsewhere(record: &Value) -> bool {
    record
        .get("origin")
        .and_then(Value::as_object)
        .and_then(|origin| origin.get("kind"))
        .and_then(Value::as_str)
        .is_some_and(|kind| HIDDEN_ORIGINS.contains(&kind))
}

/// Python's truth of a JSON value.
pub(crate) fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// `\s*(?:<(?:tags)[\s>]|Caveat: The messages below were generated)` at the start.
fn is_hidden(text: &str) -> bool {
    let text = text.trim_start();
    if text.starts_with(CAVEAT) {
        return true;
    }
    let Some(tagged) = text.strip_prefix('<') else {
        return false;
    };
    HIDDEN_TAGS.iter().any(|tag| {
        tagged
            .strip_prefix(tag)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|next| next == '>' || next.is_whitespace())
    })
}

/// The text without `\s*\[Image #\d+\]`.
fn without_image_marks(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    let mut kept = String::with_capacity(text.len());
    let mut at = 0;
    while at < characters.len() {
        let mut mark = at;
        while characters.get(mark).is_some_and(|c| c.is_whitespace()) {
            mark += 1;
        }
        if let Some(end) = image_mark(&characters, mark) {
            at = end;
            continue;
        }
        // Every start inside the blanks leads to the same place, so they are kept at once.
        let next = mark.max(at + 1);
        kept.extend(&characters[at..next]);
        at = next;
    }
    kept
}

/// `\[Image #\d+\]` at `at`; where it ends.
fn image_mark(text: &[char], at: usize) -> Option<usize> {
    let prefix = ['[', 'I', 'm', 'a', 'g', 'e', ' ', '#'];
    if !text.get(at..)?.starts_with(&prefix) {
        return None;
    }
    let digits = at + prefix.len();
    let mut end = digits;
    while text.get(end).is_some_and(char::is_ascii_digit) {
        end += 1;
    }
    (end > digits && text.get(end) == Some(&']')).then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn user(content: Value) -> Value {
        json!({"type": "user", "message": {"role": "user", "content": content}})
    }

    fn with(mut record: Value, field: &str, value: Value) -> Value {
        record[field] = value;
        record
    }

    #[test]
    fn keeps_out_what_a_person_never_said() {
        let hidden = [
            with(
                user(json!("<local-command-caveat>Caveat</local-command-caveat>")),
                "isMeta",
                json!(true),
            ),
            user(json!("<command-name>/model</command-name>")),
            user(json!("<local-command-stdout>ok</local-command-stdout>")),
            with(user(json!("summary")), "isCompactSummary", json!(true)),
            with(user(json!("side")), "isSidechain", json!(true)),
            with(user(json!("seen")), "isVisibleInTranscriptOnly", json!(1)),
            with(
                user(json!("from a peer")),
                "origin",
                json!({"kind": "peer"}),
            ),
            with(
                user(json!("done")),
                "origin",
                json!({"kind": "task-notification"}),
            ),
            user(json!(" [Request interrupted by user for tool use] ")),
            user(json!(
                "Caveat: The messages below were generated by the user"
            )),
            user(json!([{"type": "tool_result", "content": "x"}, {"type": "text", "text": "hi"}])),
            user(json!({"not": "content"})),
            json!({"type": "assistant", "message": {"content": "hello"}}),
            user(json!("   ")),
        ];
        for record in hidden {
            assert_eq!(person_prompt(&record), None, "{record}");
        }
        let real = with(
            user(json!("real")),
            "origin",
            json!({"kind": "plugin", "asUser": true}),
        );
        assert_eq!(person_prompt(&real).as_deref(), Some("real"));
        let flagged_off = with(user(json!("still mine")), "isMeta", json!(false));
        assert_eq!(person_prompt(&flagged_off).as_deref(), Some("still mine"));
        assert_eq!(
            person_prompt(&user(json!("<command-names> are tags"))).as_deref(),
            Some("<command-names> are tags")
        );
    }

    #[test]
    fn hears_what_a_person_said_while_claude_worked() {
        let put_in = |prompt: Value| {
            json!({"type": "attachment", "attachment": {"type": "queued_command",
                "commandMode": "prompt", "prompt": prompt, "origin": {"kind": "human"}}})
        };
        let but = |field: &str, value: Value| {
            let mut record = put_in(json!("and the docs"));
            record["attachment"][field] = value;
            record
        };
        let said = |record: &Value| {
            put_in_message(record).map(|message| (message.text, message.images.len()))
        };
        let docs = Some(("and the docs".to_owned(), 0));
        let typed = put_in(json!("and the docs"));
        assert_eq!(said(&typed), docs);
        assert_eq!(person_prompt(&typed), None, "it opens no conversation");
        let through_the_app = json!({"kind": "plugin", "asUser": true});
        assert_eq!(said(&but("origin", through_the_app)), docs);
        let content = json!([
            {"type": "text", "text": "like this [Image #1]"},
            {"type": "image", "source": {"data": "QUJD"}}
        ]);
        assert_eq!(said(&put_in(content)), Some(("like this".to_owned(), 1)));
        for not_theirs in [
            but("origin", json!({"kind": "task-notification"})),
            but("origin", json!({"kind": "peer"})),
            but("origin", json!({"kind": "plugin"})),
            // As an older Claude Code wrote it, without a word on whose it is.
            but("origin", Value::Null),
            but("commandMode", json!("task-notification")),
            but("type", json!("file")),
            but("isMeta", json!(true)),
            but("prompt", json!("<system-reminder>brief</system-reminder>")),
            but("prompt", json!("[Request interrupted by user]")),
            but("prompt", json!("[Image #1]")),
            but("prompt", Value::Null),
            with(put_in(json!("dig")), "isSidechain", json!(true)),
            json!({"type": "attachment"}),
        ] {
            assert_eq!(said(&not_theirs), None, "{not_theirs}");
        }
    }

    #[test]
    fn image_markers_go_and_images_alone_count() {
        let content = json!([
            {"type": "text", "text": "look [Image #1]"},
            {"type": "image", "source": {"data": "QUJD"}}
        ]);
        assert_eq!(person_prompt(&user(content)).as_deref(), Some("look"));
        let only = json!([{"type": "image", "source": {}}]);
        assert_eq!(person_prompt(&user(only)).as_deref(), Some(""));
        assert_eq!(
            person_prompt(&user(json!("a  [Image #2]b [Image #x] c"))).as_deref(),
            Some("ab [Image #x] c")
        );
        assert_eq!(person_prompt(&user(json!("[Image #3]"))), None);
    }
}
