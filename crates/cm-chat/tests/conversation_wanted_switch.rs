//! A switch of the model and the effort asked for by the conversation this one was opened from:
//! when it goes, what of it goes, and what goes before it.

mod support;

use cm_chat::conversation::{
    CommandOutcome, CommandRefused, Config, DialogOption, Fact, Input, Observation, Request,
    SwitchReport, SwitchStanding, TerminalDialog, WaitingMessage, WantedSwitch,
};
use cm_chat_proto::limits::MAX_QUEUE;
use cm_chat_proto::{CannotSend, ChatCommandResult, ModelChoice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, queue_texts, queued};
use support::{Harness, NEXT_SESSION, event, hello, permission, ready, turn_end, turn_start, user};

use SwitchStanding::{
    Already, Asked, Done, LeftOut, NoFast, NotOffered, Overridden, Unanswered, Waiting,
};

const EVERY: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const TAKEN: &str = "Set model to it and saved as your default for new sessions";

fn row(id: &str, model: &str, efforts: &[&str], has_fast: bool) -> ModelChoice {
    ModelChoice {
        id: id.to_owned(),
        label: id.to_owned(),
        model: Some(model.to_owned()),
        efforts: Some(efforts.iter().map(|level| (*level).to_owned()).collect()),
        has_fast: Some(has_fast),
        ..ModelChoice::default()
    }
}

fn config() -> Config {
    Config {
        models: vec![
            row("opus", "claude-opus-5-6", &EVERY, true),
            row("sonnet", "claude-sonnet-5-6", &EVERY[..3], false),
            row("haiku", "claude-haiku-5-5", &[], false),
        ],
        effort: Some("high".to_owned()),
        ..support::config()
    }
}

/// Idle, on Opus 5.5 at `high`: an earlier model of the family `opus` stands for.
fn started() -> Harness {
    let mut harness = Harness::with(config());
    harness.lines(vec![ready(), on_opus_5_5()]);
    harness.requests.clear();
    harness
}

fn on_opus_5_5() -> Value {
    let mut said = hello();
    said["model"] = json!("claude-opus-5-5");
    said
}

fn working() -> Harness {
    let mut harness = started();
    harness.lines(vec![user("one"), turn_start("t1")]);
    harness
}

fn wanted(model: Option<&str>, effort: Option<&str>) -> WantedSwitch {
    WantedSwitch {
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        is_from_menu: false,
    }
}

/// The same, for a model that the asker's own menu lists.
fn from_menu(model: &str, effort: Option<&str>) -> WantedSwitch {
    WantedSwitch {
        is_from_menu: true,
        ..wanted(Some(model), effort)
    }
}

fn ask(harness: &mut Harness, model: Option<&str>, effort: Option<&str>) -> CommandOutcome {
    harness.input(Input::SwitchWhenIdle(wanted(model, effort)));
    harness.replies.pop().expect("a reply")
}

fn report(harness: &Harness) -> SwitchReport {
    harness
        .conversation
        .switch_report()
        .expect("a switch was asked for")
        .clone()
}

/// How far the model and the effort came; none for one that was not asked for.
fn standing(harness: &Harness) -> (Option<SwitchStanding>, Option<SwitchStanding>) {
    let report = report(harness);
    (
        report.model.map(|part| part.standing),
        report.effort.map(|part| part.standing),
    )
}

fn refused(words: &str) -> SwitchStanding {
    SwitchStanding::Refused {
        reason: Some(words.to_owned()),
    }
}

/// The switches the CLI was asked for, in order: `/model` and `/effort` with their word.
fn asked(harness: &Harness) -> Vec<String> {
    let commands = harness.requests.iter().filter_map(|request| match request {
        Request::Bridge(command) => {
            serde_json::from_str::<Value>(&command.encode().expect("encodes")).ok()
        }
        _ => None,
    });
    commands
        .filter_map(|command| match command["type"].as_str()? {
            "switch_model" => Some(format!("/model {}", command["model"].as_str()?)),
            "switch_effort" => Some(format!("/effort {}", command["level"].as_str()?)),
            _ => None,
        })
        .collect()
}

fn request_id(harness: &Harness, kind: &str) -> Value {
    harness.sent(kind).last().expect("a switch")["requestId"].clone()
}

/// What the plugin tells of a `/model` that took: the switch itself, then the answer.
fn model_taken(harness: &mut Harness, model: &str) {
    let request_id = request_id(harness, "switch_model");
    harness.lines(vec![
        event(json!({ "kind": "model", "requestId": null, "model": model, "text": "" })),
        event(json!({
            "kind": "model", "requestId": request_id, "model": model, "isCacheWarm": true,
            "text": TAKEN,
        })),
    ]);
}

fn model_refused(harness: &mut Harness, stays: &str, words: &str) {
    let request_id = request_id(harness, "switch_model");
    harness.line(event(
        json!({ "kind": "model", "requestId": request_id, "model": stays, "text": words }),
    ));
}

fn effort_answered(harness: &mut Harness, level: Option<&str>, words: &str) {
    let request_id = request_id(harness, "switch_effort");
    if level.is_some() {
        harness.line(event(
            json!({ "kind": "effort", "requestId": null, "level": level, "text": "" }),
        ));
    }
    harness.line(event(
        json!({ "kind": "effort", "requestId": request_id, "level": level, "text": words }),
    ));
}

/// The CLI's own queue had its moment after a turn.
fn rested(harness: &mut Harness) {
    harness.advance(300);
}

fn runs_on(harness: &Harness) -> (Option<String>, Option<String>) {
    let controls = harness.viewer().controls.expect("controls");
    (controls.model, controls.effort)
}

#[test]
fn an_idle_conversation_switches_at_once_the_effort_once_the_model_is_in_force() {
    let mut harness = started();
    assert_eq!(
        ask(&mut harness, Some("opus"), Some("xhigh")).ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(asked(&harness), ["/model opus"]);
    assert_eq!(standing(&harness), (Some(Asked), Some(Waiting)));
    assert!(harness.conversation.is_switch_under_way());

    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(asked(&harness), ["/model opus", "/effort xhigh"]);
    assert_eq!(standing(&harness), (Some(Done), Some(Asked)));

    effort_answered(&mut harness, Some("xhigh"), "");
    assert_eq!(standing(&harness), (Some(Done), Some(Done)));
    assert!(!harness.conversation.is_switch_under_way());
    assert_eq!(harness.conversation.switch_to_keep(), None);
    assert_eq!(
        runs_on(&harness),
        (Some("claude-opus-5-6".into()), Some("xhigh".into()))
    );
    assert_eq!(harness.conversation.picked_model(), Some("opus"));
    assert_eq!(harness.conversation.take_failed_switch(), None);
}

#[test]
fn either_goes_alone() {
    let mut harness = started();
    ask(&mut harness, Some("sonnet"), None).ok();
    model_taken(&mut harness, "claude-sonnet-5-6");
    assert_eq!(standing(&harness), (Some(Done), None));
    ask(&mut harness, None, Some("low")).ok();
    effort_answered(&mut harness, Some("low"), "");
    assert_eq!(standing(&harness), (None, Some(Done)));
    assert_eq!(asked(&harness), ["/model sonnet", "/effort low"]);
}

#[test]
fn a_turn_is_not_cut_short_and_the_next_message_waits_for_the_switch() {
    let mut harness = working();
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    harness.send("k2", "two").ok();
    harness.advance(60_000);
    assert!(asked(&harness).is_empty(), "the turn goes on as it was");
    assert_eq!(standing(&harness), (Some(Waiting), Some(Waiting)));
    assert!(!harness.conversation.is_switch_under_way());

    harness.line(turn_end("t1", "answer"));
    rested(&mut harness);
    assert_eq!(asked(&harness), ["/model opus"]);
    assert!(entered(&harness).is_empty());
    assert_eq!(queue_texts(&harness), [queued("two")]);
    // Said while the CLI switches: behind what waited.
    harness.send("k3", "three").ok();
    model_taken(&mut harness, "claude-opus-5-6");
    assert!(entered(&harness).is_empty(), "the effort is yet to come");
    effort_answered(&mut harness, Some("xhigh"), "");
    assert_eq!(entered(&harness), ["two\n\nthree"]);
    assert_eq!(standing(&harness), (Some(Done), Some(Done)));
}

#[test]
fn a_message_sent_to_an_idle_conversation_waits_for_a_switch_on_its_way() {
    let mut harness = started();
    ask(&mut harness, Some("opus"), None).ok();
    for (key, text, position) in [("k1", "one", 1), ("k2", "/review", 2)] {
        assert_eq!(
            harness.send(key, text).ok(),
            Some(ChatCommandResult::Queued { position }),
            "{text}"
        );
    }
    assert!(entered(&harness).is_empty());
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(entered(&harness), ["one"]);
    assert_eq!(queue_texts(&harness), [queued("/review")]);
}

#[test]
fn waits_while_a_card_a_dialog_or_a_compaction_is_in_its_way() {
    // An approval belongs to the turn that asks for it.
    let mut harness = working();
    harness.line(permission("p1"));
    ask(&mut harness, Some("opus"), None).ok();
    harness.advance(120_000);
    assert!(asked(&harness).is_empty());

    let mut harness = started();
    let dialog = TerminalDialog {
        title: "Something of the CLI's".to_owned(),
        options: vec![DialogOption {
            number: 1,
            text: "Yes".to_owned(),
        }],
    };
    harness.screen(Observation::Dialog(Some(dialog)));
    ask(&mut harness, Some("opus"), None).ok();
    assert!(asked(&harness).is_empty());
    harness.screen(Observation::Dialog(None));
    assert_eq!(asked(&harness), ["/model opus"]);

    let mut harness = started();
    let compacts = |is_on: bool| event(json!({ "kind": "compact", "isOn": is_on }));
    harness.line(compacts(true));
    ask(&mut harness, Some("opus"), None).ok();
    assert!(asked(&harness).is_empty());
    harness.line(compacts(false));
    assert_eq!(asked(&harness), ["/model opus"]);
}

#[test]
fn a_conversation_that_starts_switches_before_its_first_message() {
    let mut harness = Harness::with(config());
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    let first = WaitingMessage {
        key: "first".to_owned(),
        text: "Begin.".to_owned(),
        images: Vec::new(),
        is_held: false,
    };
    let now = support::at(harness.now);
    let effects = harness.conversation.restore(now, vec![first], None, false);
    assert!(effects.requests.is_empty());
    harness.line(ready());
    assert!(asked(&harness).is_empty());
    harness.line(on_opus_5_5());
    assert_eq!(asked(&harness), ["/model opus"]);
    assert!(entered(&harness).is_empty());
    model_taken(&mut harness, "claude-opus-5-6");
    effort_answered(&mut harness, Some("xhigh"), "");
    assert_eq!(entered(&harness), ["Begin."]);
}

#[test]
fn what_is_so_already_is_left_alone() {
    let mut harness = started();
    harness.line(event(
        json!({ "kind": "step", "model": "claude-opus-5-6", "effort": "xhigh" }),
    ));
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    assert_eq!(standing(&harness), (Some(Already), Some(Already)));
    // The effort alone differs: the model is not asked for again.
    ask(&mut harness, Some("claude-opus-5-6"), Some("max")).ok();
    assert_eq!(asked(&harness), ["/effort max"]);
    effort_answered(&mut harness, Some("max"), "");
    assert_eq!(standing(&harness), (Some(Already), Some(Done)));
    // Known at once during a turn too: nothing waits for its end.
    harness.line(turn_start("t1"));
    ask(&mut harness, Some("opus"), None).ok();
    assert_eq!(standing(&harness), (Some(Already), None));
    assert_eq!(harness.conversation.switch_to_keep(), None);
}

/// Opus 5.5 is an `opus` by its name, and not the one `opus` stands for now.
#[test]
fn an_earlier_model_of_the_family_is_not_what_was_asked_for() {
    let mut harness = started();
    assert_eq!(runs_on(&harness).0.as_deref(), Some("claude-opus-5-5"));
    ask(&mut harness, Some("opus"), None).ok();
    assert_eq!(asked(&harness), ["/model opus"]);
    model_refused(&mut harness, "claude-opus-5-5", "model not changed");
    assert_eq!(standing(&harness).0, Some(refused("model not changed")));
    assert_eq!(asked(&harness), ["/model opus"]);
}

/// A `claude` that runs since before an update has aliases older than the list of models.
#[test]
fn an_alias_that_stands_for_an_earlier_model_there_goes_again_by_its_full_name() {
    let mut harness = started();
    harness.line(event(
        json!({ "kind": "model", "requestId": null, "model": "claude-sonnet-5-5", "text": "" }),
    ));
    harness.requests.clear();
    ask(&mut harness, Some("opus[1m]"), Some("low")).ok();
    model_taken(&mut harness, "claude-opus-5-5");
    let again = ["/model opus[1m]", "/model claude-opus-5-6[1m]"];
    assert_eq!(asked(&harness), again);
    assert_eq!(standing(&harness), (Some(Asked), Some(Waiting)));
    harness.send("k2", "two").ok();
    assert!(entered(&harness).is_empty(), "nothing goes in between");
    model_taken(&mut harness, "claude-opus-5-6[1m]");
    assert_eq!(asked(&harness), [again[0], again[1], "/effort low"]);
    effort_answered(&mut harness, Some("low"), "");
    assert_eq!(standing(&harness), (Some(Done), Some(Done)));

    // One that knows neither is asked no third time.
    let mut harness = started();
    ask(&mut harness, Some("opus"), None).ok();
    model_taken(&mut harness, "claude-opus-5-5");
    model_taken(&mut harness, "claude-opus-5-5");
    assert_eq!(asked(&harness), ["/model opus", "/model claude-opus-5-6"]);
    assert_eq!(standing(&harness).0, Some(refused(TAKEN)));

    // An answer that comes after it was given up asks for nothing more.
    let mut harness = started();
    ask(&mut harness, Some("opus"), None).ok();
    harness.advance(30_000);
    assert_eq!(standing(&harness).0, Some(Unanswered));
    model_taken(&mut harness, "claude-opus-5-5");
    assert_eq!(asked(&harness), ["/model opus"]);
    assert_eq!(standing(&harness).0, Some(refused(TAKEN)));
}

#[test]
fn an_effort_the_model_does_not_take_is_said_and_none_is_chosen_instead() {
    for (model, level) in [("haiku", "low"), ("sonnet", "xhigh")] {
        let full = format!("claude-{model}-5-6");
        let full = full.replace("haiku-5-6", "haiku-5-5");
        // Said at once, before the model is asked for or a turn is over.
        let mut harness = working();
        ask(&mut harness, Some(model), Some(level)).ok();
        assert_eq!(standing(&harness), (Some(Waiting), Some(NotOffered)));
        harness.line(turn_end("t1", "answer"));
        rested(&mut harness);
        model_taken(&mut harness, &full);
        assert_eq!(standing(&harness), (Some(Done), Some(NotOffered)));
        assert_eq!(asked(&harness), [format!("/model {model}")]);
    }
}

#[test]
fn fast_mode_keeps_a_model_without_it_out() {
    let fast = |is_on: bool| event(json!({ "kind": "modes", "fast": is_on, "outputStyles": [] }));
    let mut harness = started();
    harness.line(fast(true));
    ask(&mut harness, Some("sonnet"), Some("low")).ok();
    assert_eq!(standing(&harness), (Some(NoFast), Some(LeftOut)));
    assert!(asked(&harness).is_empty());
    ask(&mut harness, Some("opus"), None).ok();
    assert_eq!(asked(&harness), ["/model opus"], "this one has it");

    // Turned on while the switch waits.
    let mut harness = working();
    ask(&mut harness, Some("sonnet"), None).ok();
    assert_eq!(standing(&harness).0, Some(Waiting));
    harness.lines(vec![fast(true), turn_end("t1", "answer")]);
    rested(&mut harness);
    assert_eq!(standing(&harness).0, Some(NoFast));
    assert!(asked(&harness).is_empty());
}

#[test]
fn what_the_person_chooses_here_counts() {
    type Chosen = (&'static str, fn(&mut Harness));
    let chosen: [Chosen; 5] = [
        ("typed in the chat", |harness| {
            harness.send("p", "/model sonnet").ok();
        }),
        ("an effort typed in the chat", |harness| {
            harness.send("p", "/effort low").ok();
        }),
        ("typed in the terminal", |harness| {
            harness.line(event(json!({
                "kind": "model", "requestId": null, "model": "claude-sonnet-5-6", "text": "",
            })));
        }),
        ("an effort typed in the terminal", |harness| {
            harness.line(event(
                json!({ "kind": "effort", "requestId": null, "level": "low", "text": "" }),
            ));
        }),
        ("ultracode", |harness| {
            let action = json!({ "kind": "setUltracode", "isOn": true });
            harness.desktop_command("p", action).expect("taken");
        }),
    ];
    for (name, choose) in chosen {
        let mut harness = working();
        ask(&mut harness, Some("opus"), Some("xhigh")).ok();
        choose(&mut harness);
        assert_eq!(
            standing(&harness),
            (Some(Overridden), Some(Overridden)),
            "{name}"
        );
        harness.line(turn_end("t1", "answer"));
        rested(&mut harness);
        assert!(asked(&harness).is_empty(), "{name}");
        assert_eq!(harness.conversation.switch_to_keep(), None, "{name}");
        // It is no failure of the switch.
        assert_eq!(harness.conversation.take_failed_switch(), None, "{name}");
    }
}

/// Picked in the menu while something else than a turn kept the switch waiting.
#[test]
fn a_pick_in_the_menu_counts_once_it_was_taken() {
    let mut harness = working();
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    let pick = json!({ "kind": "setModel", "model": "sonnet" });
    let refused = harness.command("p1", pick.clone());
    assert!(matches!(refused, Err(CommandRefused::Working)));
    assert_eq!(standing(&harness), (Some(Waiting), Some(Waiting)));

    harness.line(turn_end("t1", "answer"));
    assert!(harness.command("p2", pick).is_ok());
    rested(&mut harness);
    assert_eq!(asked(&harness), ["/model sonnet"]);
    model_taken(&mut harness, "claude-sonnet-5-6");
    assert_eq!(asked(&harness), ["/model sonnet"]);
    assert_eq!(standing(&harness), (Some(Overridden), Some(Overridden)));
}

#[test]
fn a_choice_typed_here_goes_at_once_but_after_what_the_cli_has_already() {
    let mut harness = working();
    ask(&mut harness, Some("opus"), None).ok();
    harness.line(turn_end("t1", "answer"));
    let typed = harness.send("p", "/model haiku").ok();
    assert_eq!(typed, Some(ChatCommandResult::Done));
    assert_eq!(entered(&harness), ["/model haiku"]);
    assert_eq!(standing(&harness).0, Some(Overridden));
    rested(&mut harness);
    assert!(asked(&harness).is_empty());

    let mut harness = started();
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    let typed = harness.send("p", "/model haiku").ok();
    assert_eq!(typed, Some(ChatCommandResult::Queued { position: 1 }));
    assert_eq!(standing(&harness), (Some(Asked), Some(Overridden)));
    assert!(entered(&harness).is_empty());
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(entered(&harness), ["/model haiku"]);
    assert_eq!(asked(&harness), ["/model opus"], "the effort is void");
}

#[test]
fn a_choice_that_is_turned_away_leaves_the_switch_waiting() {
    let mut full = working();
    for index in 0..MAX_QUEUE {
        full.send(&format!("k{index}"), "more").ok();
    }
    let mut asking = working();
    asking.line(event(
        json!({ "kind": "attention", "reason": "permission", "message": "", "skipped": false }),
    ));
    for (mut harness, reason) in [
        (full, CannotSend::QueueFull),
        (asking, CannotSend::InTerminal),
    ] {
        ask(&mut harness, Some("opus"), None).ok();
        let refused = harness.send("p", "/model haiku");
        assert!(
            matches!(refused, Err(CommandRefused::Busy(why)) if why == reason),
            "{refused:?}"
        );
        assert_eq!(standing(&harness).0, Some(Waiting), "{reason:?}");
        harness.line(turn_end("t1", "answer"));
        rested(&mut harness);
        assert_eq!(asked(&harness), ["/model opus"], "{reason:?}");
    }
}

/// What the person typed into the terminal during the turn runs as it ends, and is told of then.
#[test]
fn the_clis_own_queue_goes_first_after_a_turn() {
    let mut harness = working();
    harness.send("k2", "two").ok();
    ask(&mut harness, Some("opus"), None).ok();
    harness.line(turn_end("t1", "answer"));
    assert!(asked(&harness).is_empty() && entered(&harness).is_empty());
    assert!(harness.conversation.is_switch_under_way());
    harness.line(event(
        json!({ "kind": "model", "requestId": null, "model": "claude-sonnet-5-6", "text": "" }),
    ));
    rested(&mut harness);
    assert!(asked(&harness).is_empty());
    assert_eq!(entered(&harness), ["two"]);

    // Or a message typed there: its turn is not cut short either.
    let mut harness = working();
    ask(&mut harness, Some("opus"), None).ok();
    harness.lines(vec![turn_end("t1", "answer"), turn_start("t2")]);
    rested(&mut harness);
    assert!(asked(&harness).is_empty());
    harness.line(turn_end("t2", "answer"));
    rested(&mut harness);
    assert_eq!(asked(&harness), ["/model opus"]);
}

#[test]
fn a_clock_set_back_after_the_turn_does_not_keep_the_switch_waiting() {
    let mut harness = working();
    harness.send("k2", "two").ok();
    ask(&mut harness, Some("opus"), None).ok();
    harness.line(turn_end("t1", "answer"));
    let rest = harness.requests.iter().find_map(|request| match request {
        Request::StartTimer { timer, after_ms } if *after_ms == 300 => Some(*timer),
        _ => None,
    });
    harness.now -= 3_600_000;
    harness.input(Input::Timer(rest.expect("the rest's timer")));
    assert_eq!(asked(&harness), ["/model opus"]);
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(entered(&harness), ["two"]);
}

#[test]
fn a_model_the_cli_falls_back_to_is_nobodys_choice() {
    let mut harness = working();
    ask(&mut harness, Some("opus"), None).ok();
    harness.line(event(json!({
        "kind": "model", "requestId": null, "model": "claude-sonnet-5-6", "text": "", "isAuto": true,
    })));
    assert_eq!(standing(&harness).0, Some(Waiting));
    harness.line(turn_end("t1", "answer"));
    rested(&mut harness);
    assert_eq!(asked(&harness), ["/model opus"]);
}

#[test]
fn the_later_of_two_requests_counts_part_by_part() {
    let mut harness = working();
    ask(&mut harness, Some("sonnet"), Some("low")).ok();
    ask(&mut harness, Some("opus"), None).ok();
    ask(&mut harness, None, Some("max")).ok();
    let values = report(&harness);
    assert_eq!(values.model.map(|part| part.value).as_deref(), Some("opus"));
    assert_eq!(values.effort.map(|part| part.value).as_deref(), Some("max"));
    harness.line(turn_end("t1", "answer"));
    rested(&mut harness);
    model_taken(&mut harness, "claude-opus-5-6");
    effort_answered(&mut harness, Some("max"), "");
    assert_eq!(asked(&harness), ["/model opus", "/effort max"]);

    // The first is on its way: its answer settles nothing of the second.
    let mut harness = started();
    ask(&mut harness, Some("sonnet"), None).ok();
    ask(&mut harness, Some("opus"), None).ok();
    assert_eq!(standing(&harness).0, Some(Waiting));
    model_taken(&mut harness, "claude-sonnet-5-6");
    assert_eq!(asked(&harness), ["/model sonnet", "/model opus"]);
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(standing(&harness).0, Some(Done));
}

#[test]
fn a_refusal_is_told_once_and_holds_nothing_up() {
    let mut harness = working();
    harness.send("k2", "two").ok();
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    assert_eq!(harness.conversation.take_failed_switch(), None);
    harness.line(turn_end("t1", "answer"));
    rested(&mut harness);
    let words = "API error: 404 model opus not found · model not changed";
    model_refused(&mut harness, "claude-opus-5-5", words);
    assert_eq!(standing(&harness), (Some(refused(words)), Some(LeftOut)));
    assert_eq!(asked(&harness), ["/model opus"], "no effort for it either");
    assert_eq!(entered(&harness), ["two"]);
    assert!(harness.conversation.take_failed_switch().is_some());
    assert_eq!(harness.conversation.take_failed_switch(), None);

    // One whoever asked was told of already says nothing later.
    let mut harness = started();
    ask(&mut harness, None, Some("xhigh")).ok();
    effort_answered(&mut harness, None, "Unknown option");
    harness.conversation.note_switch_told();
    assert!(report(&harness).has_failed());
    assert_eq!(harness.conversation.take_failed_switch(), None);
}

#[test]
fn an_answer_that_does_not_come_is_waited_for_half_a_minute() {
    let mut harness = started();
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    harness.send("k1", "one").ok();
    harness.advance(29_000);
    assert!(entered(&harness).is_empty());
    harness.advance(1_000);
    assert_eq!(standing(&harness), (Some(Unanswered), Some(LeftOut)));
    assert_eq!(entered(&harness), ["one"]);
    // Late, but it took.
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(standing(&harness).0, Some(Done));
}

/// The CLI holds a command of the plugin's until the turn is over that began meanwhile.
#[test]
fn a_turn_that_begins_while_the_cli_is_asked_puts_the_switch_off() {
    let mut harness = started();
    ask(&mut harness, Some("opus"), None).ok();
    harness.send("k1", "one").ok();
    harness.line(turn_start("t1"));
    assert!(!harness.conversation.is_switch_under_way());
    harness.advance(95_000);
    assert_eq!(standing(&harness).0, Some(Asked));
    harness.line(turn_end("t1", "answer"));
    harness.advance(29_000);
    assert_eq!(standing(&harness).0, Some(Asked));
    assert!(
        entered(&harness).is_empty(),
        "the next turn is the switch's"
    );
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(standing(&harness).0, Some(Done));
    assert_eq!(asked(&harness), ["/model opus"]);
    assert_eq!(entered(&harness), ["one"]);
}

/// The first of two is with the CLI as a turn begins: the second goes after its answer, which is
/// no choice of the person's.
#[test]
fn a_newer_word_waits_for_the_answer_to_the_one_before() {
    let mut harness = started();
    ask(&mut harness, Some("sonnet"), None).ok();
    harness.line(turn_start("t1"));
    ask(&mut harness, Some("opus"), None).ok();
    harness.advance(95_000);
    harness.line(turn_end("t1", "answer"));
    rested(&mut harness);
    assert_eq!(asked(&harness), ["/model sonnet"]);
    model_taken(&mut harness, "claude-sonnet-5-6");
    assert_eq!(asked(&harness), ["/model sonnet", "/model opus"]);
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(standing(&harness).0, Some(Done));
}

/// As without a switch: the words stay in the person's box while the terminal asks something.
#[test]
fn a_message_the_terminal_would_not_take_is_refused_as_ever() {
    let mut harness = started();
    harness.line(event(
        json!({ "kind": "attention", "reason": "permission", "message": "", "skipped": false }),
    ));
    ask(&mut harness, Some("opus"), None).ok();
    assert!(asked(&harness).is_empty());
    let status = harness.viewer().status.expect("a status");
    assert_eq!(status.cannot_send, Some(CannotSend::InTerminal));
    let refused = harness.send("k1", "one");
    assert!(
        matches!(refused, Err(CommandRefused::Busy(CannotSend::InTerminal))),
        "{refused:?}"
    );
}

#[test]
fn a_new_claude_is_asked_again() {
    let mut harness = started();
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    harness.input(Input::Restart);
    assert_eq!(standing(&harness), (Some(Waiting), Some(Waiting)));
    harness.fact(Fact::ProgramExited { is_failure: false });
    harness.line(on_opus_5_5());
    assert_eq!(asked(&harness), ["/model opus", "/model opus"]);

    // One that starts right after a turn: once the rest after that is over.
    let mut harness = working();
    ask(&mut harness, Some("opus"), None).ok();
    harness.line(turn_end("t1", "answer"));
    harness.input(Input::Restart);
    harness.fact(Fact::ProgramExited { is_failure: false });
    harness.line(on_opus_5_5());
    rested(&mut harness);
    assert_eq!(asked(&harness), ["/model opus"]);
}

#[test]
fn goes_on_after_clear() {
    let mut harness = working();
    ask(&mut harness, Some("opus"), None).ok();
    harness.lines(vec![
        turn_end("t1", "answer"),
        event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" })),
    ]);
    assert_eq!(standing(&harness).0, Some(Waiting));
    rested(&mut harness);
    assert_eq!(asked(&harness), ["/model opus"]);
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(standing(&harness).0, Some(Done));
    harness.line(event(
        json!({ "kind": "turn_start", "turn": "t2", "session": NEXT_SESSION }),
    ));
    assert_eq!(standing(&harness).0, Some(Done));
}

#[test]
fn what_had_yet_to_go_is_kept_when_the_conversation_ends_and_taken_up_again() {
    let mut harness = working();
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    harness.fact(Fact::AccountStopping);
    let refused = ask(&mut harness, Some("sonnet"), None);
    assert!(matches!(refused, Err(CommandRefused::Ended)));
    let mut again = after_restart(&harness);
    assert_eq!(standing(&again), (Some(Waiting), Some(Waiting)));
    again.lines(vec![ready(), on_opus_5_5()]);
    assert_eq!(asked(&again), ["/model opus"]);

    // The model took before the end: the effort alone goes. Its own request never came back.
    let mut harness = started();
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    model_taken(&mut harness, "claude-opus-5-6");
    assert_eq!(standing(&harness), (Some(Done), Some(Asked)));
    harness.fact(Fact::BridgeExited);
    let mut again = after_restart(&harness);
    again.lines(vec![ready(), hello()]);
    assert_eq!(asked(&again), ["/effort xhigh"]);
    assert_eq!(standing(&again), (Some(Done), Some(Asked)));
}

#[test]
fn a_failure_nobody_heard_of_outlives_a_restart_too() {
    let mut harness = working();
    ask(&mut harness, Some("opus"), None).ok();
    harness.line(turn_end("t1", "answer"));
    rested(&mut harness);
    model_refused(&mut harness, "claude-opus-5-5", "no such model");
    let mut again = after_restart(&harness);
    again.lines(vec![ready(), on_opus_5_5()]);
    assert!(asked(&again).is_empty(), "it is not tried again");
    assert!(again.conversation.take_failed_switch().is_some());
    assert_eq!(again.conversation.switch_to_keep(), None, "told now");
}

/// Another conversation that took up what was kept of the switch, as it is written down.
fn after_restart(harness: &Harness) -> Harness {
    let kept = harness
        .conversation
        .switch_to_keep()
        .expect("something is left");
    let written = serde_json::to_string(kept).expect("serializes");
    let mut again = Harness::with(config());
    let read = serde_json::from_str(&written).expect("reads");
    again.conversation.take_up_switch(read);
    again
}

#[test]
fn tells_whether_the_next_turn_runs_on_what_somebody_wants() {
    let goes_on = |harness: &Harness, model: Option<&str>, effort: Option<&str>| {
        !harness.conversation.differs_from(&wanted(model, effort))
    };
    // Nothing is known of it yet.
    let unsaid = Harness::with(config());
    assert!(goes_on(&unsaid, Some("sonnet"), None));
    // Still starting: what it was started with.
    let starting = Harness::with(Config {
        model: Some("opus".to_owned()),
        ..config()
    });
    assert!(goes_on(&starting, Some("claude-opus-5-6"), Some("high")));
    assert!(!goes_on(&starting, Some("sonnet"), Some("high")));
    assert!(!goes_on(&starting, Some("opus[1m]"), None));

    let mut harness = working();
    assert!(goes_on(&harness, Some("claude-opus-5-5"), Some("high")));
    assert!(!goes_on(&harness, Some("opus"), Some("high")), "5.5 runs");
    ask(&mut harness, Some("opus"), Some("xhigh")).ok();
    assert!(goes_on(&harness, Some("claude-opus-5-6"), Some("xhigh")));
    assert!(!goes_on(&harness, Some("claude-opus-5-5"), Some("high")));
    assert!(harness.conversation.unmet_switch().is_some());

    harness.line(turn_end("t1", "answer"));
    rested(&mut harness);
    model_refused(&mut harness, "claude-opus-5-5", "no such model");
    assert!(!goes_on(&harness, Some("opus"), None));
    assert!(harness.conversation.unmet_switch().is_some());
    // The person did it by hand since: nothing is left to tell of.
    harness.lines(vec![
        event(
            json!({ "kind": "model", "requestId": null, "model": "claude-opus-5-6", "text": "" }),
        ),
        event(json!({ "kind": "effort", "requestId": null, "level": "xhigh", "text": "" })),
    ]);
    assert_eq!(harness.conversation.unmet_switch(), None);
}

#[test]
fn says_what_another_conversation_is_asked_for_to_run_on_the_same() {
    let own = |harness: &Harness| harness.conversation.own_choice();
    let starting = Harness::with(Config {
        model: Some("opus[1m]".to_owned()),
        ..config()
    });
    assert_eq!(own(&starting), from_menu("opus[1m]", Some("high")));

    // An earlier model is no `opus` now; a listed one goes by the id the menu has for it.
    let mut harness = started();
    assert_eq!(own(&harness), wanted(Some("claude-opus-5-5"), Some("high")));
    let runs = |harness: &mut Harness, model: &str| {
        harness.line(event(
            json!({ "kind": "model", "requestId": null, "model": model, "text": "" }),
        ));
    };
    runs(&mut harness, "claude-opus-5-6[1m]");
    assert_eq!(own(&harness), from_menu("opus[1m]", Some("high")));
    // An effort is left to the model that takes none.
    runs(&mut harness, "claude-haiku-5-5");
    assert_eq!(own(&harness), from_menu("haiku", None));
    // What was just picked here counts, its answer aside.
    let pick = json!({ "kind": "setModel", "model": "sonnet" });
    assert!(harness.command("p1", pick).is_ok());
    assert_eq!(own(&harness), from_menu("sonnet", Some("high")));
}

/// Its sign-in has other models than the asker's.
#[test]
fn a_model_its_own_menu_does_not_have_is_turned_down() {
    let mut harness = started();
    harness.input(Input::SwitchWhenIdle(from_menu("fable", Some("xhigh"))));
    assert_eq!(standing(&harness), (Some(NotOffered), Some(LeftOut)));
    assert!(asked(&harness).is_empty());
    // What the asker runs on though no menu lists it is the CLI's to judge.
    ask(&mut harness, Some("claude-opus-5"), None).ok();
    assert_eq!(asked(&harness), ["/model claude-opus-5"]);
    // One whose list is not known yet takes any.
    let mut unknown = Harness::with(support::config());
    unknown.lines(vec![ready(), on_opus_5_5()]);
    unknown.requests.clear();
    unknown.input(Input::SwitchWhenIdle(from_menu("fable", None)));
    assert_eq!(asked(&unknown), ["/model fable"]);
}
