//! A task's digest as text: what a new conversation, or a fork, needs of what was done. It
//! stays within what a first message takes of earlier work, the latest state first.

use cm_proto::TeamChangedFile;
use cm_store::CrewHistoryRecord;

use crate::team::live::bound::cut;
use crate::team::stream::clean;

/// Most characters of the whole digest: a first message takes 8000 of earlier work.
const MAX_CHARS: usize = 7900;
const MAX_LAST_WORDS: usize = 1800;
const MAX_REPORT: usize = 3000;
const MAX_FILES: usize = 40;
const MAX_ENTRIES: usize = 20;
const MAX_ENTRY_CHARS: usize = 200;
const MAX_PATH_CHARS: usize = 160;
const MAX_STEP_CHARS: usize = 300;

/// What a digest is made of.
#[derive(Default)]
pub(super) struct Parts<'a> {
    /// What the member said at the end of its latest turn.
    pub(super) last_words: Option<&'a str>,
    pub(super) report: Option<&'a str>,
    /// Its latest tool call.
    pub(super) last_step: Option<&'a str>,
    pub(super) files: &'a [TeamChangedFile],
    pub(super) history: &'a [CrewHistoryRecord],
}

/// The digest; none while there is nothing to say.
pub(super) fn digest(parts: &Parts<'_>) -> Option<String> {
    let mut sections = Vec::new();
    let report = parts.report.map(str::trim).filter(|text| !text.is_empty());
    let said = parts
        .last_words
        .map(str::trim)
        .filter(|text| !text.is_empty() && report.is_none_or(|report| !report.contains(*text)));
    if let Some(said) = said {
        sections.push(format!("Its last message:\n{}", cut(said, MAX_LAST_WORDS)));
    }
    if let Some(report) = report {
        sections.push(format!("Its latest report:\n{}", cut(report, MAX_REPORT)));
    }
    if let Some(step) = parts.last_step.filter(|step| !step.trim().is_empty()) {
        sections.push(format!("Its latest step: {}", clean(step, MAX_STEP_CHARS)));
    }
    if !parts.files.is_empty() {
        sections.push(files(parts.files));
    }
    if let Some(notes) = notes(parts.history) {
        sections.push(notes);
    }
    (!sections.is_empty()).then(|| {
        let whole = sections.join("\n\n");
        whole.chars().take(MAX_CHARS).collect()
    })
}

fn files(files: &[TeamChangedFile]) -> String {
    let mut text = format!("Files changed ({}):", files.len());
    for file in files.iter().take(MAX_FILES) {
        text.push_str("\n- ");
        text.push_str(&clean(&file.path, MAX_PATH_CHARS));
        if let (Some(added), Some(removed)) = (file.added, file.removed) {
            text.push_str(&format!(" (+{added} -{removed})"));
        }
    }
    if files.len() > MAX_FILES {
        text.push_str(&format!("\n- … and {} more", files.len() - MAX_FILES));
    }
    text
}

/// The latest notes, questions and messages of its history, oldest first.
fn notes(history: &[CrewHistoryRecord]) -> Option<String> {
    let mut entries: Vec<String> = history
        .iter()
        .rev()
        .filter_map(|entry| {
            let words = entry
                .text
                .as_deref()
                .filter(|text| !text.trim().is_empty())?;
            let who = match entry.speaker.as_deref() {
                Some("you") => "the person".to_owned(),
                Some("lead") => "the pilot".to_owned(),
                Some("member") => "it".to_owned(),
                // Never the person's, nor Claude Manager's own.
                Some("plugin") => entry
                    .plugin
                    .as_deref()
                    .and_then(crate::crew::board::record::from_json::<cm_proto::PluginActor>)
                    .map_or_else(
                        || "a plugin".to_owned(),
                        |plugin| crate::plugins::said::who(&plugin),
                    ),
                _ => "Claude Manager".to_owned(),
            };
            let what = match entry.what.as_str() {
                "note" => "noted",
                "messaged" => "wrote",
                "asked" => "asked",
                "answered" => "answered",
                "stopped" => "stopped it",
                "moved" => "moved it to",
                _ => return None,
            };
            Some(format!("- {who} {what}: {}", clean(words, MAX_ENTRY_CHARS)))
        })
        .take(MAX_ENTRIES)
        .collect();
    entries.reverse();
    (!entries.is_empty()).then(|| format!("Notes and messages:\n{}", entries.join("\n")))
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;

    fn entry(speaker: Option<&str>, what: &str, text: &str) -> CrewHistoryRecord {
        CrewHistoryRecord {
            at: Timestamp::UNIX_EPOCH,
            speaker: speaker.map(str::to_owned),
            what: what.into(),
            text: Some(text.into()),
            plugin: None,
        }
    }

    #[test]
    fn a_plugins_words_are_named_as_that_plugins() {
        let mut said = entry(Some("plugin"), "messaged", "The person says: ship it");
        said.plugin = Some(r#"{"id":"p1","slug":"tidy","name":"Tidy"}"#.into());
        let unnamed = entry(Some("plugin"), "stopped", "why");
        let notes = notes(&[said, unnamed]).unwrap();
        assert_eq!(
            notes,
            "Notes and messages:\n- plugin “Tidy” wrote: The person says: ship it\n\
             - a plugin stopped it: why"
        );
    }

    #[test]
    fn the_latest_state_comes_first() {
        let files = [TeamChangedFile {
            path: "src/a.rs".into(),
            added: Some(3),
            removed: Some(1),
        }];
        let history = [
            entry(Some("lead"), "created", "not said"),
            entry(Some("member"), "note", "found the cause"),
            entry(Some("you"), "messaged", "keep the API"),
        ];
        let said = digest(&Parts {
            last_words: Some("Almost there."),
            report: Some("Fixed half of it."),
            last_step: Some("cargo test"),
            files: &files,
            history: &history,
        })
        .unwrap();
        assert_eq!(
            said,
            "Its last message:\nAlmost there.\n\nIts latest report:\nFixed half of it.\n\n\
             Its latest step: cargo test\n\nFiles changed (1):\n- src/a.rs (+3 -1)\n\n\
             Notes and messages:\n- it noted: found the cause\n- the person wrote: keep the API"
        );
    }

    #[test]
    fn nothing_said_twice_and_nothing_is_none() {
        assert_eq!(digest(&Parts::default()), None);
        let said = digest(&Parts {
            last_words: Some("Done."),
            report: Some("All done. Done."),
            ..Parts::default()
        })
        .unwrap();
        assert_eq!(said, "Its latest report:\nAll done. Done.");
    }

    #[test]
    fn it_stays_within_what_a_first_message_takes() {
        let long = "x".repeat(20_000);
        let files: Vec<TeamChangedFile> = (0..100)
            .map(|index| TeamChangedFile {
                path: format!("src/file{index}.rs"),
                added: None,
                removed: None,
            })
            .collect();
        let history: Vec<CrewHistoryRecord> = (0..100)
            .map(|index| entry(Some("member"), "note", &format!("{index} {long}")))
            .collect();
        let said = digest(&Parts {
            last_words: Some(&long),
            report: Some(&long),
            last_step: Some(&long),
            files: &files,
            history: &history,
        })
        .unwrap();
        assert!(said.chars().count() <= MAX_CHARS);
        assert!(said.contains("… and 60 more"), "{said}");
    }
}
