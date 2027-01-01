//! A plan the model came to: the card it becomes once the turn is over, what a yes and a no lead
//! to, and that it still asks after the app was gone.

mod agy_support;

use agy_support::{Lab, Player, Program, Sample, Talk, config};
use cm_chat::agy::{AgyFact, AgyStart};
use cm_chat::conversation::{CommandRefused, PersonMessages};
use cm_chat_proto::{ChatItem, ConversationState, ItemBody, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const YES: &str = "I approve the plan. Implement it.";

fn planning() -> Lab {
    planning_with(PersonMessages::AfterTurn)
}

fn planning_with(person: PersonMessages) -> Lab {
    let mut lab = Lab::of(person);
    lab.talk.set_mode("plan").expect("a mode");
    lab.agy.serve(&mut lab.talk);
    lab
}

/// A turn that comes to the plan `words`.
fn plan(lab: &mut Lab, asked: &str, words: &str) {
    lab.send(asked);
    lab.agy.plans(&mut lab.talk, words);
    lab.reply("Look.");
}

fn planned() -> Lab {
    let mut lab = planning();
    plan(&mut lab, "Build it.", "# Do it");
    lab
}

fn approve(then: &str) -> Value {
    json!({ "kind": "approve", "then": then })
}

fn keep(note: &str) -> Value {
    json!({ "kind": "keepPlanning", "note": note })
}

fn mode(lab: &Lab) -> Value {
    let told = lab.talk.last("session/set_mode").expect("a mode");
    told["params"]["modeId"].clone()
}

fn find(talk: &mut Talk, id: &str) -> ChatItem {
    let all = talk.everything();
    let item = all.into_iter().find(|item| item.id == id);
    item.unwrap_or_else(|| panic!("no {id}"))
}

/// The call that wrote the first plan is told once more.
fn tells_again(lab: &mut Lab) {
    let mut past = lab.agy.past().iter();
    let call = past.find(|update| update["sessionUpdate"] == "tool_call");
    let mut told = call.expect("a call").clone();
    told["sessionUpdate"] = json!("tool_call_update");
    lab.talk.update(told);
}

#[test]
fn it_asks_once_the_turn_is_over() {
    let mut lab = planning();
    lab.send("Build it.");
    lab.agy.plans(&mut lab.talk, "# Do it");
    assert_eq!(lab.talk.asked_plan(), None, "the model goes on");
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.agy.plans(&mut lab.talk, "# Do it well");
    lab.reply("Look.");
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it well"));
    assert_eq!(lab.talk.state(), ConversationState::NeedsPlanReview);
    let expected = [
        "> Build it.",
        "Write plan.md: done",
        "Write plan.md: done",
        "said Look.",
        "plan pending # Do it well",
        "end done 30",
        "-- needsPlanReview",
    ];
    assert_eq!(
        lab.talk.picture(),
        expected,
        "and no file of the person's changed"
    );
    lab.talk.advance(3_600_000);
    assert_eq!(lab.talk.prompts(), ["Build it."]);
}

#[test]
fn a_yes_goes_in_a_mode_that_changes_files() {
    for (then, told) in [("acceptEdits", "accept-edits"), ("default", "default")] {
        let mut lab = planned();
        lab.talk.answers_plan(approve(then)).expect("a yes");
        assert_eq!(
            lab.talk.prompts(),
            ["Build it."],
            "agy has to take the mode first"
        );
        lab.agy.serve(&mut lab.talk);
        assert_eq!(mode(&lab), told);
        assert_eq!(lab.talk.prompts(), ["Build it.", YES]);
        lab.reply("Done.");
        let expected = [
            "said Look.",
            &format!("plan approve {then} # Do it"),
            "end done 20",
            "notice codex_plan_go_ahead ref=step-3",
            "said Done.",
            "end done 10",
            "-- idle",
        ];
        assert_eq!(lab.talk.picture()[2..], expected);
        let row = lab.talk.items().into_iter().find(|item| {
            matches!(&item.body, ItemBody::Notice { code, .. } if code == "codex_plan_go_ahead")
        });
        let words = row.expect("the yes").fallback;
        assert_eq!(words.as_deref(), Some("照这份计划做"));
    }
}

/// Nobody is let loose along with a plan, and a plan is no command to run.
#[test]
fn what_is_no_answer_to_a_plan() {
    let mut lab = planned();
    let outcome = lab.talk.answers_plan(approve("plan"));
    assert!(
        matches!(outcome, Err(CommandRefused::AnswerMismatch)),
        "{outcome:?}"
    );
    let card = lab.talk.waiting_cards()[0].clone();
    let allow = json!({ "kind": "permission", "decision": "allow" });
    let outcome = lab.talk.answer_card(&card, allow);
    assert!(
        matches!(outcome, Err(CommandRefused::AnswerMismatch)),
        "{outcome:?}"
    );
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
}

#[test]
fn the_person_wants_it_otherwise() {
    let mut lab = planned();
    lab.talk.answers_plan(keep("In Rust.")).expect("words");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(mode(&lab), "plan");
    assert_eq!(lab.talk.prompts(), ["Build it.", "In Rust."]);
    assert_eq!(lab.talk.asked_plan(), None);
    lab.agy.plans(&mut lab.talk, "# Do it in Rust");
    lab.reply("Now?");
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it in Rust"));
    let old = find(&mut lab.talk, "plan-said-1");
    assert!(matches!(old.body, ItemBody::Assistant { .. }), "{old:?}");

    lab.talk.answers_plan(keep("")).expect("put away");
    assert_eq!(lab.talk.asked_plan(), None);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    lab.talk.advance(60_000);
    assert_eq!(lab.talk.prompts().len(), 2, "nothing is said");
}

#[test]
fn any_other_message_ends_the_card() {
    let mut lab = planned();
    let card = lab.talk.waiting_cards()[0].clone();
    lab.turn("Wait, what of the tests?", "They stay.");
    assert_eq!(lab.talk.waiting_cards(), [""; 0]);
    let row = find(&mut lab.talk, &card);
    let ItemBody::Assistant { text, .. } = row.body else {
        panic!("{row:?}");
    };
    assert_eq!(text, "# Do it");
    let answer = json!({ "kind": "plan", "decision": approve("default") });
    let outcome = lab.talk.answer_card(&card, answer);
    assert!(
        matches!(outcome, Err(CommandRefused::NoCard)),
        "{outcome:?}"
    );
}

/// What sub-sessions tell does not go on from a plan before the person said how.
#[test]
fn the_apps_own_messages_wait_behind_it() {
    let mut lab = planned();
    lab.talk
        .next_step("news", "A sub-session is done.", Vec::new())
        .expect("taken");
    lab.talk.advance(60_000);
    assert_eq!(lab.talk.prompts(), ["Build it."]);
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
    lab.talk.answers_plan(approve("default")).expect("a yes");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.talk.prompts(), ["Build it.", YES]);
    lab.reply("Done.");
    let prompts = lab.talk.prompts();
    assert_eq!(
        prompts.last().map(String::as_str),
        Some("A sub-session is done.")
    );
}

/// Nor once the app's plugin, which was off meanwhile, is on again and it plans on.
#[test]
fn they_wait_behind_it_with_the_plugin_on_again_too() {
    let mut lab = planned();
    lab.talk.fact(AgyFact::PluginOff(true));
    lab.talk
        .next_step("news", "A sub-session is done.", Vec::new())
        .expect("taken");
    lab.talk.is_guarded = Some(true);
    lab.talk.answer_settings();
    lab.talk.advance(60_000);
    let controls = lab.talk.engine.chat_controls();
    assert_eq!(controls.mode, Some(PermissionModeId::Plan));
    assert_eq!(lab.talk.prompts(), ["Build it."]);
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
}

/// A command that ran on had the model called on again: the card comes back behind that.
#[test]
fn it_waits_while_the_model_does_something_by_itself() {
    let mut lab = planning();
    lab.send("Build it.");
    lab.agy.calls(&mut lab.talk, "make", false);
    lab.agy.goes_behind(true);
    lab.agy.plans(&mut lab.talk, "# Do it");
    lab.reply("Look.");
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
    // What the app says by itself goes behind the person's word, as before.
    lab.talk
        .next_step("news", "A sub-session is done.", Vec::new())
        .expect("taken");
    lab.agy.behind_is_done(&mut lab.talk, 0, "fine");
    lab.says("It is built.");
    assert_eq!(lab.talk.asked_plan(), None);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.agy.ends(&mut lab.talk);
    lab.talk.advance(60_000);
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
    assert_eq!(lab.talk.state(), ConversationState::NeedsPlanReview);
    assert_eq!(lab.talk.prompts(), ["Build it."]);
}

/// The model works already, or was told to work by a command, or it was stopped.
#[test]
fn only_a_turn_for_plans_comes_to_one() {
    let mut lab = Lab::new();
    plan(&mut lab, "Build it.", "# Do it");
    assert_eq!(lab.talk.asked_plan(), None);
    plan(&mut lab, "/plan build it", "# Do it");
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"), "typed");

    let mut lab = planning();
    plan(&mut lab, "/goal build it", "# Do it");
    assert_eq!(lab.talk.asked_plan(), None, "agy plans nothing then");

    let mut lab = planning();
    lab.send("Build it.");
    lab.agy.plans(&mut lab.talk, "# Do it");
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.talk.asked_plan(), None);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// What is said once more of a call is none of this turn's doing.
#[test]
fn a_plan_that_is_told_again_is_no_new_one() {
    let mut lab = planning();
    lab.talk.set_mode("default").expect("a mode");
    lab.agy.serve(&mut lab.talk);
    plan(&mut lab, "Build it.", "# Do it");
    lab.talk.set_mode("plan").expect("a mode");
    lab.agy.serve(&mut lab.talk);
    lab.send("Another.");
    tells_again(&mut lab);
    lab.reply("Nothing to plan.");
    assert_eq!(lab.talk.asked_plan(), None);
    let before = lab.rows();
    assert_eq!(lab.taken_up().rows(), before);
}

/// Nor does it take the place of the one the turn wrote after it.
#[test]
fn an_older_plan_that_is_told_again_does_not_come_back() {
    let mut lab = planning();
    lab.send("Build it.");
    lab.agy.plans(&mut lab.talk, "# Do it");
    lab.agy.plans(&mut lab.talk, "# Do it well");
    tells_again(&mut lab);
    lab.reply("Look.");
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it well"));
}

/// Another engine with another program: the person was not asked in vain.
#[test]
fn it_asks_again_after_the_app_was_gone() {
    let mut lab = planned();
    let card = lab.talk.waiting_cards();
    let rows = lab.rows();
    lab.talk.config.mode = Some(cm_chat_proto::PermissionModeId::Plan);
    let mut lab = lab.taken_up();
    assert_eq!(lab.talk.waiting_cards(), card, "the same one");
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
    assert_eq!(lab.rows(), rows);
    lab.talk
        .answers_plan(approve("acceptEdits"))
        .expect("a yes");
    lab.agy.serve(&mut lab.talk);
    lab.reply("Done.");
    let rows = lab.rows();
    let mut lab = lab.taken_up();
    assert_eq!(lab.talk.waiting_cards(), [""; 0]);
    assert_eq!(lab.rows(), rows);
    let said = find(&mut lab.talk, "said-1");
    assert!(matches!(said.body, ItemBody::User { text, .. } if text == "Build it."));
    let asked = find(&mut lab.talk, "plan-said-1");
    assert!(
        matches!(asked.body, ItemBody::Card(_)),
        "it was said yes to"
    );
}

/// Where the person chose to work meanwhile nobody asks.
#[test]
fn an_old_plan_is_only_words_in_another_mode() {
    let lab = planned();
    let mut lab = lab.taken_up();
    assert_eq!(lab.talk.waiting_cards(), [""; 0]);
    let row = find(&mut lab.talk, "plan-said-1");
    assert!(matches!(row.body, ItemBody::Assistant { .. }));
}

#[test]
fn it_is_words_where_the_conversation_is_over() {
    let mut lab = planned();
    lab.agy.dies();
    lab.talk.fact(AgyFact::RelayLost);
    assert_eq!(
        lab.talk.asked_plan().as_deref(),
        Some("# Do it"),
        "another program comes"
    );
    let mut lab = lab.reopened();
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
    lab.talk.fact(AgyFact::RelayExited);
    let row = find(&mut lab.talk, "plan-said-1");
    assert!(matches!(row.body, ItemBody::Assistant { .. }), "{row:?}");
}

/// The program was ended while the card waited: the yes goes to the next one.
#[test]
fn a_yes_waits_for_the_program() {
    let mut lab = planned();
    lab.agy.dies();
    lab.talk.fact(AgyFact::RelayLost);
    lab.talk
        .answers_plan(approve("acceptEdits"))
        .expect("a yes");
    let mut lab = lab.reopened();
    assert_eq!(mode(&lab), "accept-edits");
    assert_eq!(lab.talk.prompts(), ["Build it.", YES]);
    lab.reply("Done.");
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// `agy` will not be set to the mode: nothing goes, and the plan asks again.
#[test]
fn a_yes_that_does_not_go() {
    let mut talk = Talk::started_with({
        let mut config = config(AgyStart::New);
        config.mode = Some(cm_chat_proto::PermissionModeId::Plan);
        config
    });
    talk.send("Build it.").expect("taken");
    Program::default().plans_in(&mut talk, "# Do it");
    talk.ends(true);
    assert_eq!(talk.asked_plan().as_deref(), Some("# Do it"));
    talk.answers_plan(approve("acceptEdits")).expect("a yes");
    let asked = talk.take_sent();
    let asked = asked.last().expect("the mode");
    assert_eq!(asked["method"], "session/set_mode");
    talk.refuse(&asked["id"], -32603, "not now");
    assert_eq!(talk.prompts(), ["Build it."]);
    assert_eq!(talk.asked_plan().as_deref(), Some("# Do it"));
    assert_eq!(
        talk.engine.chat_controls().mode,
        Some(cm_chat_proto::PermissionModeId::Plan)
    );
}

/// What the official one says of a plan, and how it tells the conversation later.
#[test]
fn the_official_one_plans() {
    let expected = "\
> message 1
Write implementation_plan.md: done
Edit implementation_plan.md: done
said please look
said # Plan

1. do it well

end done 30
> message 2
Edit implementation_plan.md: done
said changed
plan approve acceptEdits # Plan

1. do it well and fast

end done 20
notice codex_plan_go_ahead ref=step-9
said changed
end done 10
-- idle";
    let mut talk = Player::new(Sample::read("plan").of("a")).play();
    assert_eq!(talk.picture().join("\n"), expected);
    let mut later = Player::on(Sample::read("plan").of("b"), talk.taken_up()).play();
    let expected = expected.replace("plan approve acceptEdits", "plan approve unknown");
    assert_eq!(later.picture().join("\n"), expected);
}
