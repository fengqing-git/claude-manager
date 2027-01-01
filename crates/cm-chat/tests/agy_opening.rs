//! How a conversation is opened: what `agy` is told first, and what comes of its no.

mod agy_support;

use agy_support::{LOOKS, SESSION, Talk, config, opened};
use cm_chat::agy::{AgyFact, AgyNews, AgyRefusal, AgyStart, OWN_SERVERS};
use cm_chat::conversation::CommandRefused;
use cm_chat_proto::{ConversationState, PermissionModeId, Provider};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

/// The methods asked for until the conversation was open, with what tells them apart.
fn asked(talk: &Talk) -> Vec<String> {
    let lines = talk.sent.iter().map(|line| {
        let params = &line["params"];
        let what = ["modeId", "value", "sessionId"].iter();
        let what = what
            .map(|key| &params[*key])
            .find(|value| value.is_string());
        let what = what.and_then(Value::as_str).unwrap_or_default();
        let method = line["method"].as_str().unwrap_or("-");
        format!("{method} {what}").trim_end().to_owned()
    });
    lines.collect()
}

#[test]
fn it_says_who_it_is_and_states_the_mode_first() {
    let mut config = config(AgyStart::New);
    config.app_version = "0.1.99".to_owned();
    config.instructions = Some("Mind the lab.".to_owned());
    config.eager_servers = vec!["cm".to_owned()];
    let talk = Talk::started_with(config);
    let params = &talk.sent[0]["params"];
    assert_eq!(
        params["clientInfo"],
        json!({ "name": "claude-manager", "title": "Claude Manager", "version": "0.1.99" })
    );
    assert_eq!(params["protocolVersion"], 1);
    let expected = ["initialize", "session/new", "session/set_mode default"];
    assert_eq!(asked(&talk), expected);
    assert_eq!(
        talk.sent[1]["params"],
        json!({
            "cwd": "/home/lab/work", "mcpServers": [],
            "_meta": { "antigravity": {
                "eagerMcpServers": ["cm"], "systemPrompt": { "append": "Mind the lab." },
            } },
        })
    );
    assert_eq!(talk.session(), SESSION);
    assert_eq!(talk.state(), ConversationState::Idle);
    assert_eq!(talk.engine.snapshot().provider, Provider::Antigravity);
}

/// Left to itself it may begin in a mode that asks nobody.
#[test]
fn the_mode_is_stated_whichever_way_it_is_opened() {
    let session = SESSION.to_owned();
    for start in [
        AgyStart::New,
        AgyStart::Resume {
            session: session.clone(),
        },
        AgyStart::Unheard {
            session: session.clone(),
        },
        AgyStart::Fork {
            session,
            before: None,
        },
    ] {
        for (mode, word) in [
            (None, "default"),
            (Some(PermissionModeId::Plan), "plan"),
            (Some(PermissionModeId::AcceptEdits), "accept-edits"),
            (Some(PermissionModeId::Bypass), "default"),
        ] {
            let mut config = config(start.clone());
            config.mode = mode;
            let mut talk = Talk::new(config);
            talk.fact(AgyFact::RelayOpened);
            talk.send("Words.").expect("taken");
            while talk.last("session/set_mode").is_none() {
                assert_eq!(talk.prompts(), [""; 0], "{start:?}");
                let last = talk.sent.last().expect("a line").clone();
                talk.answer(&last["id"], opened(SESSION));
            }
            assert_eq!(
                talk.last("session/set_mode").unwrap()["params"]["modeId"],
                word
            );
            assert_eq!(talk.prompts(), [""; 0], "not before the mode is set");
            talk.take_sent();
            let set = talk.last("session/set_mode").unwrap();
            talk.answer(&set["id"], json!({}));
            talk.answer_settings();
            assert_eq!(talk.prompts(), ["Words."]);
        }
    }
}

#[test]
fn without_the_mode_that_was_chosen_there_is_no_conversation() {
    let mut config = config(AgyStart::New);
    config.mode = Some(PermissionModeId::Plan);
    let mut talk = Talk::new(config);
    talk.fact(AgyFact::RelayOpened);
    while talk.last("session/set_mode").is_none() {
        let last = talk.sent.last().expect("a line").clone();
        talk.answer(&last["id"], opened(SESSION));
    }
    let set = talk.last("session/set_mode").unwrap();
    talk.refuse(&set["id"], -32602, "unknown mode");
    let why = AgyRefusal::ModeRefused("unknown mode".to_owned());
    assert_eq!(talk.engine.refusal(), Some(why));
    assert!(talk.is_closed && talk.engine.is_ended());
}

#[test]
fn what_agy_will_not_open_says_why() {
    let resume = AgyStart::Resume {
        session: SESSION.to_owned(),
    };
    for (method, code, message, why) in [
        (
            "initialize",
            -32000,
            "Authentication required",
            AgyRefusal::SignedOut,
        ),
        (
            "session/load",
            -32000,
            "Authentication required",
            AgyRefusal::SignedOut,
        ),
        (
            "session/load",
            -32002,
            "Resource not found",
            AgyRefusal::Missing,
        ),
        (
            "session/load",
            -32603,
            "disk",
            AgyRefusal::Failed("disk".to_owned()),
        ),
    ] {
        let mut talk = Talk::new(config(resume.clone()));
        talk.fact(AgyFact::RelayOpened);
        if method != "initialize" {
            talk.answer(&talk.sent[0]["id"].clone(), json!({ "protocolVersion": 1 }));
        }
        let asked = talk.last(method).expect("asked");
        talk.refuse(&asked["id"], code, message);
        assert_eq!(talk.engine.refusal(), Some(why.clone()), "{method}");
        let is_told = talk.news.contains(&AgyNews::SignedOut);
        assert_eq!(is_told, why == AgyRefusal::SignedOut);
        assert!(matches!(talk.send("Words."), Err(CommandRefused::Ended)));
    }
}

/// Nothing was said in it, so `agy` kept nothing of it.
#[test]
fn one_nobody_said_a_word_in_begins_anew() {
    let session = "99999999-2222-4333-8444-555555555555".to_owned();
    let mut talk = Talk::new(config(AgyStart::Unheard { session }));
    talk.fact(AgyFact::RelayOpened);
    talk.answer(&talk.sent[0]["id"].clone(), json!({ "protocolVersion": 1 }));
    let load = talk.last("session/load").expect("asked");
    talk.refuse(&load["id"], -32002, "Resource not found");
    talk.answer_settings();
    assert_eq!(talk.session(), SESSION);
    assert_eq!(talk.state(), ConversationState::Idle);
    assert!(!talk.engine.is_ended());
}

/// Written as one dotted key the step is ignored without a word, and all of it copied.
#[test]
fn a_fork_goes_back_to_a_step_level_by_level() {
    let start = AgyStart::Fork {
        session: "99999999-2222-4333-8444-555555555555".to_owned(),
        before: Some("step-4".to_owned()),
    };
    let mut talk = Talk::new(config(start));
    talk.fact(AgyFact::RelayOpened);
    talk.answer(&talk.sent[0]["id"].clone(), json!({ "protocolVersion": 1 }));
    let fork = talk.last("session/fork").expect("asked");
    assert_eq!(
        fork["params"]["_meta"],
        json!({ "jetbrains": { "air": { "fork": { "messageId": "step-4" } } } })
    );
    talk.answer(&fork["id"], opened(SESSION));
    // What it copied is told by opening it.
    assert_eq!(
        talk.last("session/load").unwrap()["params"]["sessionId"],
        SESSION
    );
    talk.answer_settings();
    assert_eq!(talk.session(), SESSION);
    assert_eq!(talk.state(), ConversationState::Idle);
}

#[test]
fn before_its_first_message_there_is_nothing_to_copy() {
    let start = AgyStart::Fork {
        session: "99999999-2222-4333-8444-555555555555".to_owned(),
        before: Some(cm_chat::agy::BEGINNING.to_owned()),
    };
    let talk = Talk::started_with(config(start));
    let expected = ["initialize", "session/new", "session/set_mode default"];
    assert_eq!(asked(&talk), expected);
}

#[test]
fn an_agy_that_never_answers_is_given_up() {
    let mut talk = Talk::new(config(AgyStart::New));
    talk.fact(AgyFact::RelayOpened);
    talk.advance(119_000);
    assert!(!talk.engine.is_ended());
    talk.advance(2_000);
    assert_eq!(
        talk.engine.refusal(),
        Some(AgyRefusal::Failed(String::new()))
    );
    assert!(talk.is_closed);
}

#[test]
fn what_nobody_knows_breaks_nothing() {
    let mut talk = Talk::started();
    talk.send("Hello.").expect("taken");
    for odd in [
        json!(null),
        json!([1, 2]),
        json!("words"),
        json!({}),
        json!({ "method": "session/whatever", "params": 7 }),
        json!({ "method": "session/update" }),
        json!({ "method": "session/update", "params": { "update": { "sessionUpdate": "new_kind", "x": 1 } } }),
        json!({ "method": "session/update", "params": { "update": { "sessionUpdate": "tool_call" } } }),
        json!({ "method": "session/update", "params": { "update": { "sessionUpdate": "tool_call", "toolCallId": 5, "status": [] } } }),
        json!({ "method": "session/update", "params": { "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "video" } } } }),
        json!({ "method": "session/update", "params": { "update": { "sessionUpdate": "usage_update", "used": "many", "_meta": { "antigravity": { "turnUsage": 5 } } } } }),
        json!({ "method": "session/update", "params": { "update": { "sessionUpdate": "config_option_update", "configOptions": { "id": 1 } } } }),
        json!({ "id": 4711, "result": {} }),
        json!({ "id": "4711", "error": { "code": "x" } }),
    ] {
        talk.feed(odd);
    }
    // Whoever asks for what was never offered is told so, and waits for nothing.
    talk.feed(json!({ "id": 9, "method": "fs/read_text_file", "params": { "path": "/etc" } }));
    assert_eq!(talk.sent.last().unwrap()["error"]["code"], -32601);
    talk.replies(1, "Hello, too.");
    assert_eq!(
        talk.picture(),
        ["> Hello.", "said Hello, too.", "end done 10", "-- idle"]
    );
}

/// `agy` says yes to every setting, and what it is on is something else.
fn takes_and_is_on(talk: &mut Talk, is_on: &Value) -> usize {
    let mut asked = 0;
    for _ in 0..50 {
        for line in talk.take_sent() {
            let id = &line["id"];
            match line["method"].as_str().unwrap_or_default() {
                "initialize" => talk.answer(id, json!({ "protocolVersion": 1 })),
                "session/new" => talk.answer(id, opened(SESSION)),
                "session/set_mode" => {
                    asked += 1;
                    talk.answer(id, json!({}));
                    if let Some(mode) = is_on["mode"].as_str() {
                        let update = "current_mode_update";
                        talk.update(json!({ "sessionUpdate": update, "currentModeId": mode }));
                    }
                }
                "session/set_config_option" => {
                    asked += 1;
                    talk.answer(id, json!({ "configOptions": is_on["configOptions"] }));
                }
                _ => {}
            }
        }
    }
    asked
}

/// The list has each model with its effort as one name too, and `agy` takes that for both.
#[test]
fn a_model_by_its_other_name_is_the_one_agy_says_it_is() {
    let mut config = config(AgyStart::New);
    config.model = Some("gemini-4-neon-high".to_owned());
    let mut talk = Talk::new(config);
    talk.fact(AgyFact::RelayOpened);
    talk.send("Go.").expect("taken");
    assert_eq!(takes_and_is_on(&mut talk, &opened(SESSION)), 2);
    assert_eq!(talk.prompts(), ["Go."]);
    let controls = talk.viewer.controls.as_ref().expect("controls");
    assert_eq!(controls.model.as_deref(), Some("gemini-4-neon"));
    assert_eq!(controls.effort.as_deref(), Some("high"));
    assert_eq!(talk.picture(), ["> Go.", "-- replying"]);
}

/// Of a model it never goes to the person is told, and the message goes all the same.
#[test]
fn a_model_agy_does_not_go_to_is_told_and_keeps_nothing() {
    let mut talk = Talk::started();
    talk.set_model("gemini-3-argon").expect("a choice");
    talk.send("Go.").expect("taken");
    assert_eq!(takes_and_is_on(&mut talk, &opened(SESSION)), 1);
    let expected = [
        "notice model_reread detail=gemini-4-neon",
        "> Go.",
        "-- replying",
    ];
    assert_eq!(talk.picture(), expected);
}

/// For the model it gives the effort up, and the other way round: neither is asked for ever.
#[test]
fn two_settings_that_agy_never_has_at_once_do_not_keep_a_message() {
    let mut talk = Talk::started();
    talk.set_model("gemini-3-argon").expect("a choice");
    talk.set_effort("low").expect("a choice");
    talk.send("Go.").expect("taken");
    let mut asked = 0;
    for _ in 0..50 {
        for line in talk.take_sent() {
            if line["method"] != "session/set_config_option" {
                continue;
            }
            asked += 1;
            let is_model = line["params"]["configId"] == "model";
            let mut now = opened(SESSION);
            if is_model {
                now["configOptions"][0]["currentValue"] = json!("gemini-3-argon");
            } else {
                now["configOptions"][1]["currentValue"] = json!("low");
            }
            talk.answer(
                &line["id"],
                json!({ "configOptions": now["configOptions"] }),
            );
        }
    }
    assert!((2..=5).contains(&asked), "{asked}");
    assert_eq!(talk.prompts(), ["Go."]);
}

/// The person switched this app's plugin off: nothing would keep the model from changing files.
#[test]
fn without_the_apps_plugin_nothing_is_planned_and_that_is_said_once() {
    let mut config = config(AgyStart::New);
    config.mode = Some(PermissionModeId::Plan);
    let mut talk = Talk::new(config);
    let set = |talk: &Talk| talk.last("session/set_mode").unwrap()["params"]["modeId"].clone();
    let has_plans = |talk: &Talk| {
        let controls = talk.viewer.controls.as_ref().expect("controls");
        controls.modes.contains(&PermissionModeId::Plan)
    };
    for _ in 0..2 {
        talk.fact(AgyFact::PluginOff(true));
        talk.open();
        assert_eq!(set(&talk), "default");
        assert!(!has_plans(&talk));
        assert!(talk.set_mode("plan").is_err());
        assert_eq!(talk.picture(), ["notice agy_plugin_off", "-- idle"]);
        talk.fact(AgyFact::RelayLost);
    }
    talk.fact(AgyFact::PluginOff(false));
    talk.open();
    assert!(has_plans(&talk));
    talk.set_mode("plan").expect("a choice");
    talk.answer_settings();
    assert_eq!(set(&talk), "plan");
}

/// What was to go in plan mode does not go in one where files are changed, but by the person.
#[test]
fn what_waits_for_a_plan_stays_without_the_apps_plugin() {
    let mut config = config(AgyStart::New);
    config.mode = Some(PermissionModeId::Plan);
    let mut talk = Talk::new(config);
    talk.send("Plan it.").expect("taken");
    talk.fact(AgyFact::PluginOff(true));
    talk.open();
    let waits = ["notice agy_plugin_off", "queued Plan it. failed", "-- idle"];
    assert_eq!(talk.picture(), waits);
    assert_eq!((looks(&talk), talk.prompts().len()), (0, 0));
    send_again(&mut talk);
    assert_eq!((looks(&talk), talk.prompts().len()), (1, 0));
    talk.answer_settings();
    assert_eq!(talk.prompts(), ["Plan it."]);
    let mode = talk.last("session/set_mode").expect("the mode");
    assert_eq!(mode["params"]["modeId"], "default");
}

fn send_again(talk: &mut Talk) {
    talk.command(json!({ "kind": "retry" }))
        .expect("sent again");
}

/// A conversation that planned, whose message came back as the plugin is off.
fn unguarded() -> Talk {
    let mut talk = Talk::started();
    talk.set_mode("plan").expect("a choice");
    talk.answer_settings();
    talk.send("Plan it.").expect("taken");
    let prompt = talk.last("session/prompt").expect("a message");
    talk.refuse(&prompt["id"], UNGUARDED, "not active");
    talk
}

fn looks(talk: &Talk) -> usize {
    let looks = talk.sent.iter().filter(|line| line["method"] == LOOKS);
    looks.count()
}

/// The person switched the plugin on again: what waited for a plan goes while it plans, along
/// with what they say then.
#[test]
fn with_the_plugin_on_again_the_plan_mode_comes_back_by_itself() {
    for is_new in [false, true] {
        let mut talk = unguarded();
        assert_eq!(looks(&talk), 0);
        talk.is_guarded = Some(true);
        if is_new {
            talk.send("Another.").expect("taken");
        } else {
            send_again(&mut talk);
        }
        assert_eq!((looks(&talk), talk.prompts().len()), (1, 1));
        talk.answer_settings();
        let controls = talk.engine.chat_controls();
        assert_eq!(controls.mode, Some(PermissionModeId::Plan));
        let offered = [
            PermissionModeId::Default,
            PermissionModeId::AcceptEdits,
            PermissionModeId::Plan,
            PermissionModeId::Bypass,
        ];
        assert_eq!(controls.modes, offered);
        let words = ["Plan it.", "Plan it.\n\nAnother."][usize::from(is_new)];
        assert_eq!(talk.prompts(), ["Plan it.", words]);
        assert_eq!(last_mode(&talk), "plan");
        assert_eq!(looks(&talk), 1, "the relay looks at a plan itself");
        // Off once more, it is said once more.
        let prompt = talk.last("session/prompt").expect("a message");
        talk.refuse(&prompt["id"], UNGUARDED, "not active");
        let told = talk.picture();
        let told = told.iter().filter(|line| *line == "notice agy_plugin_off");
        assert_eq!(told.count(), 2);
    }
}

fn last_mode(talk: &Talk) -> Value {
    let mode = talk.last("session/set_mode").expect("the mode");
    mode["params"]["modeId"].clone()
}

/// One that is to plan, with the plugin off from the start and nothing said yet.
fn opened_unguarded() -> Talk {
    let mut config = config(AgyStart::New);
    config.mode = Some(PermissionModeId::Plan);
    let mut talk = Talk::new(config);
    talk.fact(AgyFact::PluginOff(true));
    talk.open();
    talk.answer_settings();
    talk
}

/// The one that came back was taken into the box again, to be sent from there.
fn withdrawn() -> Talk {
    let mut talk = unguarded();
    talk.answer_settings();
    let entry = talk.viewer.queue[0].id.clone();
    talk.command(json!({ "kind": "unqueue", "entry": entry, "isBackToBox": true }))
        .expect("taken back");
    talk
}

/// Nothing else waits: the message is not handed over at once in the mode that is shown.
#[test]
fn the_one_message_there_is_waits_for_the_look_too() {
    for is_on in [true, false] {
        for mut talk in [opened_unguarded(), withdrawn()] {
            let before = talk.prompts().len();
            talk.is_guarded = Some(is_on);
            talk.send("Plan it now.").expect("taken");
            assert_eq!(looks(&talk), 1, "the look comes first");
            assert_eq!(talk.prompts().len(), before, "and the message waits for it");
            talk.answer_settings();
            assert_eq!(talk.prompts().len(), before + 1);
            // Still off, they were told what mode it goes in.
            assert_eq!(last_mode(&talk), ["default", "plan"][usize::from(is_on)]);
        }
    }
}

/// Whoever chose another mode meanwhile keeps it, and may choose the one to plan in again.
/// Nothing holds up what they send.
#[test]
fn a_mode_the_person_chose_meanwhile_stays() {
    for is_guarded in [Some(true), Some(false), None] {
        for mode in ["default", "acceptEdits"] {
            let mut talk = unguarded();
            talk.set_mode(mode).expect("a choice");
            talk.answer_settings();
            talk.is_guarded = is_guarded;
            send_again(&mut talk);
            assert_eq!(talk.prompts(), ["Plan it.", "Plan it."]);
            talk.answer_settings();
            let controls = talk.engine.chat_controls();
            let is_shown = controls.mode.map(|mode| json!(mode));
            assert_eq!(is_shown, Some(json!(mode)));
            let has_plan = controls.modes.contains(&PermissionModeId::Plan);
            assert_eq!(has_plan, is_guarded == Some(true));
            assert!(!talk.engine.has_plan_given_way());
            let told = talk.picture();
            assert!(!told.contains(&"notice agy_plugin_unsure".to_owned()));
        }
    }
}

/// On again as they were told, on a computer with too much to do: what was to be a plan does not
/// go in a mode that changes files. The next look may tell.
#[test]
fn a_look_without_an_answer_keeps_what_was_to_be_planned() {
    for is_silent in [false, true] {
        for mut talk in [unguarded(), opened_unguarded(), withdrawn()] {
            let before = talk.prompts().len();
            talk.is_guarded = None;
            for count in 1..3 {
                if count == 1 {
                    talk.send("Plan it now.").expect("taken");
                } else {
                    send_again(&mut talk);
                }
                assert_eq!(looks(&talk), count);
                if is_silent {
                    talk.advance(9_000);
                    let picture = talk.picture();
                    assert!(!picture.iter().any(|line| line.ends_with(" failed")));
                    talk.advance(2_000);
                    let picture = talk.picture();
                    assert!(picture.iter().any(|line| line.ends_with(" failed")));
                }
                talk.answer_settings();
                assert_eq!(talk.prompts().len(), before);
                let picture = talk.picture();
                let told = picture
                    .iter()
                    .filter(|line| *line == "notice agy_plugin_unsure");
                assert_eq!(told.count(), count, "{picture:?}");
                let waits = picture.iter().filter(|line| line.ends_with(" failed"));
                assert_eq!(waits.count(), 1, "{picture:?}");
                talk.advance(60_000);
                assert_eq!(talk.prompts().len(), before, "nothing goes by itself");
            }
            talk.is_guarded = Some(true);
            send_again(&mut talk);
            talk.answer_settings();
            assert_eq!(talk.prompts().len(), before + 1);
            assert_eq!(last_mode(&talk), "plan");
        }
    }
}

/// What the daemon sends goes in no other mode either, before the person said how it goes on.
#[test]
fn the_daemons_own_words_wait_for_the_persons() {
    for is_guarded in [Some(false), None] {
        for mut talk in [unguarded(), opened_unguarded(), withdrawn()] {
            let before = talk.prompts().len();
            talk.is_guarded = is_guarded;
            for (index, words) in ["One is done.", "So is the other."].iter().enumerate() {
                let key = format!("report-{index}");
                talk.next_step(&key, words, Vec::new()).expect("taken");
                talk.answer_settings();
                talk.advance(60_000);
                assert_eq!(talk.prompts().len(), before);
            }
            talk.is_guarded = Some(false);
            talk.send("Go on.").expect("taken");
            talk.answer_settings();
            // Each goes in a turn of its own, in the order they came.
            assert_eq!(talk.prompts()[before..], ["One is done."]);
            assert_eq!(last_mode(&talk), "default");
        }
    }
    // With the plugin on again they go by themselves.
    let mut talk = opened_unguarded();
    talk.is_guarded = Some(true);
    talk.next_step("report", "One is done.", Vec::new())
        .expect("taken");
    talk.answer_settings();
    assert_eq!(talk.prompts(), ["One is done."]);
    assert_eq!(last_mode(&talk), "plan");
}

/// One report waits already as the plugin comes on again: the next one has the relay look, and
/// both go.
#[test]
fn a_report_that_waits_goes_with_the_next_one_once_the_plugin_is_on() {
    let mut talk = opened_unguarded();
    talk.next_step("report-1", "One is done.", Vec::new())
        .expect("taken");
    talk.answer_settings();
    assert_eq!(talk.prompts(), Vec::<String>::new());
    talk.is_guarded = Some(true);
    talk.next_step("report-2", "So is the other.", Vec::new())
        .expect("taken");
    talk.answer_settings();
    assert_eq!(talk.prompts(), ["One is done."]);
    assert_eq!(last_mode(&talk), "plan");
    talk.replies(1, "Fine.");
    assert_eq!(talk.prompts(), ["One is done.", "So is the other."]);
}

/// Sent while the program still opens, nobody had told the person how the plugin stands.
#[test]
fn a_word_before_they_were_told_does_not_count() {
    let mut config = config(AgyStart::New);
    config.mode = Some(PermissionModeId::Plan);
    let mut talk = Talk::new(config);
    talk.fact(AgyFact::PluginOff(true));
    talk.send("Plan it.").expect("taken");
    talk.is_guarded = Some(false);
    talk.open();
    talk.answer_settings();
    let waits = ["notice agy_plugin_off", "queued Plan it. failed", "-- idle"];
    assert_eq!(talk.picture(), waits);
    assert_eq!(talk.prompts(), Vec::<String>::new());
    send_again(&mut talk);
    talk.answer_settings();
    assert_eq!(talk.prompts(), ["Plan it."]);
}

/// The program was gone with a message of a plan, and nothing guards the next one: it goes in no
/// other mode by itself.
#[test]
fn what_a_program_was_gone_with_waits_as_well() {
    for is_shown in [false, true] {
        let mut talk = Talk::started();
        talk.set_mode("plan").expect("a choice");
        talk.answer_settings();
        talk.send("Plan it.").expect("taken");
        talk.advance(2_000 * i64::from(is_shown));
        talk.fact(AgyFact::RelayLost);
        talk.fact(AgyFact::PluginOff(true));
        talk.open();
        talk.answer_settings();
        talk.advance(60_000);
        assert_eq!(talk.prompts(), ["Plan it."]);
        let picture = talk.picture();
        assert!(
            picture.contains(&"queued Plan it. failed".to_owned()),
            "{picture:?}"
        );
        assert!(looks(&talk) < 2, "nobody asks for ever");
    }
}

/// The next start is to plan as well, for as long as the person chose nothing else.
#[test]
fn that_it_is_to_plan_is_told_to_whoever_keeps_it() {
    let mut talk = unguarded();
    talk.answer_settings();
    assert_eq!(
        talk.engine.chat_controls().mode,
        Some(PermissionModeId::Default)
    );
    assert!(talk.engine.has_plan_given_way());
    send_again(&mut talk);
    talk.answer_settings();
    talk.replies(2, "Done.");
    assert!(talk.engine.has_plan_given_way(), "also once one went");
    talk.set_mode("default").expect("a choice");
    assert!(!talk.engine.has_plan_given_way());
    assert!(!Talk::started().engine.has_plan_given_way());
}

/// Where the plugin is on nobody asks.
#[test]
fn a_look_is_asked_for_only_with_the_plugin_off() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    assert_eq!((looks(&talk), talk.prompts().len()), (0, 1));
}

/// A program that broke off meanwhile takes the look along: the next is told how the plugin stands.
#[test]
fn a_look_is_over_with_its_program() {
    for is_off in [false, true] {
        let mut talk = unguarded();
        send_again(&mut talk);
        assert_eq!(looks(&talk), 1);
        talk.fact(AgyFact::RelayLost);
        talk.fact(AgyFact::PluginOff(is_off));
        talk.open();
        talk.answer_settings();
        assert_eq!(talk.prompts(), ["Plan it.", "Plan it."]);
        assert_eq!(last_mode(&talk), ["plan", "default"][usize::from(is_off)]);
        assert_eq!(looks(&talk), 1 + usize::from(is_off));
    }
}

/// The relay looks before each message of a conversation that plans.
#[test]
fn a_message_nothing_would_guard_comes_back_and_waits() {
    for is_first in [true, false] {
        let mut talk = Talk::started();
        talk.set_mode("plan").expect("a choice");
        talk.answer_settings();
        let mut before = Vec::new();
        if !is_first {
            talk.send("One.").expect("taken");
            talk.replies(1, "First.");
            before = talk.picture();
            before.pop();
        }
        talk.send("Two.").expect("taken");
        let prompt = talk.last("session/prompt").expect("a message");
        talk.refuse(&prompt["id"], UNGUARDED, "not active");
        let after = ["notice agy_plugin_off", "queued Two. failed", "-- idle"];
        before.extend(after.map(str::to_owned));
        assert_eq!(talk.picture(), before);
        assert_eq!(talk.state(), ConversationState::Idle);
        let controls = talk.engine.chat_controls();
        assert_eq!(controls.mode, Some(PermissionModeId::Default));
        assert!(!controls.modes.contains(&PermissionModeId::Plan));
        // Nothing goes by itself, and what the person sends goes in the mode it says.
        talk.advance(60_000);
        let count = talk.prompts().len();
        send_again(&mut talk);
        talk.answer_settings();
        assert_eq!(talk.prompts().len(), count + 1);
        let mode = talk.last("session/set_mode").expect("the mode");
        assert_eq!(mode["params"]["modeId"], "default");
        talk.replies(2, "Done.");
        assert_eq!(talk.state(), ConversationState::Idle);
    }
}

/// The computer had too much to do, and the plugin may well be on: the message waits, and the
/// conversation plans on, as the relay looks again before the next one.
#[test]
fn a_look_that_takes_too_long_costs_nobody_the_plan_mode() {
    let mut talk = Talk::started();
    talk.set_mode("plan").expect("a choice");
    talk.answer_settings();
    talk.send("Two.").expect("taken");
    for count in 1..3 {
        let prompt = talk.last("session/prompt").expect("a message");
        talk.refuse(&prompt["id"], UNSURE, "It could not be told in time.");
        let mut expected = vec!["notice agy_plugin_unsure"; count];
        expected.extend(["queued Two. failed", "-- idle"]);
        assert_eq!(talk.picture(), expected, "said each time");
        let controls = talk.engine.chat_controls();
        assert_eq!(controls.mode, Some(PermissionModeId::Plan));
        assert!(controls.modes.contains(&PermissionModeId::Plan));
        talk.advance(60_000);
        assert_eq!(talk.prompts().len(), count, "nothing goes by itself");
        send_again(&mut talk);
        assert_eq!(talk.prompts().len(), count + 1, "in the same mode");
    }
    talk.replies(3, "Done.");
    assert_eq!(talk.state(), ConversationState::Idle);
}

/// The look took so long that the message stands in the conversation: it says what came of it.
#[test]
fn one_that_is_shown_by_then_fails_where_it_stands() {
    for (code, notice) in [(UNGUARDED, "agy_plugin_off"), (UNSURE, "agy_plugin_unsure")] {
        let mut talk = Talk::started();
        talk.set_mode("plan").expect("a choice");
        talk.answer_settings();
        talk.send("Two.").expect("taken");
        talk.advance(2_000);
        let prompt = talk.last("session/prompt").expect("a message");
        talk.refuse(&prompt["id"], code, "It was not sent.");
        let picture = talk.picture();
        assert!(picture[0].contains("Two."), "{picture:?}");
        let has = |words: &str| picture.iter().any(|line| line.contains(words));
        assert!(has(notice) && has("It was not sent."), "{picture:?}");
        assert!(!has("queued"), "{picture:?}");
        assert_eq!(talk.state(), ConversationState::Failed);
    }
}

/// As `modes.py` of the relay says them.
const UNGUARDED: i64 = -32099;
const UNSURE: i64 = -32098;

#[test]
fn the_relay_and_the_engine_mean_the_same() {
    let relay = include_str!("../../../apps/desktop/guest/agy/modes.py");
    for (name, code) in [("UNGUARDED", UNGUARDED), ("UNSURE", UNSURE)] {
        let said = format!("{name} = {{\n    \"code\": {code},");
        assert!(relay.contains(&said), "{name}");
    }
    assert!(relay.contains(&format!("LOOKS = \"{LOOKS}\"")));
}

#[test]
fn another_program_is_given_the_servers_of_then() {
    let servers = |talk: &Talk, method: &str| {
        let asked = talk.last(method).expect("asked");
        asked["params"]["mcpServers"].clone()
    };
    let mut talk = Talk::started();
    assert_eq!(servers(&talk, "session/new"), json!([]));
    talk.fact(AgyFact::RelayLost);
    let now = json!({ "name": format!("{OWN_SERVERS}task"), "command": "x", "args": [] });
    talk.fact(AgyFact::Servers(vec![now.clone()]));
    talk.open();
    assert_eq!(servers(&talk, "session/load"), json!([now]));
    talk.send("Go.").expect("taken");
    talk.call(
        "call-1",
        "mcp_claude-manager_task_ask",
        &json!({}),
        "in_progress",
    );
    let picture = talk.picture();
    assert!(picture[1].starts_with("mcp__task__ask"), "{picture:?}");
}

/// It says yes to a mode and is on another one: nobody asks for ever, and the person is told.
#[test]
fn a_mode_agy_does_not_go_to_is_said_once() {
    let mut talk = Talk::started();
    talk.set_mode("plan").expect("a choice");
    talk.take_sent();
    let is_on = json!({ "mode": "default" });
    let ask = talk.last("session/set_mode").expect("the mode");
    talk.answer(&ask["id"], json!({}));
    talk.update(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "default" }));
    assert_eq!(takes_and_is_on(&mut talk, &is_on), 1);
    talk.send("Go.").expect("taken");
    assert_eq!(takes_and_is_on(&mut talk, &is_on), 0);
    assert_eq!(talk.prompts(), ["Go."]);
    let picture = talk.picture();
    let notices = picture.iter().filter(|line| line.starts_with("notice "));
    assert_eq!(notices.count(), 1, "{picture:#?}");
    assert_eq!(picture[1..], ["> Go.", "-- replying"]);
}
