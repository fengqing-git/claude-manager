//! The notes a goal's leads wrote before a planned switch (`files`, `<goal>.notes`): the newest
//! goes to the lead that takes over, and the person sees them all on the goal's handover page.

use std::path::Path;

use cm_proto::{CrewHandoverNote, MAX_CREW_HANDOVER_NOTE_BYTES, MAX_CREW_HANDOVER_NOTES};

use super::files::{self, Kind};

/// The most read back: well past what is kept, as JSON may write a byte as six.
const MAX_FILE_BYTES: usize = 8 * MAX_CREW_HANDOVER_NOTES * MAX_CREW_HANDOVER_NOTE_BYTES;

/// `text` as a note keeps it: trimmed, and its start when long; `None` when nothing is left.
pub(super) fn cut(text: &str) -> Option<String> {
    let text = text.trim();
    let mut end = text.len().min(MAX_CREW_HANDOVER_NOTE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let kept = text[..end].trim_end();
    (!kept.is_empty()).then(|| kept.to_owned())
}

/// `goal`'s notes, newest first. Blocking.
pub(super) fn read(folder: &Path, goal: &str) -> Vec<CrewHandoverNote> {
    files::read(folder, goal, Kind::Notes, MAX_FILE_BYTES)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Keeps `note` as `goal`'s newest; the oldest go past the most kept. Blocking.
pub(super) fn add(folder: &Path, goal: &str, note: CrewHandoverNote) {
    let mut notes = read(folder, goal);
    notes.insert(0, note);
    notes.truncate(MAX_CREW_HANDOVER_NOTES);
    let kept = serde_json::to_vec(&notes)
        .map_err(std::io::Error::other)
        .and_then(|bytes| files::keep(folder, goal, Kind::Notes, &bytes));
    if let Err(error) = kept {
        tracing::warn!(goal, kind = ?error.kind(), "could not keep a lead's handover note");
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::TeamHandoverCause;
    use jiff::Timestamp;

    use super::*;

    fn note(text: &str) -> CrewHandoverNote {
        CrewHandoverNote {
            text: text.into(),
            by: "駕駛員".into(),
            at: Timestamp::UNIX_EPOCH,
            cause: TeamHandoverCause::NearlyFull,
        }
    }

    #[test]
    fn the_newest_notes_are_kept_first() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        assert!(read(&folder, "oabc12").is_empty());
        for number in 0..=MAX_CREW_HANDOVER_NOTES {
            add(&folder, "oabc12", note(&format!("note {number}")));
        }
        let kept = read(&folder, "oabc12");
        assert_eq!(kept.len(), MAX_CREW_HANDOVER_NOTES);
        assert_eq!(kept[0].text, format!("note {MAX_CREW_HANDOVER_NOTES}"));
        assert_eq!(kept[MAX_CREW_HANDOVER_NOTES - 1].text, "note 1");
        assert!(read(&folder, "oxyz99").is_empty());
    }

    #[test]
    fn a_note_is_trimmed_and_cut_at_a_character() {
        assert_eq!(cut("  \n "), None);
        assert_eq!(cut(" Done.\n").as_deref(), Some("Done."));
        let long = "長".repeat(MAX_CREW_HANDOVER_NOTE_BYTES);
        let kept = cut(&long).unwrap();
        assert!(kept.len() <= MAX_CREW_HANDOVER_NOTE_BYTES);
        assert!(kept.chars().all(|character| character == '長'));
    }
}
