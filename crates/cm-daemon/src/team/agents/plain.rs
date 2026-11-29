//! A custom agent's plain output: its latest line is the step, and the end of everything it
//! printed is the report once it exits. Only a bounded tail is kept.

use cm_proto::{ExitStatus, TeamJobItem, TeamOutputStream};

use super::super::lines::Lines;
use super::super::live::bound;
use super::super::stream::{self, Said};

/// How much of the end of the output is kept for the report.
const MAX_TAIL: usize = 64 * 1024;
const MAX_STEP_CHARS: usize = 160;

#[derive(Debug, Default)]
pub(in crate::team) struct Reader {
    lines: Lines,
    tail: Vec<u8>,
    /// Every line, for the transcript.
    transcript: Vec<TeamJobItem>,
}

impl Reader {
    /// At most one step per chunk: the last line in it with something to show.
    pub(in crate::team) fn push(&mut self, chunk: &[u8]) -> Vec<Said> {
        self.keep(chunk);
        let mut latest = None;
        let transcript = &mut self.transcript;
        self.lines.push(chunk, |line| {
            let text = String::from_utf8_lossy(line);
            transcript.push(output_line(&text));
            let shown = stream::clean(&without_escapes(&text), MAX_STEP_CHARS);
            if !shown.is_empty() {
                latest = Some(shown);
            }
        });
        latest
            .map(|step| Said::ToolUse {
                step,
                host_job: None,
            })
            .into_iter()
            .collect()
    }

    pub(in crate::team) fn take_items(&mut self) -> Vec<TeamJobItem> {
        std::mem::take(&mut self.transcript)
    }

    /// Its report, once it exited: the end of what it printed; an error unless it exited 0.
    pub(in crate::team) fn end(&mut self, exit: ExitStatus) -> Said {
        let rest = self.lines.take_rest();
        if !rest.is_empty() {
            self.transcript
                .push(output_line(&String::from_utf8_lossy(&rest)));
        }
        let text = without_escapes(&String::from_utf8_lossy(&std::mem::take(&mut self.tail)));
        let text = stream::clean_lines(text.trim(), MAX_TAIL);
        Said::Finished {
            text,
            is_error: exit != ExitStatus::Code(0),
        }
    }

    fn keep(&mut self, chunk: &[u8]) {
        if chunk.len() >= MAX_TAIL {
            self.tail.clear();
            self.tail
                .extend_from_slice(&chunk[chunk.len() - MAX_TAIL..]);
            return;
        }
        let excess = (self.tail.len() + chunk.len()).saturating_sub(MAX_TAIL);
        self.tail.drain(..excess);
        self.tail.extend_from_slice(chunk);
    }
}

/// One line of output for the transcript, colours kept.
pub(in crate::team) fn output_line(text: &str) -> TeamJobItem {
    TeamJobItem::Output {
        stream: TeamOutputStream::Stdout,
        text: bound::output(text, bound::MAX_LINE),
    }
}

/// Without terminal colour and cursor sequences (`ESC [ … letter`).
fn without_escapes(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' && characters.peek() == Some(&'[') {
            characters.next();
            for inner in characters.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&inner) {
                    break;
                }
            }
            continue;
        }
        kept.push(character);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_line_is_the_step_and_the_tail_is_the_report() {
        let mut reader = Reader::default();
        assert!(reader.push(b"\x1b[32mBuilding\x1b[0m\n  \n").len() == 1);
        assert_eq!(
            reader.push(b"Testing\nAll 3 passed\npart"),
            [Said::ToolUse {
                step: "All 3 passed".into(),
                host_job: None
            }]
        );
        assert!(reader.push(b"ial").is_empty(), "no line ended");
        assert_eq!(
            reader.end(ExitStatus::Code(0)),
            Said::Finished {
                text: "Building\n  \nTesting\nAll 3 passed\npartial".into(),
                is_error: false
            }
        );
    }

    #[test]
    fn keeps_only_the_end_of_long_output_and_fails_on_other_exits() {
        let mut reader = Reader::default();
        reader.push(&vec![b'a'; MAX_TAIL]);
        reader.push(b"\nthe end");
        let Said::Finished { text, is_error } = reader.end(ExitStatus::Code(2)) else {
            panic!("expected a report");
        };
        assert!(is_error);
        assert!(text.len() <= MAX_TAIL);
        assert!(text.ends_with("the end"));
        let mut huge = Reader::default();
        huge.push(&vec![b'b'; MAX_TAIL * 3]);
        assert_eq!(huge.tail.len(), MAX_TAIL);
    }
}
