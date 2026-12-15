//! The gate's table against the method and event tables: nothing open is forgotten, nothing
//! closed is let through, and what names an account names it where the method takes it.

use std::collections::BTreeSet;

use cm_plugin_channel::ErrorCode;
use cm_plugin_channel::exports::AttachKind;
use cm_proto::plugin_api::{self, EventExposure, Exposure};
use serde_json::{Value, json};

use super::fakes::{Run, grant};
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

/// The names of the fields of a method's parameters, from `api/api.json`.
fn parameters(api: &Value, method: &str) -> Vec<String> {
    let function = api["interfaces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|interface| interface["functions"].as_array().unwrap())
        .find(|function| function["api"] == method)
        .unwrap_or_else(|| panic!("{method} is not in api.json"));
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
