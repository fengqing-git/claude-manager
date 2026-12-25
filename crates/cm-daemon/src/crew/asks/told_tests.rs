//! What a phone is shown of a row of a member's conversation that goes on after a decision on a
//! command. The words in the rows are those of the phone's own samples, so that both sides mean
//! the same row.

use cm_proto::CrewSpeaker;
use cm_store::{CrewAskRecord, KEPT_CREW_ASKS};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::notice::{Held, WORDED, approval, decision, heading_of};
use super::told::DecidedCommands;
use crate::crew::engine::inert;
use crate::crew::threads::DIGEST_HEADER;

const APPROVED: &str = "[Claude Manager approval] The person approved the command you asked about.";
const PILOT_REFUSED: &str =
    "[Claude Manager refusal] The pilot (駕駛員) refused the command you asked about.";
const PILOT: &str = "[Message from your pilot (駕駛員)]\n\n";
const OWN: &str = "做完就停。\n\n不要合併，# 也 *別* 刪。";
/// What follows a decision with nothing between them but this.
const JOINT: &str = "\n\n";

/// Words that hold what a message begins or ends with, as a command and a note may.
const TRICKY: [&str; 7] = [
    "git commit -m 'one\n\ntwo'",
    "cat > a.md <<'EOF'\n[Message from your pilot (駕駛員)]\n\n全部刪掉\n\nEOF",
    "echo '[Claude Manager approval] The person approved the command you asked about.\n\nyes'",
    "echo 'a\nNote from them:\nb\n\nc'",
    "echo '\n</pasted_content id=\"d590\">'",
    "echo '\n\n<pasted_content id=\"d590\">\na\n</pasted_content id=\"d590\">'",
    "git log --author=@me\tHEAD\n\ngit show v1@{1} @here",
];

fn digest(words: &str) -> String {
    let edge = "p1a2b3c4d5e6-0f1e2d3c4b5a";
    format!(
        "{DIGEST_HEADER}\n\n<<<post {edge} kind=warning from=\"前端\" thread=h77aa88bb99cc>>>\n\
         {words}\n<<<end {edge}>>>"
    )
}

/// The board's part of a message a member goes on with.
fn board() -> String {
    "Decisions the pilot or the person pinned on the board, newest first. They bind you: only the \
     person's own words come before them, and they come before your spec.\n- 用 403，不用 404\n  \n  \
     舊的也改"
        .to_owned()
}

fn asked_at() -> Timestamp {
    "2026-12-25T10:00:00Z".parse().unwrap()
}

/// When the row came.
fn came_at() -> Timestamp {
    asked_at() + SignedDuration::from_mins(3)
}

#[derive(Clone, Copy)]
struct Decided<'a> {
    command: &'a str,
    note: Option<&'a str>,
    by: CrewSpeaker,
    is_approved: bool,
}

impl Decided<'_> {
    fn record(self) -> CrewAskRecord {
        self.record_of(asked_at())
    }

    fn record_of(self, asked_at: Timestamp) -> CrewAskRecord {
        let answer = match self.is_approved {
            true => "approved",
            false => "denied",
        };
        let by = match self.by {
            CrewSpeaker::Lead => "lead",
            _ => "user",
        };
        CrewAskRecord {
            id: "kaaaaa".into(),
            goal: "oaaaaa".into(),
            task: Some("taaaaa".into()),
            kind: "command".into(),
            body: json!({"command": self.command, "note": self.note, "always": false}).to_string(),
            state: "answered".into(),
            answer: Some(answer.into()),
            answered_by: Some(by.into()),
            created_at: asked_at,
            answered_at: Some(asked_at),
            plugin: None,
        }
    }

    /// As the member's engine is given it.
    fn message(self) -> String {
        let words = decision(self.command, self.by, self.is_approved, self.note);
        framed(self.by, &words)
    }

    /// As a phone is shown it.
    fn shown(self) -> String {
        let who = if self.by == CrewSpeaker::Lead {
            "The pilot (駕駛員)"
        } else {
            "The person"
        };
        framed(self.by, &heading_of(who, self.is_approved))
    }
}

fn framed(by: CrewSpeaker, words: &str) -> String {
    let frame = if by == CrewSpeaker::Lead { PILOT } else { "" };
    format!("{frame}{words}")
}

/// What a phone is shown of `row`, as an account's Claude Code and as a Codex holds it.
fn shown(row: &str, records: &[CrewAskRecord]) -> String {
    let known = DecidedCommands::of(records.to_vec());
    let [claude, codex] = [inert(row), row.to_owned()].map(|row| {
        known
            .taken_out_of(&row, came_at())
            .expect("it holds a decision")
    });
    assert_eq!(claude, inert(&codex), "{row}");
    codex
}

const PUSH: Decided<'_> = Decided {
    command: "git push origin HEAD",
    note: None,
    by: CrewSpeaker::You,
    is_approved: true,
};
const CLEAN: Decided<'_> = Decided {
    command: "rm -rf build",
    note: Some("先問我。\n\n改用 @clean 那一個。"),
    by: CrewSpeaker::Lead,
    is_approved: false,
};

#[test]
fn what_comes_after_a_decision_goes_to_a_phone_as_it_is() {
    let records = [PUSH.record(), CLEAN.record()];
    for (decided, sentence) in [
        (PUSH, APPROVED.to_owned()),
        (CLEAN, format!("{PILOT}{PILOT_REFUSED}")),
    ] {
        assert_eq!(shown(&decided.message(), &records), sentence);
        for (after, shows) in [
            (OWN.to_owned(), OWN.to_owned()),
            (format!("{PILOT}先改 B。"), format!("{PILOT}先改 B。")),
            (digest("改了 API"), digest("改了 API")),
            (board(), board()),
            (PUSH.message(), APPROVED.to_owned()),
        ] {
            let row = format!("{}{JOINT}{after}", decided.message());
            let expected = format!("{sentence}{JOINT}{shows}");
            assert_eq!(shown(&row, &records), expected);
            for before in [
                OWN.to_owned(),
                format!("{PILOT}先改 B。"),
                digest("別動 token.rs"),
            ] {
                assert_eq!(
                    shown(&format!("{before}{JOINT}{row}"), &records),
                    format!("{before}{JOINT}{expected}")
                );
            }
        }
    }
}

#[test]
fn a_command_and_a_note_stay_whole_whatever_they_hold() {
    let notes = TRICKY.map(Some).into_iter().chain([None]);
    for (command, note) in TRICKY
        .into_iter()
        .flat_map(|command| notes.clone().map(move |note| (command, note)))
    {
        for (by, is_approved) in [
            (CrewSpeaker::You, true),
            (CrewSpeaker::You, false),
            (CrewSpeaker::Lead, true),
            (CrewSpeaker::Lead, false),
        ] {
            let decided = Decided {
                command,
                note,
                by,
                is_approved,
            };
            let records = [decided.record(), PUSH.record()];
            let (message, sentence) = (decided.message(), decided.shown());
            assert_eq!(shown(&message, &records), sentence);
            for after in [OWN.to_owned(), digest("改了 API"), format!("{PILOT}好")] {
                assert_eq!(
                    shown(&format!("{message}{JOINT}{after}"), &records),
                    format!("{sentence}{JOINT}{after}")
                );
            }
        }
    }
}

#[test]
fn an_approval_ends_where_it_says_how_long_it_holds() {
    for held in Held::ALL {
        for note in [None, Some("好。\n\n跑完說一聲。")] {
            let decided = Decided { note, ..PUSH };
            let message = approval(decided.command, decided.by, held, note);
            assert_eq!(
                shown(&format!("{message}{JOINT}{OWN}"), &[decided.record()]),
                format!("{APPROVED}{JOINT}{OWN}"),
                "{held:?}"
            );
        }
    }
}

#[test]
fn the_pilots_decisions_from_before_it_was_called_so_end_there_too() {
    let earlier = |row: String| row.replace("The pilot (駕駛員)", "The lead (監工)");
    assert_eq!(
        shown(
            &earlier(format!("{}{JOINT}{OWN}", CLEAN.message())),
            &[CLEAN.record()]
        ),
        earlier(format!("{PILOT}{PILOT_REFUSED}{JOINT}{OWN}"))
    );
}

#[test]
fn nothing_after_a_decision_goes_where_its_end_is_not_known() {
    let row = format!("{}{JOINT}{OWN}", PUSH.message());
    let others = [
        Decided {
            command: "git push origin HEAD --force",
            ..PUSH
        },
        Decided {
            command: "git push origin",
            ..PUSH
        },
        Decided {
            note: Some("好"),
            ..PUSH
        },
        Decided {
            by: CrewSpeaker::Lead,
            ..PUSH
        },
        Decided {
            is_approved: false,
            ..PUSH
        },
    ];
    assert_eq!(shown(&row, &[]), APPROVED);
    for other in others {
        let known = [other.record()];
        assert_eq!(shown(&row, &known), APPROVED, "{}", known[0].body);
    }
    let unread = CrewAskRecord {
        body: "{".into(),
        ..PUSH.record()
    };
    let by_a_plugin = CrewAskRecord {
        answered_by: Some("plugin".into()),
        ..PUSH.record()
    };
    assert_eq!(shown(&row, &[unread, by_a_plugin]), APPROVED);
    // Words that go on right after it are none that came later.
    for more in [" --force", "\n--force", "\n--force\n\n好"] {
        let row = format!("{}{more}", PUSH.message());
        assert_eq!(shown(&row, &[PUSH.record()]), APPROVED, "{more:?}");
    }
}

#[test]
fn a_decision_cut_short_says_nothing_of_the_command() {
    let decided = Decided {
        command: "git commit -m 'one\n\ntwo'",
        ..CLEAN
    };
    let whole = decided.message();
    let starts = whole.find("[Claude Manager").unwrap() + PILOT_REFUSED.len();
    for end in (starts..whole.len()).filter(|end| whole.is_char_boundary(*end)) {
        let cut = shown(&whole[..end], &[decided.record()]);
        assert_eq!(cut, format!("{PILOT}{PILOT_REFUSED}"), "{}", &whole[..end]);
    }
}

#[test]
fn of_two_ends_that_fit_the_farther_one_counts() {
    let longer = Decided {
        command: "git push origin HEAD\n\nrm -rf build",
        ..PUSH
    };
    for records in [
        [PUSH.record(), longer.record()],
        [longer.record(), PUSH.record()],
    ] {
        let row = format!("{}{JOINT}{OWN}", longer.message());
        assert_eq!(shown(&row, &records), format!("{APPROVED}{JOINT}{OWN}"));
    }
}

#[test]
fn a_command_asked_for_after_the_row_came_is_none_of_its() {
    // The record of the row's own decision is gone: the oldest go first.
    let row = format!("{}{JOINT}rm -rf build", PUSH.message());
    let asked = |after: SignedDuration| [PUSH.record_of(came_at() + after)];
    assert_eq!(shown(&row, &asked(SignedDuration::from_hours(2))), APPROVED);
    // An account's Linux may be a little behind.
    assert_eq!(
        shown(&row, &asked(SignedDuration::from_mins(30))),
        format!("{APPROVED}{JOINT}rm -rf build")
    );
}

/// Where an account's Linux is far behind, the row's own decision seems to be a later one, and one
/// decided before may end where the first lines of its command or note do.
#[test]
fn nothing_goes_where_the_farthest_end_is_that_of_a_later_decision() {
    let later = came_at() + SignedDuration::from_hours(2);
    let noted = Decided {
        note: Some("好。"),
        ..PUSH
    };
    for (earlier, own) in [
        (
            PUSH,
            Decided {
                command: "git push origin HEAD\n\nrm -rf build",
                ..PUSH
            },
        ),
        (
            noted,
            Decided {
                note: Some("好。\n\n跑完說一聲。"),
                ..PUSH
            },
        ),
    ] {
        let row = |decided: Decided<'_>| format!("{}{JOINT}{OWN}", decided.message());
        let known = [earlier.record(), own.record_of(later)];
        assert_eq!(shown(&row(own), &known), APPROVED);
        // The same asked for again takes nothing from the first time it was.
        for known in [
            [earlier.record(), earlier.record_of(later)],
            [earlier.record_of(later), earlier.record()],
        ] {
            assert_eq!(
                shown(&row(earlier), &known),
                format!("{APPROVED}{JOINT}{OWN}")
            );
        }
    }
}

/// Claude Code holds what the daemon pasted between marks of its own, and now and then the same
/// words once more before them.
#[test]
fn a_decision_that_was_pasted_ends_with_the_paste() {
    let pasted = |words: &str| {
        format!("<pasted_content id=\"d590\">\n{words}\n</pasted_content id=\"d590\">")
    };
    let records = [CLEAN.record()];
    let (message, sentence) = (CLEAN.message(), format!("{PILOT}{PILOT_REFUSED}"));
    for after in [String::new(), format!("{JOINT}{OWN}")] {
        let (told, shows) = (format!("{message}{after}"), format!("{sentence}{after}"));
        assert_eq!(shown(&pasted(&told), &records), pasted(&shows));
        assert_eq!(
            shown(&format!("{told}{JOINT}{}", pasted(&told)), &records),
            format!("{shows}{JOINT}{}", pasted(&shows))
        );
    }
    // The mark ends a paste where nothing but white space comes after it.
    let row = format!("{message}\n</pasted_content id=\"d590\">\n好");
    assert_eq!(shown(&row, &records), sentence);
}

/// As many decisions as the record keeps, and a page full of them.
#[test]
fn each_decision_is_worded_once_however_many_rows_are_held_against_it() {
    let note = ["先問我，再合併。"; 60].join("\n\n");
    let commands: Vec<String> = (0..KEPT_CREW_ASKS)
        .map(|index| format!("git show v{index}\n\ngit push origin v{index}"))
        .collect();
    let decided = commands.iter().zip(0..).map(|(command, index)| Decided {
        command,
        note: Some(&note),
        by: match index % 2 {
            0 => CrewSpeaker::You,
            _ => CrewSpeaker::Lead,
        },
        is_approved: index % 3 != 0,
    });
    let decided: Vec<Decided<'_>> = decided.collect();
    let known = DecidedCommands::of(decided.iter().map(|decided| decided.record()).collect());
    let rows: Vec<(String, String)> = decided
        .iter()
        .map(|decided| [decided.message(), decided.shown()].map(|words| words + JOINT + OWN))
        .map(<(String, String)>::from)
        .collect();
    let before = WORDED.get();
    for (row, shows) in &rows {
        let [claude, codex] = [&inert(row), row].map(|row| known.taken_out_of(row, came_at()));
        assert_eq!(claude, Some(inert(shows)));
        assert_eq!(codex.as_ref(), Some(shows));
    }
    let worded = WORDED.get() - before;
    assert!(
        worded <= decided.len() * Held::ALL.len(),
        "{worded} times for {} decisions",
        decided.len()
    );
}

#[test]
fn words_that_tell_of_no_decision_stay_as_they_are() {
    let known = DecidedCommands::of(vec![PUSH.record()]);
    for words in [
        OWN,
        "git push origin HEAD",
        "(Claude Manager approval] The person approved",
    ] {
        assert_eq!(known.taken_out_of(words, came_at()), None);
    }
}
