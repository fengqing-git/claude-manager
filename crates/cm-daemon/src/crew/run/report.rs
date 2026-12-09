//! How a member reports or asks in words: in the last lines of its last words. One without the
//! `task` tools is told to; one with them may write the `report` tool's fields out instead of
//! calling it, which counts the same.
//!
//! ```text
//! CM-REPORT: succeeded
//! What it did, for 駕駛員.
//! ```
//!
//! or `CM-REPORT: failed`, or `CM-ASK: <question>` as the last line; or the marker, with or
//! without its colon, and the tool's fields on its line or the next ones:
//!
//! ```text
//! CM-REPORT
//! status: done
//! conclusion: What came of it.
//! evidence:
//! - What shows it.
//! ```

use cm_proto::{CrewOutcome, CrewStanding};

pub(in crate::crew) const REPORT: &str = "CM-REPORT:";
pub(in crate::crew) const ASK: &str = "CM-ASK:";
/// A report's marker: its colon may be left out.
pub(in crate::crew) const MARKER: &str = "CM-REPORT";
/// The words a written status is read in, as the `report` tool's `standing`.
pub(in crate::crew) const STATUSES: &str =
    "done, unverified, waiting_external, needs_decision or failed";
/// Longest label, Markdown and all.
const MAX_LABEL_BYTES: usize = 24;
const FIELDS: usize = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) enum Said {
    Report(Written),
    Ask(String),
    /// A report's marker without a status that reads: no report.
    Unread,
}

/// A report in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) struct Written {
    pub(in crate::crew) outcome: CrewOutcome,
    /// What it wrote after the marker, else before it.
    pub(in crate::crew) text: String,
    /// The `report` tool's fields, when it wrote any out.
    pub(in crate::crew) fields: Option<Fields>,
}

/// The `report` tool's fields, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::crew) struct Fields {
    pub(in crate::crew) standing: Option<CrewStanding>,
    pub(in crate::crew) conclusion: Option<String>,
    pub(in crate::crew) evidence: Vec<String>,
    pub(in crate::crew) next_step: Option<String>,
    pub(in crate::crew) for_lead: Option<String>,
    pub(in crate::crew) for_boss: Option<String>,
    /// Its `report` field, else its words besides the fields.
    pub(in crate::crew) report: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Status,
    Conclusion,
    Evidence,
    NextStep,
    ForLead,
    ForBoss,
    Report,
}

/// A field's name and colon in a line: `status:`.
struct Label {
    start: usize,
    field: Field,
    /// Where its value begins.
    value: usize,
}

/// What the last words of a turn report or ask; the last marker counts.
pub(in crate::crew) fn read(text: &str) -> Option<Said> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .rposition(|line| reported(line).is_some() || asked(line).is_some())?;
    if let Some(question) = asked(lines[at]) {
        let rest = lines[at + 1..].join("\n");
        let question = format!("{}\n{}", question.trim(), rest.trim());
        let question = question.trim().to_owned();
        return (!question.is_empty()).then_some(Said::Ask(question));
    }
    let head = reported(lines[at])?;
    let before = lines[..at].join("\n").trim().to_owned();
    Some(written(head, &lines[at + 1..], &before))
}

/// A report from its marker on: `head` is the rest of the marker's line, where the fields may
/// all be; on the lines after it, a field's label begins its line.
fn written(head: &str, after: &[&str], before: &str) -> Said {
    let mut given = [false; FIELDS];
    let mut values: [Vec<&str>; FIELDS] = Default::default();
    let mut words: Vec<&str> = Vec::new();
    let mut said_status = None;
    let mut rest_of_head = head;
    let mut current = None;
    for (index, line) in std::iter::once(head)
        .chain(after.iter().copied())
        .enumerate()
    {
        let found = labels(line, index == 0, &mut given);
        let lead = &line[..found.first().map_or(line.len(), |label| label.start)];
        // CM-REPORT: succeeded
        if index == 0
            && let Some(status) = standing(lead)
        {
            said_status = Some(status);
            rest_of_head = &line[lead.len()..];
        } else if found.is_empty() || !lead.trim().is_empty() {
            match current {
                Some(field) => values[field as usize].push(lead),
                None => words.push(lead),
            }
        }
        for (at, label) in found.iter().enumerate() {
            let end = found.get(at + 1).map_or(line.len(), |next| next.start);
            values[label.field as usize].push(unmarked(&line[label.value..end]));
            current = Some(label.field);
        }
        // A status is one word: the lines after it are not part of it.
        let status = &values[Field::Status as usize];
        if current == Some(Field::Status) && status.iter().any(|value| !value.trim().is_empty()) {
            current = None;
        }
    }
    let value = |field: Field| {
        let text = values[field as usize].join("\n");
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    let status = if given[Field::Status as usize] {
        value(Field::Status).as_deref().and_then(standing)
    } else {
        said_status
    };
    let Some((outcome, standing)) = status else {
        return Said::Unread;
    };
    let text = std::iter::once(rest_of_head)
        .chain(after.iter().copied())
        .collect::<Vec<_>>()
        .join("\n");
    let text = match text.trim() {
        "" => before.to_owned(),
        text => text.to_owned(),
    };
    let fields = given.contains(&true).then(|| {
        let words = words.join("\n");
        let besides = [before, words.trim()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        Fields {
            standing,
            conclusion: value(Field::Conclusion),
            evidence: value(Field::Evidence)
                .map(|text| items(&text))
                .unwrap_or_default(),
            next_step: value(Field::NextStep),
            for_lead: value(Field::ForLead),
            for_boss: value(Field::ForBoss),
            report: value(Field::Report).or((!besides.is_empty()).then_some(besides)),
        }
    });
    Said::Report(Written {
        outcome,
        text,
        fields,
    })
}

/// The labels in `line`, in order. One begins the line, or with `is_inline`, follows a space; a
/// field given already is not given again, its name being words of a value then.
fn labels(line: &str, is_inline: bool, given: &mut [bool; FIELDS]) -> Vec<Label> {
    let mut found: Vec<Label> = Vec::new();
    let spaces = line
        .char_indices()
        .filter(|(_, character)| is_inline && character.is_whitespace())
        .map(|(at, character)| at + character.len_utf8());
    for start in std::iter::once(0).chain(spaces) {
        if found.last().is_some_and(|label| start < label.value) {
            continue;
        }
        let Some(colon) = line[start..]
            .char_indices()
            .take_while(|(at, _)| *at <= MAX_LABEL_BYTES)
            .find(|(_, character)| *character == ':')
            .map(|(at, _)| start + at)
        else {
            continue;
        };
        let named = name(&line[start..colon]);
        // Words a value is likely to hold.
        if start > 0 && matches!(named.as_str(), "report" | "summary") {
            continue;
        }
        let Some(field) = field(&named) else {
            continue;
        };
        if std::mem::replace(&mut given[field as usize], true) {
            continue;
        }
        found.push(Label {
            start,
            field,
            value: colon + 1,
        });
    }
    found
}

/// A label's name without the list mark and Markdown around it, in `snake_case`.
fn name(label: &str) -> String {
    let words = label
        .trim_start_matches(|character: char| {
            matches!(character, '-' | '+' | '•' | '#' | '>') || character.is_whitespace()
        })
        .trim_matches(|character: char| is_decoration(character) || character.is_whitespace())
        .to_lowercase();
    snake(&words)
}

fn field(name: &str) -> Option<Field> {
    Some(match name {
        "status" | "standing" | "outcome" => Field::Status,
        "conclusion" | "summary" => Field::Conclusion,
        "evidence" => Field::Evidence,
        "next_step" | "next_steps" => Field::NextStep,
        // The pilot was called the lead, as the field still is.
        "for_lead" | "for_pilot" => Field::ForLead,
        "for_boss" => Field::ForBoss,
        "report" => Field::Report,
        _ => return None,
    })
}

/// The outcome and standing a status gives, as the `report` tool reads `standing`: only
/// `failed` did not get done. Other words give none.
fn standing(word: &str) -> Option<(CrewOutcome, Option<CrewStanding>)> {
    let word = word.trim_matches(|character: char| {
        character.is_whitespace()
            || is_decoration(character)
            || matches!(character, '.' | ',' | ';' | '!' | '"' | '\'' | '“' | '”')
    });
    let standing = match snake(&word.to_lowercase()).as_str() {
        "succeeded" => return Some((CrewOutcome::Succeeded, None)),
        "done" => CrewStanding::Done,
        "unverified" => CrewStanding::Unverified,
        "waiting_external" => CrewStanding::WaitingExternal,
        "needs_decision" => CrewStanding::NeedsDecision,
        "failed" => return Some((CrewOutcome::Failed, Some(CrewStanding::Failed))),
        _ => return None,
    };
    Some((CrewOutcome::Succeeded, Some(standing)))
}

fn snake(words: &str) -> String {
    words
        .split(|character: char| character.is_whitespace() || character == '-')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// Evidence as items: one a line, or one a list item with the lines under it.
fn items(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let is_list = lines.iter().any(|line| item(line).is_some());
    let mut items: Vec<String> = Vec::new();
    for line in lines {
        if let Some(item) = item(line) {
            items.push(item.to_owned());
            continue;
        }
        match items.last_mut() {
            Some(last) if is_list => {
                last.push(' ');
                last.push_str(line);
            }
            _ => items.push(line.to_owned()),
        }
    }
    items
}

/// The words of a list item's line.
fn item(line: &str) -> Option<&str> {
    let numbered = line.trim_start_matches(|character: char| character.is_ascii_digit());
    let rest = if numbered.len() < line.len() {
        numbered.strip_prefix(['.', ')'])?
    } else {
        line.strip_prefix(['-', '*', '+', '•'])?
    };
    rest.starts_with(char::is_whitespace).then(|| rest.trim())
}

/// A value without the Markdown that closed its label (`**Status:** done`).
fn unmarked(value: &str) -> &str {
    let bare = value.trim_start().trim_start_matches(is_decoration);
    if bare.is_empty() || bare.starts_with(char::is_whitespace) {
        bare
    } else {
        value
    }
}

fn is_decoration(character: char) -> bool {
    matches!(character, '*' | '`' | '_')
}

fn asked(line: &str) -> Option<&str> {
    after(line, ASK)
}

/// The rest of a report marker's line, without its colon.
fn reported(line: &str) -> Option<&str> {
    let rest = after(line, MARKER)?;
    // Another word, such as CM-REPORTS.
    if rest.starts_with(|character: char| character.is_alphanumeric() || character == '-') {
        return None;
    }
    Some(rest.trim_start_matches(|character: char| {
        matches!(character, ':' | '—' | '–')
            || is_decoration(character)
            || character.is_whitespace()
    }))
}

/// The rest of `line` after `marker`, when it begins with that in any case.
fn after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let line = plain(line);
    line.get(..marker.len())
        .filter(|head| head.eq_ignore_ascii_case(marker))
        .map(|_| &line[marker.len()..])
}

/// The line without the Markdown a model may put around it.
fn plain(line: &str) -> &str {
    line.trim()
        .trim_start_matches(['#', '>'])
        .trim()
        .trim_matches(['*', '`', '_'])
        .trim()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn plain_report(outcome: CrewOutcome, text: &str) -> Option<Said> {
        Some(Said::Report(Written {
            outcome,
            text: text.into(),
            fields: None,
        }))
    }

    fn fields_of(text: &str) -> (CrewOutcome, Fields) {
        match read(text) {
            Some(Said::Report(Written {
                outcome,
                fields: Some(fields),
                ..
            })) => (outcome, fields),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_last_marker_says_what_the_turn_was() {
        assert_eq!(read("I did it."), None);
        assert_eq!(
            read("I did it.\n**CM-REPORT: succeeded**\nFixed `a.rs`.\nTests pass."),
            plain_report(CrewOutcome::Succeeded, "Fixed `a.rs`.\nTests pass.")
        );
        assert_eq!(
            read("It does not build.\nCM-REPORT: Failed"),
            plain_report(CrewOutcome::Failed, "It does not build.")
        );
        assert_eq!(
            read("CM-ASK: Which port?"),
            Some(Said::Ask("Which port?".into()))
        );
        assert_eq!(read("CM-ASK:"), None);
        assert_eq!(
            read("CM-REPORT: succeeded\nfirst\nCM-ASK: or not?"),
            Some(Said::Ask("or not?".into()))
        );
        assert_eq!(
            read("cm-report: done\nAll of it."),
            plain_report(CrewOutcome::Succeeded, "All of it.")
        );
    }

    #[test]
    fn the_fields_read_on_the_markers_line_or_after_it() {
        let (outcome, fields) =
            fields_of("CM-REPORT status: done conclusion: Fixed the login. next_step: merge it");
        assert_eq!(outcome, CrewOutcome::Succeeded);
        assert_eq!(
            fields,
            Fields {
                standing: Some(CrewStanding::Done),
                conclusion: Some("Fixed the login.".into()),
                next_step: Some("merge it".into()),
                ..Fields::default()
            }
        );
        let text = "All tests pass now.\n\n## CM-REPORT\n- **Status:** waiting external\n\
                    - **Conclusion:** Sent the fix;\n  waiting for the vendor.\n\
                    - Evidence:\n  1. ran `cargo test`: 42 passed\n  2. the vendor's ticket\n\
                    - For lead: merge after the vendor answers\n- for_boss: nothing";
        let (outcome, fields) = fields_of(text);
        assert_eq!(outcome, CrewOutcome::Succeeded);
        assert_eq!(fields.standing, Some(CrewStanding::WaitingExternal));
        assert_eq!(
            fields.conclusion.as_deref(),
            Some("Sent the fix;\n  waiting for the vendor.")
        );
        assert_eq!(
            fields.evidence,
            ["ran `cargo test`: 42 passed", "the vendor's ticket"]
        );
        assert_eq!(
            fields.for_lead.as_deref(),
            Some("merge after the vendor answers")
        );
        assert_eq!(fields.for_boss.as_deref(), Some("nothing"));
        assert_eq!(fields.report.as_deref(), Some("All tests pass now."));
        let (_, fields) = fields_of("CM-REPORT: succeeded\n- For pilot: merge it");
        assert_eq!(fields.for_lead.as_deref(), Some("merge it"));
        // Only failed did not get done; the colon may be there.
        let (outcome, fields) = fields_of(
            "CM-REPORT:\nOutcome: FAILED\nConclusion: It does not build.\nReport: The linker is missing.",
        );
        assert_eq!(outcome, CrewOutcome::Failed);
        assert_eq!(fields.standing, Some(CrewStanding::Failed));
        assert_eq!(fields.report.as_deref(), Some("The linker is missing."));
    }

    #[test]
    fn a_status_that_does_not_read_is_no_report() {
        assert_eq!(read("CM-REPORT: perhaps"), Some(Said::Unread));
        assert_eq!(
            read("CM-REPORT\nstatus: mostly done\nconclusion: Fixed most."),
            Some(Said::Unread)
        );
        assert_eq!(read("CM-REPORT conclusion: Fixed it."), Some(Said::Unread));
        // Another word, or the marker inside a line, is no marker.
        assert_eq!(read("CM-REPORTS are for agents."), None);
        assert_eq!(read("I wrote no CM-REPORT status: done"), None);
    }

    #[test]
    fn words_besides_the_fields_are_kept() {
        // A status takes its line; the words after it are the report's.
        let said = read("CM-REPORT\nstatus: done\nFixed the login; the tests pass.").unwrap();
        let Said::Report(written) = said else {
            panic!("{said:?}")
        };
        assert_eq!(
            written.text,
            "status: done\nFixed the login; the tests pass."
        );
        let fields = written.fields.unwrap();
        assert_eq!(fields.conclusion, None);
        assert_eq!(
            fields.report.as_deref(),
            Some("Fixed the login; the tests pass.")
        );
        // A field said twice: the second is words of the value it is in.
        let (_, fields) = fields_of(
            "CM-REPORT\nstatus: done\nconclusion: The status: page loads.\nevidence:\n- status: 200",
        );
        assert_eq!(
            fields.conclusion.as_deref(),
            Some("The status: page loads.")
        );
        assert_eq!(fields.evidence, ["status: 200"]);
    }
}
