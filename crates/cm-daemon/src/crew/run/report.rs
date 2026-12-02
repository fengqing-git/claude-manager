//! How a member without the `task` tools reports or asks: in the last lines of its last words.
//!
//! ```text
//! CM-REPORT: succeeded
//! What it did, for 監工.
//! ```
//!
//! or `CM-REPORT: failed`, or `CM-ASK: <question>` as the last line.

use cm_proto::CrewOutcome;

pub(in crate::crew) const REPORT: &str = "CM-REPORT:";
pub(in crate::crew) const ASK: &str = "CM-ASK:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) enum Said {
    Report { outcome: CrewOutcome, text: String },
    Ask(String),
}

/// What the last words of a turn report or ask; the last marker counts.
pub(in crate::crew) fn read(text: &str) -> Option<Said> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().rposition(|line| {
        let line = plain(line);
        line.starts_with(REPORT) || line.starts_with(ASK)
    })?;
    let line = plain(lines[at]);
    let rest = || lines[at + 1..].join("\n").trim().to_owned();
    if let Some(question) = line.strip_prefix(ASK) {
        let question = format!("{}\n{}", question.trim(), rest());
        let question = question.trim().to_owned();
        return (!question.is_empty()).then_some(Said::Ask(question));
    }
    let outcome = match line.strip_prefix(REPORT)?.trim().to_lowercase().as_str() {
        "succeeded" => CrewOutcome::Succeeded,
        "failed" => CrewOutcome::Failed,
        _ => return None,
    };
    // A report may come before the marker as well as after it.
    let text = match rest() {
        text if text.is_empty() => lines[..at].join("\n").trim().to_owned(),
        text => text,
    };
    Some(Said::Report { outcome, text })
}

/// The line without the Markdown a model may put around it.
fn plain(line: &str) -> &str {
    line.trim().trim_matches(['*', '`', '_']).trim()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn the_last_marker_says_what_the_turn_was() {
        assert_eq!(read("I did it."), None);
        assert_eq!(
            read("I did it.\n**CM-REPORT: succeeded**\nFixed `a.rs`.\nTests pass."),
            Some(Said::Report {
                outcome: CrewOutcome::Succeeded,
                text: "Fixed `a.rs`.\nTests pass.".into()
            })
        );
        assert_eq!(
            read("It does not build.\nCM-REPORT: Failed"),
            Some(Said::Report {
                outcome: CrewOutcome::Failed,
                text: "It does not build.".into()
            })
        );
        assert_eq!(
            read("CM-ASK: Which port?"),
            Some(Said::Ask("Which port?".into()))
        );
        assert_eq!(read("CM-ASK:"), None);
        assert_eq!(read("CM-REPORT: perhaps"), None);
        assert_eq!(
            read("CM-REPORT: succeeded\nfirst\nCM-ASK: or not?"),
            Some(Said::Ask("or not?".into()))
        );
    }
}
