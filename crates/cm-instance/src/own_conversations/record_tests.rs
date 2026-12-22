//! The same cases as `cm-conversations-migrate` in Linux is held to (`cm-guest`).

use std::fs::{self, OpenOptions};
use std::path::Path;

use serde_json::json;

use super::super::folder::Folder;
use super::*;
use crate::own_conversations::bring::{Outcome, bring};

const NAME: &str = "a.jsonl";

fn line(number: u32, parent: u32) -> String {
    let id = |number: u32| (number > 0).then(|| number.to_string());
    format!(
        "{}\n",
        json!({"type": "user", "uuid": id(number), "parentUuid": id(parent)})
    )
}

fn title(name: &str) -> String {
    format!("{}\n", json!({"type": "custom-title", "customTitle": name}))
}

fn compact(number: u32, after: u32) -> String {
    let said = json!({
        "type": "user",
        "uuid": number.to_string(),
        "parentUuid": null,
        "subtype": BOUNDARY,
        "logicalParentUuid": after.to_string(),
    });
    format!("{said}\n")
}

fn open(path: &Path) -> io::Result<Folder> {
    Folder::open(path).map(Option::unwrap)
}

/// Brings `own` over to `there` and says how that went and what is there then.
fn brought(own: &str, there: &str, by: Use) -> (Outcome, String) {
    let scratch = tempfile::tempdir().unwrap();
    let (ours, library) = (scratch.path().join("own"), scratch.path().join("library"));
    fs::create_dir(&ours).unwrap();
    fs::create_dir(&library).unwrap();
    fs::write(ours.join(NAME), own).unwrap();
    fs::write(library.join(NAME), there).unwrap();
    let outcome = bring(&open(&ours).unwrap(), NAME, by, || open(&library)).unwrap();
    assert_eq!(fs::read_to_string(ours.join(NAME)).unwrap(), own);
    (outcome, fs::read_to_string(library.join(NAME)).unwrap())
}

#[track_caller]
fn check(own: &str, there: &str, expected: &str) {
    let (outcome, found) = brought(own, there, Use::default());
    assert_eq!(found, expected);
    assert_eq!(outcome, Outcome::Joined);
    // Once more changes nothing.
    let (outcome, found) = brought(own, &found, Use::default());
    assert_eq!((outcome, found.as_str()), (Outcome::Present, expected));
}

#[track_caller]
fn stays(own: &str, there: &str) {
    let (outcome, found) = brought(own, there, Use::default());
    assert_eq!((outcome, found.as_str()), (Outcome::Diverged, there));
}

#[test]
fn a_record_cut_in_two_ends_with_what_was_said_last() {
    let start = line(1, 0) + &title("old") + &line(2, 1);
    let start = start.as_str();
    // Ours is the later half, whether or not it has the beginning.
    let later = line(3, 2) + &line(4, 3);
    check(&later, start, &format!("{start}{later}"));
    let (ours, renamed) = (line(3, 2), title("new"));
    check(
        &format!("{start}{ours}"),
        &format!("{start}{renamed}"),
        &format!("{start}{renamed}{ours}"),
    );
    let opened = line(9, 2).replace("\"user\"", "\"system\"");
    check(
        &format!("{start}{ours}"),
        &format!("{start}{opened}"),
        &format!("{start}{opened}{ours}"),
    );
    // Theirs is: the last line counts as the end of the conversation.
    let later = line(3, 2) + &title("new") + &line(4, 3);
    check(start, &later, &format!("{later}{start}{later}"));
    let last = line(4, 3);
    check(
        &format!("{start}{ours}"),
        &format!("{start}{last}"),
        &format!("{start}{last}{ours}{last}"),
    );
    // Also when the first line it lacks comes twice.
    let twice = title("new") + &line(3, 2) + &title("new");
    check(
        &format!("{start}{twice}"),
        &format!("{start}{last}"),
        &format!("{start}{last}{twice}{last}"),
    );
    // What precedes a compaction is not read again.
    let (cut, later) = (compact(5, 2), line(6, 5) + &line(7, 6));
    check(
        &format!("{start}{cut}"),
        &later,
        &format!("{later}{start}{cut}{later}"),
    );
    let after = compact(5, 3) + &line(6, 5);
    let later = line(3, 2) + &title("new") + &after;
    check(
        start,
        &later,
        &format!("{later}{start}{}{after}", title("new")),
    );
    // Half a line, from a computer that lost power, is no difference and spoils no other line.
    check(
        &format!("{ours}{{\"type\":\"us"),
        &format!("{start}{{\"ty"),
        &format!("{start}{{\"ty\n{ours}"),
    );
}

/// Claude Code ends every turn with lines that have no id and always say the same.
#[test]
fn a_record_is_joined_where_it_was_cut_whatever_ends_every_turn() {
    let says = |kind: &str| format!("{}\n", json!({"type": kind, "sessionId": "s"}));
    let state = says("mode") + &says("permission-mode");
    let said = |numbers: std::ops::RangeInclusive<u32>| -> String {
        numbers.map(|number| line(number, number - 1)).collect()
    };
    let turn = |number: u32| said(number..=number + 1) + &state;
    let (first, later) = (state.clone() + &turn(1), turn(3) + &turn(5));
    let expected = format!("{later}{}{later}", said(1..=2));
    check(&first, &later, &expected);
    check(&later, &first, &format!("{first}{}", said(3..=6)));
    // Also while Claude Code has it open.
    for is_written in [false, true] {
        let by = Use {
            is_open: true,
            is_written,
        };
        let (outcome, found) = brought(&first, &later, by);
        assert_eq!((outcome, found), (Outcome::Joined, expected.clone()));
    }
    let other = format!("{first}{}{}{state}", line(13, 2), line(14, 13));
    stays(&format!("{first}{}", turn(3)), &other);
}

#[test]
fn two_versions_of_a_conversation_stay_two() {
    let start = line(1, 0) + &line(2, 1);
    let start = start.as_str();
    stays(
        &format!("{start}{}", line(8, 2)),
        &format!("{start}{}", line(9, 2)),
    );
    // Named in its first line and cut back to the second since.
    let named = line(1, 0).replace("{", "{\"name\":\"x\",") + &line(2, 1);
    stays(&format!("{start}{}", line(3, 2)), &named);
    stays(
        &format!("{start}{}{}", line(3, 2), line(4, 3)),
        &format!("{named}{}{}", line(9, 2), line(10, 9)),
    );
    stays(
        &format!("{start}{}", title("old")),
        &format!("{start}{}", line(3, 2)),
    );
    stays("mine, and longer\n", "theirs\n");
}

#[test]
fn what_is_open_in_linux_goes_on_from_both_halves() {
    let start = line(1, 0) + &line(2, 1);
    let by = Use {
        is_open: true,
        is_written: false,
    };
    // The library's has what was said last, and says it last.
    let own = format!("{start}{}", line(3, 2));
    let there = format!("{start}{}{}", line(4, 3), line(5, 4));
    let (outcome, found) = brought(&own, &there, by);
    assert_eq!(outcome, Outcome::Joined);
    let last = line(4, 3) + &line(5, 4);
    assert_eq!(found, format!("{there}{}{last}", line(3, 2)));
}

#[test]
fn a_line_written_while_a_record_is_completed_stays_the_last() {
    let scratch = tempfile::tempdir().unwrap();
    let (own, there) = (scratch.path().join("own"), scratch.path().join("there"));
    let start = line(1, 0) + &line(2, 1);
    let last = line(4, 3) + &line(5, 4);
    let end = |file: &File| file.metadata().unwrap().len();
    for (is_written, begun) in [(false, 0), (true, 0), (false, 20), (true, 20)] {
        fs::write(&own, format!("{start}{}", line(3, 2))).unwrap();
        fs::write(&there, start.clone() + &title("new") + &last[..begun]).unwrap();
        let (source, read) = (File::open(&own).unwrap(), File::open(&there).unwrap());
        let at = start.len() as u64;
        let ours = Rest::read(&source, at, end(&source)).unwrap();
        let mut theirs = Rest::read_complete(&read, at, end(&read)).unwrap();
        let by = Use {
            is_open: true,
            is_written,
        };
        // Claude Code writes on just before the missing line is added, in the middle of one or not.
        let target = || -> io::Result<File> {
            let mut target = OpenOptions::new().append(true).open(&there)?;
            target.write_all(&last.as_bytes()[begun..])?;
            Ok(target)
        };
        assert!(join(&ours, &mut theirs, by, target).unwrap());
        let found = fs::read_to_string(&there).unwrap();
        assert!(found.starts_with(&format!("{start}{}", title("new"))));
        assert!(found.contains(&line(3, 2)));
        assert!(found.ends_with(&last), "{found}");
    }
}

#[test]
fn while_the_accounts_own_is_written_its_name_for_the_conversation_counts() {
    let start = line(1, 0) + &line(2, 1);
    let by = Use {
        is_open: true,
        is_written: true,
    };
    let own = format!("{start}{}{}", title("new"), line(3, 2));
    let (outcome, found) = brought(&own, &format!("{start}{}", title("old")), by);
    assert_eq!(outcome, Outcome::Joined);
    let expected = format!("{start}{}{}{}", title("old"), title("new"), line(3, 2));
    assert_eq!(found, expected);
}

#[test]
fn lines_are_found_across_the_pieces_a_file_is_read_in() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join(NAME);
    let long = format!(
        "{}\n",
        json!({"type": "user", "uuid": "1", "text": "x".repeat(3 * 1024 * 1024)})
    );
    let text = long.clone() + "\n" + &line(2, 1) + "not a line of ours\r\n" + &line(3, 2);
    fs::write(&path, &text).unwrap();
    let file = File::open(&path).unwrap();
    let rest = Rest::read(&file, 0, text.len() as u64).unwrap();
    let ids: Vec<Option<&str>> = rest.lines.iter().map(|line| line.id.as_deref()).collect();
    assert_eq!(ids, [Some("1"), Some("2"), None, Some("3")]);
    assert_eq!(rest.end, text.len() as u64);
    assert_eq!(rest.lines[0].end, long.len() as u64 - 1);
    let odd = &rest.lines[2];
    let bytes = &text.as_bytes()[odd.start as usize..odd.end as usize];
    assert_eq!(bytes, b"not a line of ours");
    assert_eq!(last_line_end(&file, long.len() as u64 - 5).unwrap(), 0);
}

#[test]
fn what_a_line_says_is_read_as_far_as_it_matters() {
    let read = |text: &str| Line::of(text.as_bytes(), 0);
    // JavaScript writes half a character this way, which no string here can hold.
    let odd = read(r#"{"type":"user","uuid":"1","parentUuid":"0","text":"\ud83d"}"#);
    assert_eq!(odd.id.as_deref(), Some("1"));
    assert_eq!(odd.follows, ["0"]);
    assert_eq!(odd.kind.as_deref(), Some("user"));
    let cut = read(r#"{"type":"system","subtype":"compact_boundary","logicalParentUuid":"4"}"#);
    assert_eq!(cut.kind.as_deref(), Some(BOUNDARY));
    assert_eq!(cut.follows, ["4"]);
    for nothing in [
        r#"["1","2","3","user",""]"#,
        r#"{"type":5,"uuid":null}"#,
        "{",
    ] {
        let line = read(nothing);
        assert!(line.id.is_none() && line.kind.is_none(), "{nothing}");
    }
}
