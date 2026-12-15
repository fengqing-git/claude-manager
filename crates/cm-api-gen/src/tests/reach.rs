//! Checks that the API reaches exactly as far as plugins may, in what it offers and in what its
//! docs speak of.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use cm_proto::plugin_api;
use serde_json::Value;
use wit_parser::Resolve;

use super::{API, functions, repository, root};
use crate::json;

/// What plugins may reach, one item a line, as `cm-proto` fixes it.
const REACHABLE: &str = include_str!("../../../cm-proto/tests/fixtures/plugin_api.txt");

#[test]
fn the_published_api_offers_exactly_what_the_list_names() {
    let api = published();
    let listed: BTreeSet<String> = REACHABLE
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(str::to_owned)
        .collect();
    let methods = list(&api, "interfaces").flat_map(|interface| list(interface, "functions"));
    let methods = methods.map(|function| {
        let [scope, access, api, method] =
            ["scope", "access", "api", "method"].map(|key| text(function, key));
        format!("{scope}: {access} {api} ({method})")
    });
    let events = list(&api, "events");
    let events = events.map(|event| {
        let [scope, api, internal] = ["scope", "api", "event"].map(|key| text(event, key));
        format!("{scope}: event {api} ({internal})")
    });
    let offered: BTreeSet<String> = methods.chain(events).collect();

    let missing: Vec<_> = listed.difference(&offered).collect();
    let extra: Vec<_> = offered.difference(&listed).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "api/api.json is out of step with cm-proto's plugin_api.txt, run 'just api-gen': it lacks \
         {missing:#?} and should not have {extra:#?}"
    );
}

#[test]
fn the_published_wit_has_the_functions_of_the_published_api() {
    let api = published();
    let expected: BTreeMap<&str, BTreeSet<&str>> = list(&api, "interfaces")
        .map(|interface| {
            let functions = list(interface, "functions").map(|function| text(function, "wit"));
            (text(interface, "name"), functions.collect())
        })
        .collect();

    let mut resolve = Resolve::new();
    let (package, _) = resolve.push_dir(root().join("wit/plugin")).unwrap();
    let by_hand: BTreeSet<String> = by_hand().map(|(name, _)| name).collect();
    let found: BTreeMap<&str, BTreeSet<&str>> = resolve.packages[package]
        .interfaces
        .iter()
        .filter(|(name, _)| *name != "types" && !by_hand.contains(&format!("{name}.wit")))
        .map(|(name, id)| {
            let functions = resolve.interfaces[*id].functions.keys();
            (name.as_str(), functions.map(String::as_str).collect())
        })
        .collect();
    assert_eq!(found, expected, "run 'just api-gen'");
}

/// Plugin authors write what the docs tell them to.
#[test]
fn the_docs_name_no_method_or_event_that_plugins_cannot_use() {
    let methods = functions(&API).map(|function| function.api);
    let usable: BTreeSet<&str> = methods
        .chain(API.events.iter().map(|event| event.api))
        .collect();
    let methods = plugin_api::exposed().iter().map(|entry| entry.method);
    let closed: BTreeSet<&str> = methods
        .chain(plugin_api::exposed_events().iter().map(|entry| entry.event))
        .filter(|name| !usable.contains(name))
        .collect();

    let texts = by_hand().map(|(_, text)| text);
    let mut named = Vec::new();
    for text in texts.chain([json::text(&*API).unwrap()]) {
        for line in text.lines() {
            let codes = line.split('`').skip(1).step_by(2);
            let closed = codes.filter(|code| closed.contains(code));
            named.extend(closed.map(|code| format!("{code} in {}", line.trim())));
        }
    }
    assert!(named.is_empty(), "reword these docs: {named:#?}");
}

fn published() -> Value {
    let text = fs::read_to_string(root().join("api/api.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The WIT files nothing is generated into: name and text.
fn by_hand() -> impl Iterator<Item = (String, String)> {
    repository().wit.into_iter()
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().unwrap().iter()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    let text = value[key].as_str();
    text.unwrap_or_else(|| panic!("api/api.json has no {key} in {value}; run 'just api-gen'"))
}
