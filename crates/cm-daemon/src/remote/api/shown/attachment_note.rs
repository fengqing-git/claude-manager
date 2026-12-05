//! The app ends a message that has files with their paths and a note for Claude
//! (`attachmentNote.ts`). A phone is shown the person's message without the note, by the app's
//! own rules; what Claude reads and what is kept stay as they are.

/// The app's note, from the line break before it.
pub(crate) const NOTE: &str = concat!(
    "\n<cm-attachment-note>",
    "\nAdded by Claude Manager, not typed by the person; keep replying in their language.",
    "\nThe files listed above are the attachments: copies in a temporary folder cleared after 30 days; the originals stay on the person's computer.",
    "\nBefore reading one, check its size (bytes or lines). Don't read a large file whole: read the part you need, or extract it with a script, so it doesn't fill your context.",
    "\nIf you change a file, tell the person where the changed copy is.",
    "\n</cm-attachment-note>",
);

const OPENING: &str = "\n<cm-attachment-note>";

/// `text` without the note, and otherwise as it is: each whole note that ends a message, the last
/// or one of several the daemon sent as one. `is_cut`: `text` is only the start of a message, and
/// may stop inside the note.
pub(crate) fn without_attachment_note(text: &str, is_cut: bool) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(NOTE) {
        let after = &rest[at + NOTE.len()..];
        if after.starts_with('\n') {
            kept.push_str(&rest[..at]);
            rest = after;
        } else if after.chars().all(is_js_space) {
            kept.push_str(&rest[..at]);
            rest = "";
        } else {
            // Words follow on its last line, so a person wrote it.
            kept.push_str(&rest[..=at]);
            rest = &rest[at + 1..];
        }
    }
    kept.push_str(rest);
    if is_cut
        && let Some(at) = kept.rfind(OPENING).or_else(|| kept.rfind("\n<"))
        && NOTE.starts_with(&kept[at..])
    {
        kept.truncate(at);
    }
    kept
}

/// JavaScript's `\s`, which may follow the note in the app's rule.
fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const SHOWN: &str = "read these\n- /home/claude/.cache/cm/attachments/1/a.pdf";

    fn whole(text: &str) -> String {
        without_attachment_note(text, false)
    }

    #[test]
    fn the_note_is_the_one_the_app_writes() {
        const APP: &str = include_str!(
            "../../../../../../apps/desktop/src/features/claudeChat/attachmentNote.ts"
        );
        let app = APP.replace("\r\n", "\n");
        assert!(app.contains("const OPEN = '<cm-attachment-note>';"));
        let (_, template) = app.split_once("const NOTE = `${OPEN}").expect("the note");
        let (rest, _) = template.split_once("`;").expect("its end");
        assert_eq!(NOTE, format!("{OPENING}{rest}"));
    }

    #[test]
    fn the_note_goes_and_the_words_and_paths_stay() {
        let sent = format!("{SHOWN}{NOTE}");
        assert_eq!(whole(&sent), SHOWN);
        // As the terminal's box leaves it, after pictures too.
        assert_eq!(whole(&format!("{sent} ")), SHOWN);
        assert_eq!(whole(&format!("{sent}\u{feff}\r\n")), SHOWN);
    }

    #[test]
    fn each_note_of_messages_sent_as_one_goes() {
        let sent = format!("one\n- /a{NOTE}\n\ntwo\n- /b{NOTE}\n\nthree");
        assert_eq!(whole(&sent), "one\n- /a\n\ntwo\n- /b\n\nthree");
        assert_eq!(whole(&format!("one{NOTE}{NOTE}")), "one");
    }

    #[test]
    fn a_note_cut_off_part_way_goes() {
        let sent = format!("{SHOWN}{NOTE}");
        for end in SHOWN.len() + 2..=sent.len() {
            let start = &sent[..end];
            assert_eq!(without_attachment_note(start, true), SHOWN, "{start}");
        }
        // After an earlier message's whole note.
        let merged = format!("{sent}\n\ntwo\n- /b{}", &NOTE[..40]);
        assert_eq!(
            without_attachment_note(&merged, true),
            format!("{SHOWN}\n\ntwo\n- /b")
        );
        let words = &SHOWN[..SHOWN.len() - 3];
        assert_eq!(without_attachment_note(words, true), words);
    }

    #[test]
    fn what_a_person_typed_stays() {
        let typed = [
            "what is <cm-attachment-note>?".to_owned(),
            "a line\n<cm-attachment-note>".to_owned(),
            "a line\n<cm-attachment-note>\nmine\n</cm-attachment-note>".to_owned(),
            format!("{} is what I saw", &NOTE[1..]),
            NOTE[1..].to_owned(),
            format!("quoting it:{NOTE} and more"),
            "2 <\n<".to_owned(),
        ];
        for text in typed {
            assert_eq!(whole(&text), text);
        }
        // Cut or not, only a start of the note goes.
        for text in ["a line\n<b>bold", "a line\n<cm-attachment-note>\nmine"] {
            assert_eq!(without_attachment_note(text, true), text);
        }
    }
}
