//! The gate's table against the method and event tables: nothing open is forgotten, nothing
//! closed is let through, what names an account names it where the method takes it, and no
//! answer or event that holds a task tells what the task runs.

use std::collections::BTreeSet;

use cm_plugin_channel::ErrorCode;
use cm_plugin_channel::exports::AttachKind;
use cm_proto::plugin_api::{self, EventExposure, Exposure};
use serde_json::{Value, json};

use super::fakes::{Run, grant};
use super::samples::{self, has_secret, internal};
use crate::plugins::registry::{self, PENDING_EVENTS, PENDING_METHODS, Target};

const API: &str = include_str!("../../../../../api/api.json");

#[test]
fn every_open_method_is_registered_or_waits_for_its_checks() {
    let open: BTreeSet<&str> = plugin_api::exposed()
        .iter()
        .filter_map(|entry| entry.exposure.api())
        .collect();
    let registered: Vec<&str> = registry::methods().map(|(name, _)| name).collect();
    let pending: Vec<&str> = PENDING_METHODS.iter().map(|(name, _)| *name).collect();
    let listed: BTreeSet<&str> = registered.iter().chain(&pending).copied().collect();
    assert_eq!(
        listed.len(),
        registered.len() + pending.len(),
        "listed twice"
    );
    assert_eq!(open, listed);
}

/// Even with every permission they need, what waits for its checks reaches no daemon.
#[tokio::test(start_paused = true)]
async fn every_method_waiting_for_its_checks_is_unavailable() {
    let permissions = [
        "chat.read",
        "chat.send",
        "crew.read",
        "crew.write",
        "folders",
        "mcp",
    ];
    let run = Run::start(grant(AttachKind::App, &permissions, &[])).await;
    for (api, _) in PENDING_METHODS {
        let error = run.plugin.call(api, json!({})).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Unavailable, "{api}");
    }
    assert_eq!(run.host.calls(), []);
}

#[test]
fn every_open_event_is_registered_or_waits_for_its_checks() {
    let open: BTreeSet<&str> = plugin_api::exposed_events()
        .iter()
        .filter_map(|entry| entry.exposure.api())
        .collect();
    let registered: Vec<&str> = registry::events().map(|(name, _)| name).collect();
    let pending: Vec<&str> = PENDING_EVENTS.iter().map(|(name, _)| *name).collect();
    let listed: BTreeSet<&str> = registered.iter().chain(&pending).copied().collect();
    assert_eq!(
        listed.len(),
        registered.len() + pending.len(),
        "listed twice"
    );
    assert_eq!(open, listed);
}

#[test]
fn nothing_closed_or_streaming_is_registered() {
    for (name, _) in registry::methods() {
        let exposed = plugin_api::by_api(name).unwrap();
        assert!(
            matches!(exposed.exposure, Exposure::Plugin { .. }),
            "{name}"
        );
        assert!(!exposed.stream, "{name}");
        assert!(
            !registry::NEVER_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix)),
            "{name}"
        );
    }
    for (name, _) in registry::events() {
        let entry = plugin_api::event_by_api(name).unwrap();
        assert!(
            matches!(entry.exposure, EventExposure::Plugin { .. }),
            "{name}"
        );
    }
}

/// A method as `api/api.json` describes it.
fn function<'a>(api: &'a Value, method: &str) -> &'a Value {
    api["interfaces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|interface| interface["functions"].as_array().unwrap())
        .find(|function| function["api"] == method)
        .unwrap_or_else(|| panic!("{method} is not in api.json"))
}

/// The names of the fields of a method's parameters, from `api/api.json`.
fn parameters(api: &Value, method: &str) -> Vec<String> {
    let function = function(api, method);
    let Some(name) = function["params"]["ref"].as_str() else {
        return Vec::new();
    };
    api["types"][name]["record"]
        .as_array()
        .map(|fields| {
            fields
                .iter()
                .map(|field| field["wire"].as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn accounts_are_named_where_the_methods_take_them() {
    let api: Value = serde_json::from_str(API).unwrap();
    for (name, target) in registry::methods() {
        let fields = parameters(&api, name);
        match target {
            Target::Account(field) | Target::MaybeAccount(field) => {
                assert!(
                    fields.iter().any(|known| known == field),
                    "{name}: {fields:?}"
                );
            }
            // `chat.instance`: the account is a field of a parameter's own type.
            Target::Inner(outer, _) => {
                assert!(
                    fields.iter().any(|known| known == outer),
                    "{name}: {fields:?}"
                );
            }
            Target::Neutral => assert!(fields.is_empty(), "{name}: {fields:?}"),
            Target::App => {}
        }
    }
}

/// The types `shape` names, wherever in it.
fn named(shape: &Value, found: &mut Vec<String>) {
    match shape {
        Value::Object(fields) => {
            if let Some(Value::String(name)) = fields.get("ref") {
                found.push(name.clone());
            }
            fields.values().for_each(|field| named(field, found));
        }
        Value::Array(items) => items.iter().for_each(|item| named(item, found)),
        _ => {}
    }
}

/// Whether a value of `shape` can hold one of the type `wanted`, through any of its fields.
fn holds(api: &Value, shape: &Value, wanted: &str) -> bool {
    let mut next = Vec::new();
    named(shape, &mut next);
    let mut seen = BTreeSet::new();
    while let Some(name) = next.pop() {
        if name == wanted {
            return true;
        }
        if seen.insert(name.clone()) {
            named(&api["types"][name.as_str()], &mut next);
        }
    }
    false
}

/// What the pretend daemon answers `method`, whose answer is `shape`: its tasks with all that
/// plugins must not read.
fn with_tasks(method: &str, shape: &Value) -> Value {
    let task = || samples::task_json("t1a2b3");
    match shape.to_string().as_str() {
        r#"{"ref":"crew-task"}"# => task(),
        r#"{"ref":"crew-sent"}"# => samples::sent_json(),
        r#"{"list":{"ref":"crew-batch-outcome"}}"# => json!([{"id": "t1a2b3", "task": task()}]),
        r#"{"ref":"crew-task-page"}"# => json!({"tasks": [task()], "total": 1}),
        r#"{"ref":"crew-task-detail"}"# => samples::detail_json(),
        other => panic!(
            "{method} answers with tasks in {other}: leave out of them what `checks::crew` \
             leaves out of a task, and add a sample here"
        ),
    }
}

/// Parameters as the method's own check reads them.
fn params_of(method: &str) -> Value {
    match method {
        "crew.closeTask" => json!({"task": "t1a2b3", "how": "accepted"}),
        "crew.batch" => json!({"tasks": ["t1a2b3"], "action": "stop"}),
        _ => json!({"task": "t1a2b3"}),
    }
}

#[tokio::test(start_paused = true)]
async fn no_answer_or_event_that_holds_a_task_tells_what_it_runs() {
    let api: Value = serde_json::from_str(API).unwrap();
    let run = Run::start(grant(AttachKind::App, &["crew.read", "crew.write"], &[])).await;
    let mut holding = Vec::new();
    for (name, _) in registry::methods() {
        let shape = &function(&api, name)["result"];
        if !holds(&api, shape, "crew-task") {
            continue;
        }
        run.host.answer(internal(name), Ok(with_tasks(name, shape)));
        let answer = run
            .plugin
            .call(name, params_of(name))
            .await
            .unwrap_or_else(|error| panic!("{name}: {}", error.message));
        assert!(!has_secret(&answer), "{name}: {answer}");
        holding.push(name);
    }
    let known = [
        "crew.tasks",
        "crew.taskDetail",
        "crew.send",
        "crew.sendBack",
        "crew.stopTask",
        "crew.moveTask",
        "crew.forkTask",
        "crew.closeTask",
        "crew.batch",
    ];
    for name in known {
        assert!(holding.contains(&name), "{name}: {holding:?}");
    }
    // Events are cut by what they are (`checks::event`): one more that holds tasks is cut there.
    let events: Vec<&str> = api["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| holds(&api, &event["payload"], "crew-task"))
        .filter_map(|event| event["api"].as_str())
        .filter(|name| registry::event(name).is_some())
        .collect();
    assert_eq!(events, ["crew.task"]);
}
