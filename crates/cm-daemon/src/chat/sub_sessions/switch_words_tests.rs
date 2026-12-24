use cm_chat::conversation::WantedSwitch;
use cm_chat_proto::ChatControls;
use serde::Deserialize;

use super::*;

/// What the daemon, the plugin and the app all take a line for.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Case {
    line: String,
    id: String,
    title: String,
    status: Option<String>,
    #[serde(default)]
    is_closed: bool,
    model: Option<Part>,
    effort: Option<Part>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    name: String,
    came: String,
    reason: Option<String>,
    said: Option<String>,
}

fn cases() -> Vec<Case> {
    let file = include_str!("../../../tests/fixtures/sub_session_switch.json");
    serde_json::from_str(file).expect("the fixture reads")
}

fn part(part: &Option<Part>) -> Option<SwitchPart> {
    let part = part.as_ref()?;
    let standing = match (part.came.as_str(), part.reason.as_deref()) {
        ("switched", None) => SwitchStanding::Done,
        ("already", None) => SwitchStanding::Already,
        ("waiting", None) => SwitchStanding::Waiting,
        ("failed", None) => SwitchStanding::LeftOut,
        ("failed", Some("noFast")) => SwitchStanding::NoFast,
        ("failed", Some("modelNotOffered" | "effortNotOffered")) => SwitchStanding::NotOffered,
        ("failed", Some("refused")) => SwitchStanding::Refused {
            reason: part.said.clone(),
        },
        ("failed", Some("unanswered")) => SwitchStanding::Unanswered,
        ("failed", Some("overridden")) => SwitchStanding::Overridden,
        other => panic!("{other:?} is no way a switch comes out"),
    };
    Some(SwitchPart {
        value: part.name.clone(),
        standing,
    })
}

fn row(id: &str, label: &str, model: Option<&str>, efforts: &[&str]) -> ModelChoice {
    ModelChoice {
        id: id.to_owned(),
        label: label.to_owned(),
        model: model.map(str::to_owned),
        efforts: Some(efforts.iter().map(|effort| (*effort).to_owned()).collect()),
        ..ModelChoice::default()
    }
}

fn own(model: Option<&str>) -> RunsWith {
    let models = vec![
        row("opus", "Opus", Some("claude-opus-5-6"), &["low", "xhigh"]),
        row("haiku", "Haiku", Some("claude-haiku-5-5"), &[]),
        row("best", "Best of all", None, &["low", "max"]),
    ];
    RunsWith {
        controls: ChatControls {
            model: model.map(str::to_owned),
            models,
            ..ChatControls::default()
        },
        own: WantedSwitch {
            model: model.map(str::to_owned),
            ..WantedSwitch::default()
        },
        switch: None,
    }
}

#[test]
fn every_way_a_switch_comes_out_reads_as_the_fixture_has_it() {
    let statuses = [
        SessionStatus::Starting,
        SessionStatus::Working,
        SessionStatus::Waiting,
    ];
    for case in cases() {
        let report = SwitchReport {
            model: part(&case.model),
            effort: part(&case.effort),
        };
        let status = case.status.as_deref().map(|words| {
            let status = statuses.iter().find(|status| status.words() == words);
            *status.expect("a status a switch waits for")
        });
        let words = if case.is_closed {
            NOT_OPEN.to_owned()
        } else {
            said(&report, status, &[])
        };
        let line = format!("- {}: \"{}\" — {words}", case.id, case.title);
        assert_eq!(line, case.line);
    }
}

#[test]
fn what_a_sub_session_does_is_said_only_where_the_switch_waits_for_it() {
    let report = |standing| SwitchReport {
        model: None,
        effort: Some(SwitchPart {
            value: "max".to_owned(),
            standing,
        }),
    };
    let said = |standing, status| said(&report(standing), Some(status), &[]);
    assert_eq!(
        said(SwitchStanding::Asked, SessionStatus::Starting),
        "starting; effort max: waits"
    );
    assert_eq!(
        said(SwitchStanding::Waiting, SessionStatus::Idle),
        "effort max: waits"
    );
    assert_eq!(
        said(SwitchStanding::Done, SessionStatus::Working),
        "effort max: switched"
    );
    let several = SwitchStanding::Refused {
        reason: Some("no\n  such effort".to_owned()),
    };
    assert_eq!(
        said(several, SessionStatus::Idle),
        "effort max: not switched, Claude Code said \"no such effort\""
    );
}

#[test]
fn the_app_is_told_by_the_part_that_is_not_in_force() {
    use SwitchStanding::{
        Already, Asked, Done, LeftOut, NoFast, NotOffered, Overridden, Unanswered, Waiting,
    };
    let part = |standing: SwitchStanding| SwitchPart {
        value: "x".to_owned(),
        standing,
    };
    let refused = || SwitchStanding::Refused {
        reason: Some("no".to_owned()),
    };
    let table = [
        (Some(Done), Some(Done), Outcome::Switched, None),
        (Some(Already), Some(Done), Outcome::Switched, None),
        (Some(Done), None, Outcome::Switched, None),
        (Some(Already), Some(Already), Outcome::Already, None),
        (Some(Waiting), Some(Waiting), Outcome::Waiting, None),
        (Some(Done), Some(Asked), Outcome::Waiting, None),
        // Said once it is over, though one part failed already.
        (Some(Waiting), Some(NotOffered), Outcome::Waiting, None),
        (
            Some(Done),
            Some(NotOffered),
            Outcome::ModelOnly,
            Some(Reason::EffortNotOffered),
        ),
        (
            Some(NotOffered),
            Some(LeftOut),
            Outcome::Failed,
            Some(Reason::ModelNotOffered),
        ),
        (
            Some(NoFast),
            Some(LeftOut),
            Outcome::Failed,
            Some(Reason::NoFast),
        ),
        (
            Some(refused()),
            Some(LeftOut),
            Outcome::Failed,
            Some(Reason::Refused),
        ),
        (
            None,
            Some(refused()),
            Outcome::Failed,
            Some(Reason::Refused),
        ),
        (
            Some(Unanswered),
            Some(LeftOut),
            Outcome::Failed,
            Some(Reason::Unanswered),
        ),
        (
            Some(Already),
            Some(Overridden),
            Outcome::ModelOnly,
            Some(Reason::Overridden),
        ),
    ];
    for (model, effort, outcome, reason) in table {
        let name = format!("{model:?} {effort:?}");
        let is_quoted = reason == Some(Reason::Refused);
        let report = SwitchReport {
            model: model.map(part),
            effort: effort.map(part),
        };
        let row = outcome_of("s".to_owned(), "T".to_owned(), Some(&report));
        assert_eq!((row.outcome, row.reason), (outcome, reason), "{name}");
        assert_eq!(row.said.as_deref(), is_quoted.then_some("no"), "{name}");
    }
    let closed = outcome_of("s".to_owned(), "T".to_owned(), None);
    assert_eq!((closed.outcome, closed.reason), (Outcome::Closed, None));
}

#[test]
fn a_model_goes_by_its_menu_name_its_full_name_or_what_a_person_calls_it() {
    let own = own(Some("claude-opus-5-5"));
    for asked in ["opus", "Opus", "claude-opus-5-6", "opus 5.6"] {
        let found = find_model(asked, &own);
        assert_eq!(found, Some(("opus".to_owned(), true)), "{asked}");
    }
    assert_eq!(
        find_model("best of all", &own),
        Some(("best".to_owned(), true))
    );
    // What the conversation runs on itself, which its menu does not list.
    assert_eq!(
        find_model("claude-opus-5-5", &own),
        Some(("claude-opus-5-5".to_owned(), false))
    );
    // With the long context only where the conversation has it so itself.
    for asked in ["opus[1m]", "fable", "claude-opus-5", "--model", ""] {
        assert_eq!(find_model(asked, &own), None, "{asked}");
    }
    let long = self::own(Some("opus[1m]"));
    assert_eq!(
        find_model("opus[1m]", &long),
        Some(("opus[1m]".to_owned(), true))
    );
}

#[test]
fn models_are_named_to_claude_as_a_person_calls_them() {
    let menu = own(None).controls.models;
    for (model, name) in [
        ("opus", "Opus 5.6"),
        ("opus[1m]", "Opus 5.6 (1M context)"),
        ("claude-opus-5-5", "Opus 5.5"),
        ("best", "Best"),
        ("claude-9000", "claude-9000"),
    ] {
        assert_eq!(name_of(model, &menu), name, "{model}");
    }
}

#[test]
fn an_effort_goes_by_the_clis_word_or_the_menus() {
    let own = own(None);
    assert_eq!(find_effort("XHIGH", &own).as_deref(), Ok("xhigh"));
    assert_eq!(find_effort("Extra", &own).as_deref(), Ok("xhigh"));
    assert_eq!(find_effort("max", &own).as_deref(), Ok("max"));
    let words = "Not switched: \"high\" is no effort the models here take. They take low, xhigh, \
                 max.";
    assert_eq!(find_effort("high", &own), Err(words.to_owned()));
    // As long as no list is known, any word that may be one is Claude Code's to judge.
    let unknown = RunsWith::default();
    assert_eq!(find_effort("high", &unknown).as_deref(), Ok("high"));
    for wrong in ["auto", "ultracode", "--x", "very high"] {
        let said = find_effort(wrong, &unknown).expect_err(wrong);
        assert_eq!(said, format!("Not switched: \"{wrong}\" is no effort."));
    }
}

#[test]
fn what_is_refused_fits_what_the_plugin_passes_on() {
    for words in [NOTHING_NAMED, NOT_ASKED, NONE_OPEN] {
        assert!(words.starts_with("Not switched: "), "{words}");
        assert!(words.chars().count() <= MAX_DENIAL_CHARS, "{words}");
    }
    let crews = crate::chat::sub_sessions::replies::CREWS;
    assert!(crews.chars().count() <= MAX_DENIAL_CHARS, "{crews}");
    let menu = own(None).controls.models;
    assert_eq!(
        no_such_model("gpt", &menu),
        "Not switched: the model menu here has no \"gpt\". It has \"opus\" (Opus 5.6), \"haiku\" \
         (Haiku 5.5), \"best\" (Best)."
    );
    let long: Vec<ModelChoice> = (1..40)
        .map(|minor| {
            let full = format!("claude-opus-4-{minor}");
            row(&full, "Opus", None, &[])
        })
        .collect();
    let words = no_such_model(&"x".repeat(100), &long);
    assert!(words.chars().count() <= MAX_DENIAL_CHARS, "{words}");
    assert!(
        words.ends_with(" and more, which list_sessions names."),
        "{words}"
    );
    let unknown = no_such_model("opus", &[]);
    assert!(unknown.starts_with("Not switched: the model menu here has no \"opus\""));
}
