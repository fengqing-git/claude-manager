use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;

/// As `agy` opens a conversation, cut down to two models.
fn opened(mode: &str, model: &str, effort: &str, efforts: &[&str]) -> Value {
    let rows = |rows: &[&str]| -> Value {
        rows.iter()
            .map(|row| json!({ "value": row, "name": row }))
            .collect()
    };
    json!({
        "models": { "availableModels": [
            { "modelId": "neon-high" }, { "modelId": "neon-low" }, { "modelId": "neon-xhigh" },
            { "modelId": "argon-low" }, { "modelId": "argon-medium" },
        ] },
        "modes": { "currentModeId": mode },
        "configOptions": [
            { "id": "model", "currentValue": model, "options": rows(&["neon", "argon"]) },
            { "id": "thought_level", "currentValue": effort, "options": rows(efforts) },
            { "id": "mode", "currentValue": mode },
        ],
    })
}

fn neon() -> Value {
    opened("default", "neon", "high", &["low", "high", "xhigh"])
}

fn controls(mode: Option<PermissionModeId>, model: Option<&str>, effort: Option<&str>) -> Controls {
    let named = |word: Option<&str>| word.map(str::to_owned);
    Controls::new(mode, named(model), named(effort), Vec::new())
}

/// Tells `agy` all it has to be told, each taken as it is; what that was.
fn tell(controls: &mut Controls) -> Vec<String> {
    let mut told = Vec::new();
    while let Some((method, params)) = controls.next_request("s") {
        assert!(!controls.is_settled());
        assert_eq!(controls.next_request("s"), None);
        let word = text(&params, "modeId").or(text(&params, "value"));
        told.push(format!("{method} {}", word.unwrap_or_default()));
        assert_eq!(controls.on_answer(Ok(&json!({}))), None);
    }
    assert!(controls.is_settled());
    told
}

const REFUSED: Refused<'_> = Refused {
    code: -32602,
    message: "no such one",
};

#[test]
fn the_mode_is_stated_every_time_a_conversation_opens() {
    let mut controls = controls(None, None, None);
    for _ in 0..2 {
        controls.link_lost();
        controls.on_opened(&neon());
        assert_eq!(tell(&mut controls), ["session/set_mode default"]);
    }
    let view = controls.view();
    assert_eq!(view.mode, Some(PermissionModeId::Default));
    assert_eq!(view.model.as_deref(), Some("neon"));
    assert_eq!(view.effort.as_deref(), Some("high"));
    assert_eq!(view.efforts, ["low", "high", "xhigh"]);
    assert_eq!(view.picked_model, None);
}

#[test]
fn a_mode_nobody_here_offers_is_never_kept() {
    for mode in [PermissionModeId::Auto, PermissionModeId::DontAsk] {
        let mut controls = controls(Some(mode), None, None);
        controls.on_opened(&opened("auto", "neon", "high", &["high"]));
        assert_eq!(tell(&mut controls), ["session/set_mode default"]);
        assert!(matches!(
            controls.set_mode(mode),
            Err(CommandRefused::NotOffered)
        ));
    }
    // It went into one by itself: it is told again before the next message.
    let mut controls = controls(None, None, None);
    controls.on_opened(&neon());
    tell(&mut controls);
    controls.on_update(Update::Mode("auto"));
    assert!(!controls.is_settled());
    assert_eq!(tell(&mut controls), ["session/set_mode default"]);
}

/// Some accounts have it, and the conversation may be taken up with another one.
#[test]
fn the_mode_the_model_decides_in_is_there_where_agy_lists_it() {
    let with_auto = || {
        let mut opened = neon();
        let rows = ["default", "accept-edits", "auto", "plan"].map(|id| json!({ "id": id }));
        opened["modes"]["availableModes"] = json!(rows);
        opened
    };
    let mut controls = controls(Some(PermissionModeId::Auto), None, None);
    controls.on_opened(&with_auto());
    assert_eq!(tell(&mut controls), ["session/set_mode auto"]);
    let expected = [
        PermissionModeId::Default,
        PermissionModeId::AcceptEdits,
        PermissionModeId::Auto,
        PermissionModeId::Plan,
        PermissionModeId::Bypass,
    ];
    assert_eq!(controls.view().modes, expected);
    assert_eq!(controls.view().mode, Some(PermissionModeId::Auto));
    controls.link_lost();
    controls.on_opened(&neon());
    assert_eq!(tell(&mut controls), ["session/set_mode default"]);
    assert!(!controls.view().modes.contains(&PermissionModeId::Auto));
}

#[test]
fn an_effort_is_fitted_to_the_model_that_is_left() {
    let mut controls = controls(None, Some("gone"), Some("max"));
    controls.on_opened(&neon());
    let mut told = Vec::new();
    while let Some((_, params)) = controls.next_request("s") {
        let word = text(&params, "modeId").or(text(&params, "value"));
        let word = word.unwrap_or_default().to_owned();
        let answer = json!({});
        let outcome = if word == "gone" {
            Err(REFUSED)
        } else {
            Ok(&answer)
        };
        controls.on_answer(outcome);
        told.push(word);
    }
    assert_eq!(told, ["default", "gone", "xhigh"]);
    assert_eq!(controls.view().model.as_deref(), Some("neon"));
}

#[test]
fn what_was_chosen_is_told_in_order_with_an_effort_the_model_takes() {
    let mode = Some(PermissionModeId::AcceptEdits);
    let mut controls = controls(mode, Some("argon"), Some("xhigh"));
    assert!(controls.on_opened(&neon()));
    let told = [
        "session/set_mode accept-edits",
        "session/set_config_option argon",
        "session/set_config_option medium",
    ];
    assert_eq!(tell(&mut controls), told);
    assert!(!controls.on_opened(&neon()) || controls.models().len() == 2);
}

#[test]
fn asking_nobody_is_the_apps_own_affair() {
    let mut controls = controls(Some(PermissionModeId::Bypass), None, None);
    controls.on_opened(&neon());
    assert_eq!(tell(&mut controls), ["session/set_mode default"]);
    assert!(controls.asks_nobody());
    assert_eq!(controls.view().mode, Some(PermissionModeId::Bypass));
}

#[test]
fn what_is_chosen_while_a_turn_runs_holds_from_the_next_message_on() {
    let mut controls = controls(None, None, None);
    controls.on_opened(&neon());
    tell(&mut controls);
    controls.turn_started();
    controls.set_mode(PermissionModeId::Bypass).expect("a mode");
    controls.set_model("argon").expect("a model");
    assert!(!controls.asks_nobody());
    let view = controls.view();
    assert_eq!(view.model.as_deref(), Some("neon"));
    let switching = view.switching.expect("a switch");
    assert_eq!(switching.mode, Some(PermissionModeId::Bypass));
    assert_eq!(switching.model.as_deref(), Some("argon"));
    assert_eq!(switching.effort.as_deref(), Some("medium"));
    controls.turn_ended();
    assert!(controls.asks_nobody());
    assert_eq!(controls.view().switching, None);
    assert!(matches!(
        controls.set_model("xenon"),
        Err(CommandRefused::NotOffered)
    ));
    assert!(matches!(
        controls.set_effort("xhigh"),
        Err(CommandRefused::NotOffered)
    ));
}

#[test]
fn what_is_turned_down_gives_way_to_what_there_is() {
    let mut controls = controls(Some(PermissionModeId::Plan), None, None);
    controls.on_opened(&neon());
    assert!(controls.next_request("s").is_some());
    let turned = controls.on_answer(Err(REFUSED));
    assert_eq!(turned, Some(Turned::Mode("no such one".to_owned())));
    // Until somebody gives it up it is asked for again, and nothing goes.
    assert!(!controls.is_settled());
    controls.give_up_mode();
    assert_eq!(tell(&mut controls), ["session/set_mode default"]);

    controls.set_model("argon").expect("a model");
    assert!(controls.next_request("s").is_some());
    let turned = controls.on_answer(Err(REFUSED));
    assert_eq!(turned, Some(Turned::Model("no such one".to_owned())));
    assert_eq!(controls.view().model.as_deref(), Some("neon"));
}

#[test]
fn a_switch_from_another_conversation_waits_for_the_turn_and_is_reported() {
    let mut controls = controls(None, None, None);
    controls.on_opened(&neon());
    tell(&mut controls);
    controls.turn_started();
    controls.want(WantedSwitch {
        model: Some("argon".to_owned()),
        effort: Some("low".to_owned()),
        is_from_menu: true,
    });
    let standing = |controls: &Controls| {
        let report = controls.switch_report().expect("a report");
        let of = |part: &Option<crate::conversation::SwitchPart>| {
            part.as_ref().map(|part| part.standing.clone())
        };
        (of(&report.model), of(&report.effort))
    };
    let both = |standing: SwitchStanding| (Some(standing.clone()), Some(standing));
    assert_eq!(standing(&controls), both(SwitchStanding::Waiting));
    controls.turn_ended();
    assert_eq!(standing(&controls), both(SwitchStanding::Asked));
    tell(&mut controls);
    assert_eq!(standing(&controls), both(SwitchStanding::Done));
    assert_eq!(controls.unmet_switch(), None);
    assert_eq!(controls.view().model.as_deref(), Some("argon"));
}
