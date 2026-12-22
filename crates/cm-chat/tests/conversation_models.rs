//! What a person may pick a model and an effort of is what the daemon read of the account's
//! Claude Code: there from the start in every conversation, kept as long as it lives, changed
//! while it runs. Nothing is ever typed to learn it, and no name or level is this app's own.

mod support;

use cm_chat::conversation::{
    CommandRefused, Config, DialogOption, Fact, Input, Observation, PersonMessages, TerminalDialog,
};
use cm_chat_proto::{ChatControls, ChatEventBody, ModelChoice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::entered;
use support::{Harness, NEXT_SESSION, chat_ref, event, turn_start};

fn choice(id: &str, model: &str, efforts: &[&str]) -> ModelChoice {
    ModelChoice {
        id: id.to_owned(),
        label: id.to_owned(),
        model: Some(model.to_owned()),
        efforts: Some(efforts.iter().map(|level| (*level).to_owned()).collect()),
        ..ModelChoice::default()
    }
}

/// A list with a model and a level that came out after this app, one that takes no effort and
/// an earlier one.
fn offered() -> Vec<ModelChoice> {
    vec![
        choice("default", "claude-opus-6", &["low", "high", "ultra"]),
        choice("claude-opus-6", "claude-opus-6", &["low", "high", "ultra"]),
        choice("haiku", "claude-haiku-6", &[]),
        ModelChoice {
            is_older: true,
            ..choice("claude-opus-5-6", "claude-opus-5-6", &["low", "max"])
        },
    ]
}

fn config() -> Config {
    Config {
        models: offered(),
        ..support::config()
    }
}

fn started() -> Harness {
    let mut harness = Harness::with(config());
    harness.lines(vec![support::ready(), support::hello()]);
    harness
}

fn controls(harness: &Harness) -> ChatControls {
    harness.viewer().controls.expect("controls")
}

/// The CLI's answer to the last `/model` or `/effort`, or its word of a switch made elsewhere.
fn says_model(harness: &mut Harness, model: &str) {
    let asked = harness.sent("switch_model").last().cloned();
    let request_id = asked.map_or(Value::Null, |asked| asked["requestId"].clone());
    harness.line(event(
        json!({ "kind": "model", "requestId": request_id, "model": model, "text": "" }),
    ));
}

fn set_model(harness: &mut Harness, model: &str) {
    let taken = harness.command("m", json!({ "kind": "setModel", "model": model }));
    assert!(taken.is_ok(), "{model}: {taken:?}");
    assert_eq!(
        harness.sent("switch_model").last().expect("a switch")["model"],
        model
    );
}

#[test]
fn offers_the_accounts_models_from_the_start_and_types_nothing_for_them() {
    let kinds = [
        (
            "new",
            Config {
                is_resumed: false,
                ..config()
            },
        ),
        ("resumed", config()),
        (
            "forked",
            Config {
                is_fork: true,
                ..config()
            },
        ),
        (
            "a crew's",
            Config {
                is_resumed: false,
                person: PersonMessages::AtOnce,
                ..config()
            },
        ),
    ];
    for (name, config) in kinds {
        let mut harness = Harness::with(config);
        assert_eq!(controls(&harness).models, offered(), "{name}");
        harness.lines(vec![support::ready(), support::hello()]);
        assert_eq!(
            harness.send("k1", "hello").ok(),
            Some(cm_chat_proto::ChatCommandResult::Done),
            "{name}"
        );
        assert_eq!(
            entered(&harness),
            ["hello"],
            "{name}: nothing goes before it"
        );
        let mut idle = started();
        idle.advance(60_000);
        assert!(idle.typed().is_empty(), "{name}: {:?}", idle.typed());
        assert_eq!(controls(&harness).models, offered(), "{name}");
    }
}

/// What a moment of a conversation is called, and one that stands there.
type Moment = (&'static str, fn() -> Harness);

#[test]
fn takes_a_changed_list_whenever_it_comes_and_says_nothing_of_the_same_one() {
    let newer = vec![choice("sonata", "claude-sonata-7", &["low", "xxhigh"])];
    let moments: [Moment; 3] = [
        ("before hello", || Harness::with(config())),
        ("idle", started),
        ("during a turn", || {
            let mut harness = started();
            harness.line(turn_start("t"));
            harness
        }),
    ];
    for (name, at) in moments {
        let mut harness = at();
        assert_eq!(harness.input(Input::Models(offered())), 0, "{name}");
        assert_eq!(harness.input(Input::Models(newer.clone())), 1, "{name}");
        let shown = controls(&harness);
        assert_eq!(shown.models, newer, "{name}");
        assert_eq!(shown.efforts, ["low", "xxhigh"], "{name}");
        assert!(
            harness.items().is_empty() && harness.typed().is_empty(),
            "{name}"
        );
    }
    let mut ended = started();
    ended.fact(Fact::ProgramExited { is_failure: false });
    assert_eq!(
        ended.input(Input::Models(newer)),
        0,
        "the end is the log's last word"
    );
}

#[test]
fn keeps_the_list_when_claude_starts_again_and_when_the_conversation_is_cleared() {
    let mut restarted = started();
    restarted.input(Input::Restart);
    restarted.fact(Fact::ProgramExited { is_failure: false });
    restarted.line(support::hello());
    assert_eq!(controls(&restarted).models, offered());
    let newer = vec![choice("sonata", "claude-sonata-7", &["low"])];
    for (changed, expected) in [(None, offered()), (Some(newer.clone()), newer)] {
        let mut harness = started();
        harness.line(event(
            json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
        ));
        // The conversation that goes on takes it before it has a name.
        if let Some(changed) = changed {
            harness.input(Input::Models(changed));
        }
        harness.line(event(
            json!({ "kind": "turn_start", "turn": "t", "session": NEXT_SESSION }),
        ));
        assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
        assert_eq!(controls(&harness).models, expected);
        let (_, events) = harness.cleared.pop().expect("a cleared conversation");
        let is_end = |body: &ChatEventBody| matches!(body, ChatEventBody::Cleared { .. });
        assert!(events.last().is_some_and(|event| is_end(&event.body)));
    }
}

/// `claude-opus-6` and its level `ultra` are names this app has never heard of.
#[test]
fn picks_a_model_and_a_level_that_came_out_after_this_app() {
    let mut harness = started();
    set_model(&mut harness, "claude-opus-6");
    says_model(&mut harness, "claude-opus-6[1m]");
    let shown = controls(&harness);
    assert_eq!(shown.picked_model.as_deref(), Some("claude-opus-6"));
    assert_eq!(shown.efforts, ["low", "high", "ultra"]);
    let taken = harness.command("e", json!({ "kind": "setEffort", "level": "ultra" }));
    assert!(taken.is_ok(), "{taken:?}");
    let asked = harness.sent("switch_effort").pop().expect("a switch");
    assert_eq!(asked["level"], "ultra");
    harness.screen(Observation::Dialog(Some(TerminalDialog {
        title: "Change effort level?".to_owned(),
        options: vec![
            DialogOption {
                number: 1,
                text: "Yes, switch to ultra".to_owned(),
            },
            DialogOption {
                number: 2,
                text: "No, go back".to_owned(),
            },
        ],
    })));
    assert_eq!(harness.typed(), ["1"], "the CLI's own confirmation of it");
    harness.line(event(
        json!({ "kind": "effort", "requestId": asked["requestId"], "level": "ultra", "text": "" }),
    ));
    let shown = controls(&harness);
    assert_eq!(
        (shown.effort.as_deref(), shown.switching),
        (Some("ultra"), None)
    );
}

#[test]
fn takes_a_listed_id_for_the_model_its_row_names() {
    for (id, runs, is_picked) in [
        ("default", "claude-opus-6", true),
        ("haiku", "claude-haiku-6", true),
        ("claude-opus-5-6", "claude-opus-5-6", true),
        ("default", "claude-haiku-6", false),
        ("claude-opus-5-6", "claude-opus-6", false),
    ] {
        let mut harness = started();
        set_model(&mut harness, id);
        says_model(&mut harness, runs);
        let shown = controls(&harness);
        assert_eq!(shown.picked_model.is_some(), is_picked, "{id} runs {runs}");
        assert_eq!(
            (shown.model.as_deref(), shown.switching),
            (Some(runs), None)
        );
    }
}

#[test]
fn offers_the_efforts_of_the_model_that_runs_and_none_for_one_that_takes_none() {
    let mut harness = started();
    for (model, efforts) in [
        ("claude-haiku-6", &[] as &[&str]),
        ("claude-opus-5-6", &["low", "max"]),
        ("claude-opus-6", &["low", "high", "ultra"]),
        // Not listed: whatever any of them takes.
        ("claude-sonata-7", &["low", "high", "ultra", "max"]),
    ] {
        harness.line(event(
            json!({ "kind": "step", "model": model, "effort": null }),
        ));
        assert_eq!(controls(&harness).efforts, efforts, "{model}");
    }
}

/// The person may change the model and the effort one after the other, the effort first.
#[test]
fn takes_a_level_any_listed_model_takes_and_no_other() {
    let mut harness = started();
    harness.line(event(
        json!({ "kind": "step", "model": "claude-haiku-6", "effort": null }),
    ));
    set_model(&mut harness, "claude-opus-6");
    let taken = harness.command("e1", json!({ "kind": "setEffort", "level": "ultra" }));
    assert!(taken.is_ok(), "{taken:?}");
    let refused = harness.command("e2", json!({ "kind": "setEffort", "level": "xhigh" }));
    assert!(
        matches!(refused, Err(CommandRefused::NotOffered)),
        "{refused:?}"
    );
    let mut plain = Harness::with(Config {
        models: vec![choice("haiku", "claude-haiku-6", &[])],
        ..support::config()
    });
    plain.lines(vec![support::ready(), support::hello()]);
    plain.line(event(
        json!({ "kind": "step", "model": "claude-haiku-6", "effort": null }),
    ));
    let refused = plain.command("e", json!({ "kind": "setEffort", "level": "low" }));
    assert!(
        matches!(refused, Err(CommandRefused::NotOffered)),
        "{refused:?}"
    );
}
