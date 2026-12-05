//! The last lines of a command's output, plain enough to show.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use cm_proto::MAX_CREW_JOB_TAIL_BYTES;

const MAX_LINES: usize = 20;
const MAX_LINE_CHARS: usize = 300;
/// How much of a log's end is read.
const READ_BYTES: u64 = 16 * 1024;

/// The end of a detached command's log; empty when it cannot be read.
pub(super) fn of_log(path: &Path) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = cm_platform::open_without_links(path)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(READ_BYTES)))?;
        let mut bytes = Vec::new();
        file.take(READ_BYTES).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map_or_else(
        |_| String::new(),
        |bytes| last_lines(&String::from_utf8_lossy(&bytes)),
    )
}

pub(super) fn last_lines(raw: &str) -> String {
    let plain = without_escapes(raw);
    let mut lines: Vec<String> = plain.split('\n').map(visible).collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let mut kept = Vec::new();
    let mut bytes = 0;
    for line in lines.iter().rev().take(MAX_LINES) {
        bytes += line.len() + 1;
        if bytes > MAX_CREW_JOB_TAIL_BYTES {
            break;
        }
        kept.push(line.as_str());
    }
    kept.reverse();
    kept.join("\n")
}

/// What a terminal would show of one line: what follows its last carriage return.
fn visible(line: &str) -> String {
    let shown = line
        .rsplit('\r')
        .find(|part| !part.is_empty())
        .unwrap_or_default();
    let mut characters = shown
        .chars()
        .filter(|character| *character == '\t' || !character.is_control());
    let mut text: String = characters.by_ref().take(MAX_LINE_CHARS).collect();
    if characters.next().is_some() {
        text.push('…');
    }
    text
}

/// Without terminal escape sequences (colours, cursor movement, titles).
fn without_escapes(raw: &str) -> String {
    let mut plain = String::with_capacity(raw.len());
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            plain.push(character);
            continue;
        }
        match characters.next() {
            Some('[') => {
                characters.find(|next| ('\u{40}'..='\u{7e}').contains(next));
            }
            Some(']') => {
                if characters.find(|next| matches!(next, '\u{7}' | '\u{1b}')) == Some('\u{1b}') {
                    characters.next();
                }
            }
            Some('(' | ')') => {
                characters.next();
            }
            _ => {}
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_what_a_terminal_would_of_the_last_lines() {
        assert_eq!(
            last_lines("\u{1b}[32mok\u{1b}[0m\r\n10%\r55%\r100%\n\u{1b}]0;title\u{7}done\n\n"),
            "ok\n100%\ndone"
        );
        let many: String = (1..=30).map(|line| format!("line {line}\n")).collect();
        let kept = last_lines(&many);
        assert!(
            kept.starts_with("line 11\n") && kept.ends_with("line 30"),
            "{kept}"
        );
        let long = last_lines(&"x".repeat(1_000));
        assert_eq!(long.chars().count(), MAX_LINE_CHARS + 1);
        let wide = format!("{}\n", "é".repeat(300)).repeat(20);
        assert!(last_lines(&wide).len() <= MAX_CREW_JOB_TAIL_BYTES);
        assert_eq!(last_lines(""), "");
    }
}
