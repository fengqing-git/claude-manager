//! A conversation's automatic title from its first message: the words the person typed, not the
//! wrappers around them, and an attached file's path only as the file's name. The same rules as
//! the app's `promptTitle.ts` and the guest's `history.py` (`prompt_title`), with history.py's
//! bounds, so the list and the chat view agree.
//! Every scan is linear in the first [`MAX_TITLE_SCAN`] characters, which is all that is read.

use crate::tags::{
    closing_tag, is_name_char, leading_block, leading_tag, open_tag, skip_spaces,
    starts_with_ignoring_case, tag_end,
};

/// Characters of a first message a title is looked for in.
pub const MAX_TITLE_SCAN: usize = 16 * 1024;
/// The longest title kept, in characters.
pub const MAX_TITLE: usize = 200;

/// Blocks whose content is never the person's own words.
const WRAPPERS: [&str; 14] = [
    "system-reminder",
    "command-name",
    "command-message",
    "command-args",
    "command-contents",
    "local-command-stdout",
    "local-command-stderr",
    "local-command-caveat",
    "bash-input",
    "bash-stdout",
    "bash-stderr",
    "task-notification",
    "user-prompt-submit-hook",
    "cm-attachment-note",
];
const PASTE: &str = "pasted_content";
/// Its end, which holds the id of its beginning too.
const PASTE_END: &str = "/pasted_content";
/// Where a chat message's attached files are written, below the home folder.
const ATTACHMENTS: &str = "/.cache/cm/attachments";
const MAX_MARKER_REST: usize = 200;

/// What a first message makes a conversation's title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptTitle {
    pub title: Option<String>,
    /// Nothing but pasted text without a line of words: the list says it was pasted.
    pub is_paste_only: bool,
}

/// How Claude Manager begins a plugin's words (the daemon's `plugins/said.rs`).
const PLUGIN_HEAD: &str = "[Message from plugin “";

/// What a plugin said, without the marks around it: `Some(None)` when the marks begin the text
/// but its words are not there whole, `None` for any other text. The marks name nothing.
fn plugin_words(text: &str) -> Option<Option<&str>> {
    let rest = text.strip_prefix(PLUGIN_HEAD)?;
    let words = (|| {
        let after = &rest[rest.find("\n<<<plugin ")? + "\n<<<plugin ".len()..];
        let edge_end = after.find(">>>\n")?;
        let edge = &after[..edge_end];
        let body = &after[edge_end + ">>>\n".len()..];
        let end = format!("\n<<<end {edge}>>>");
        Some(body.find(&end).map_or(body, |at| &body[..at]))
    })();
    Some(words)
}

/// The person's typed words around a paste, else the first line of what was pasted, else the
/// name of the first file attached. A conversation a plugin opened goes by what the plugin said.
pub fn prompt_title(text: &str) -> PromptTitle {
    if let Some(words) = plugin_words(text) {
        return words.map(prompt_title).unwrap_or_default();
    }
    let head: String = text.chars().take(MAX_TITLE_SCAN).collect();
    let head: Vec<char> = head
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .collect();
    let (typed, pasted) = split_pastes(&head);
    let mut file_name = None;
    let title = first_line(&typed, true, &mut file_name)
        .or_else(|| {
            pasted
                .iter()
                .find_map(|paste| first_line(paste, false, &mut file_name))
        })
        .or(file_name);
    PromptTitle {
        is_paste_only: title.is_none() && !pasted.is_empty(),
        title,
    }
}

/// The text with each `<pasted_content>` block as a line break, and what the blocks held. A
/// block never closed runs to the end.
fn split_pastes(text: &[char]) -> (Vec<char>, Vec<Vec<char>>) {
    let (mut typed, mut pasted) = (Vec::with_capacity(text.len()), Vec::new());
    let (mut at, mut copied) = (0, 0);
    while at < text.len() {
        let Some(inside) = open_tag(text, at, PASTE) else {
            at += 1;
            continue;
        };
        let (content_end, end) = (inside..text.len())
            .find_map(|start| Some((start, open_tag(text, start, PASTE_END)?)))
            .unwrap_or((text.len(), text.len()));
        typed.extend_from_slice(&text[copied..at]);
        typed.push('\n');
        pasted.push(text[inside..content_end].to_vec());
        (at, copied) = (end, end);
    }
    typed.extend_from_slice(&text[copied..]);
    (typed, pasted)
}

/// The first line of `text` with words in it, once wrappers, tags and markers are gone. What
/// the person typed also loses a tag-shaped block it opens with; pasted text only its tags. A
/// line listing an attached file is not words: the first such file's name goes into `file_name`.
fn first_line(text: &[char], is_typed: bool, file_name: &mut Option<String>) -> Option<String> {
    let rest = without_markers(&without_wrappers(text));
    let mut at = 0;
    if is_typed {
        while let Some(end) = leading_block(&rest, at) {
            at = end;
        }
    }
    for line in rest[at..].split(|character| *character == '\n') {
        let mut start = 0;
        while let Some(end) = leading_tag(line, start) {
            if end <= start {
                break;
            }
            start = end;
        }
        let line = without_trailing_tags(&line[start..]);
        if is_slash_command(line) {
            continue;
        }
        let kept: String = line.iter().filter(|c| !is_control(**c)).collect();
        let words = kept.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(name) = attached_name(&words) {
            file_name.get_or_insert_with(|| name.chars().take(MAX_TITLE).collect());
        } else if words.chars().any(char::is_alphanumeric) {
            return Some(words.chars().take(MAX_TITLE).collect());
        }
    }
    None
}

/// The name of the file a line `- <home>/.cache/cm/attachments/<32 hex digits>/<name>` lists,
/// as `SENT_FILE` in the app's `attachmentNote.ts` reads it. `words` has single spaces only.
fn attached_name(words: &str) -> Option<&str> {
    let path = words
        .strip_prefix("- /")
        .filter(|path| !path.contains(' '))?;
    let (folder, name) = path.rsplit_once('/')?;
    let (base, id) = folder.rsplit_once('/')?;
    let is_id = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (is_id && base.ends_with(ATTACHMENTS) && !name.is_empty()).then_some(name)
}

/// `text` with each wrapper block, from its tag to its closing tag, as a line break. A wrapper
/// never closed stays as it is, and is not looked for again.
fn without_wrappers(text: &[char]) -> Vec<char> {
    let mut kept = Vec::with_capacity(text.len());
    let (mut at, mut position) = (0, 0);
    let mut is_unclosed = [false; WRAPPERS.len()];
    while position < text.len() {
        let Some((index, end)) = wrapper_open(text, position) else {
            position += 1;
            continue;
        };
        let start = position;
        position = end;
        if start < at || is_unclosed[index] {
            continue;
        }
        match closing_tag(text, end, WRAPPERS[index], true) {
            Some((_, closed)) => {
                kept.extend_from_slice(&text[at..start]);
                kept.push('\n');
                at = closed;
            }
            None => is_unclosed[index] = true,
        }
    }
    kept.extend_from_slice(&text[at..]);
    kept
}

/// `<name\b[^>]{0,500}>` of one of the wrappers at `at`, ignoring case: which one and where the
/// tag ends.
fn wrapper_open(text: &[char], at: usize) -> Option<(usize, usize)> {
    WRAPPERS
        .iter()
        .enumerate()
        .find_map(|(index, name)| open_tag(text, at, name).map(|end| (index, end)))
}

/// `\[(?:Image|Pasted text) #\d+[^\]\n]{0,200}\]`, ignoring case, each as a space.
fn without_markers(text: &[char]) -> Vec<char> {
    let mut kept = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        match marker(text, at) {
            Some(end) => {
                kept.push(' ');
                at = end;
            }
            None => {
                kept.push(text[at]);
                at += 1;
            }
        }
    }
    kept
}

fn marker(text: &[char], at: usize) -> Option<usize> {
    if text.get(at) != Some(&'[') {
        return None;
    }
    let after = ["image", "pasted text"]
        .iter()
        .find(|kind| starts_with_ignoring_case(text, at + 1, kind))
        .map(|kind| at + 1 + kind.len())?;
    if text.get(after) != Some(&' ') || text.get(after + 1) != Some(&'#') {
        return None;
    }
    let digits = after + 2;
    let mut end = digits;
    while text.get(end).is_some_and(char::is_ascii_digit) {
        end += 1;
    }
    if end == digits {
        return None;
    }
    let close = (end..text.len())
        .take(MAX_MARKER_REST + 1)
        .find(|index| matches!(text[*index], ']' | '\n'))?;
    (text[close] == ']').then_some(close + 1)
}

/// `line` without the tags it ends with, read from the end once.
fn without_trailing_tags(line: &[char]) -> &[char] {
    let mut end = line.len();
    loop {
        while end > 0 && line[end - 1].is_whitespace() {
            end -= 1;
        }
        if end == 0 || line[end - 1] != '>' {
            return &line[..end];
        }
        let Some(start) = line[..end].iter().rposition(|c| *c == '<') else {
            return &line[..end];
        };
        if tag_end(&line[..end], start) != Some(end) {
            return &line[..end];
        }
        end = start;
    }
}

/// `\s*/[\w:.-]+(?:\s|$)`: a line that is a slash command.
fn is_slash_command(line: &[char]) -> bool {
    let start = skip_spaces(line, 0);
    if line.get(start) != Some(&'/') {
        return false;
    }
    let end = (start + 1..line.len())
        .find(|index| !is_name_char(line[*index]))
        .unwrap_or(line.len());
    end > start + 1 && line.get(end).is_none_or(|c| c.is_whitespace())
}

/// `[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]`: control characters other than tabs and line breaks.
pub(crate) fn is_control(character: char) -> bool {
    matches!(character, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{7f}')
}

#[cfg(test)]
#[path = "title_tests.rs"]
mod tests;
