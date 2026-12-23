//! What was published stays as it was: the API the method table makes now against
//! `api/baseline.json` (`api/README.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{API, root};

const KINDS: [&str; 4] = ["alias", "record", "enum", "variant"];

/// A change to the API as JSON.
type Change = fn(&mut Value);

#[test]
fn what_was_published_stays_as_it_was() {
    let text = fs::read_to_string(root().join("api/baseline.json")).unwrap();
    let baseline: Value = serde_json::from_str(&text).unwrap();
    let changes = changes(&baseline, &serde_json::to_value(&*API).unwrap());
    assert!(
        changes.is_empty(),
        "what was published may only grow (api/README.md): {changes:#?}"
    );
}

#[test]
fn growing_changes_nothing_that_was_published() {
    let baseline = serde_json::to_value(&*API).unwrap();
    let mut grown = baseline.clone();
    grown["package"] = json!("claude-manager:plugin@1.1.0");
    find(&mut grown["interfaces"], "name", "accounts")["functions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"api": "accounts.explode", "wit": "explode", "scope": "accounts.control"}));
    function(&mut grown, "accounts.get")["method"] = json!("instance.find");
    function(&mut grown, "accounts.get")["docs"] = json!("Finds one.");
    grown["events"]
        .as_array_mut()
        .unwrap()
        .push(json!({"api": "accounts.exploded"}));
    find(&mut grown["events"], "api", "accounts.changed")["event"] = json!("account.changed");
    grown["types"]["explosion"] = json!({"enum": [{"name": "big", "wire": "big"}]});
    let color = json!({"name": "color", "wire": "color", "type": "string"});
    push(&mut grown, "account-view", "record", color);
    let color = json!({"name": "color", "wire": "color", "type": {"option": "string"}});
    push(&mut grown, "update-account", "record", color);
    let exploded = json!({"name": "exploded", "wire": "exploded"});
    push(&mut grown, "account-state", "variant", exploded);
    assert_eq!(changes(&baseline, &grown), Vec::<String>::new());
}

/// A plugin reads such a case as `unknown`, if its types have that (`unknown.rs`).
#[test]
fn a_new_case_needs_unknown_in_what_was_published() {
    let mut baseline = serde_json::to_value(&*API).unwrap();
    let mut grown = baseline.clone();
    let melted = json!({"name": "melted", "wire": "melted"});
    push(&mut grown, "crew-stop-cause", "enum", melted);
    assert_eq!(changes(&baseline, &grown), Vec::<String>::new());
    remove(
        &mut baseline["types"]["crew-stop-cause"]["enum"],
        "name",
        "unknown",
    );
    let told = "type crew-stop-cause: case melted is new in what plugins are told, and the \
                published type has no unknown for it";
    assert!(changes(&baseline, &grown).contains(&told.to_owned()));
}

#[test]
fn tells_what_was_taken_away_or_changed() {
    let baseline = serde_json::to_value(&*API).unwrap();
    let cases: [(Change, &str); 13] = [
        (
            |api| api["package"] = json!("claude-manager:plugin@2.0.0"),
            r#"package was "claude-manager:plugin@1.0.0", is "claude-manager:plugin@2.0.0""#,
        ),
        (
            |api| {
                let accounts = find(&mut api["interfaces"], "name", "accounts");
                remove(&mut accounts["functions"], "api", "accounts.get");
            },
            "function accounts.get is gone",
        ),
        (
            |api| function(api, "accounts.get")["scope"] = json!("settings"),
            r#"function accounts.get: scope was "accounts.read", is "settings""#,
        ),
        (
            |api| function(api, "accounts.get")["params"] = Value::Null,
            r#"function accounts.get: params was {"ref":"account-target"}, is null"#,
        ),
        (
            |api| remove(&mut api["events"], "api", "accounts.removed"),
            "event accounts.removed is gone",
        ),
        (
            |api| find(&mut api["events"], "api", "accounts.changed")["payload"] = Value::Null,
            r#"event accounts.changed: payload was {"ref":"account-view"}, is null"#,
        ),
        (
            |api| api["types"]["account-state"] = json!({"enum": []}),
            "type account-state: kind was variant, is enum",
        ),
        (
            |api| {
                remove(
                    &mut api["types"]["account-view"]["record"],
                    "name",
                    "status",
                )
            },
            "type account-view: field status is gone",
        ),
        (
            |api| {
                let managed = find(
                    &mut api["types"]["account-view"]["record"],
                    "name",
                    "managed",
                );
                managed["wire"] = json!("isManaged");
            },
            r#"type account-view: field managed: wire was "managed", is "isManaged""#,
        ),
        (
            |api| {
                remove(
                    &mut api["types"]["account-state"]["variant"],
                    "name",
                    "running",
                )
            },
            "type account-state: case running is gone",
        ),
        (
            |api| api["types"]["account-state"]["tag"] = json!("type"),
            r#"type account-state: tag was "kind", is "type""#,
        ),
        (
            |api| {
                let color = json!({"name": "color", "wire": "color", "type": "string"});
                push(api, "update-account", "record", color);
            },
            "type update-account: field color is new in what plugins send, and must be optional",
        ),
        (
            |api| {
                let failed = find(
                    &mut api["types"]["account-state"]["variant"],
                    "name",
                    "failed",
                );
                failed["type"] = Value::Null;
            },
            r#"type account-state: case failed: type was {"ref":"account-state-failed"}, is null"#,
        ),
    ];
    for (change, told) in cases {
        let mut changed = baseline.clone();
        change(&mut changed);
        assert_eq!(changes(&baseline, &changed), [told]);
    }
}

/// How `current` takes away from or changes what `baseline` published.
fn changes(baseline: &Value, current: &Value) -> Vec<String> {
    let mut changes = Vec::new();
    if package(baseline) != package(current) {
        let (was, is) = (&baseline["package"], &current["package"]);
        changes.push(format!("package was {was}, is {is}"));
    }
    let keys = [
        "interface",
        "wit",
        "scope",
        "access",
        "rate",
        "params",
        "result",
    ];
    let (was, is) = (functions(baseline), functions(current));
    compare_all("function", &keys, &was, &is, &mut changes);
    let (was, is) = (
        named(&baseline["events"], "api"),
        named(&current["events"], "api"),
    );
    compare_all("event", &["scope", "payload"], &was, &is, &mut changes);

    let (sent, told) = (sent(baseline), told(baseline));
    for (name, was) in baseline["types"].as_object().into_iter().flatten() {
        let what = format!("type {name}");
        match current["types"].get(name) {
            Some(is) => {
                compare_type(&what, was, is, sent.contains(name), &mut changes);
                if told.contains(name) {
                    compare_cases(&what, was, is, &mut changes);
                }
            }
            None => changes.push(format!("{what} is gone")),
        }
    }
    changes
}

/// A case that came after the plugin was built is `unknown` to it, or fails the whole answer.
fn compare_cases(what: &str, was: &Value, is: &Value, changes: &mut Vec<String>) {
    for kind in ["enum", "variant"] {
        let before = named(&was[kind], "name");
        if before.is_empty() || before.contains_key("unknown") {
            continue;
        }
        for name in named(&is[kind], "name").into_keys() {
            if !before.contains_key(&name) {
                changes.push(format!(
                    "{what}: case {name} is new in what plugins are told, and the published type \
                     has no unknown for it"
                ));
            }
        }
    }
}

fn compare_type(what: &str, was: &Value, is: &Value, sent: bool, changes: &mut Vec<String>) {
    let kind_of = |ty: &Value| KINDS.into_iter().find(|kind| ty.get(kind).is_some());
    let Some(kind) = kind_of(was) else {
        return;
    };
    if kind_of(is) != Some(kind) {
        let now = kind_of(is).unwrap_or("nothing");
        changes.push(format!("{what}: kind was {kind}, is {now}"));
        return;
    }
    let (before, now) = (named(&was[kind], "name"), named(&is[kind], "name"));
    match kind {
        "alias" => compare(what, &["alias"], was, is, changes),
        "record" => {
            let fields = format!("{what}: field");
            compare_all(
                &fields,
                &["wire", "type", "optional"],
                &before,
                &now,
                changes,
            );
            for (name, field) in &now {
                if sent && !before.contains_key(name) && !may_be_left_out(field) {
                    changes.push(format!(
                        "{fields} {name} is new in what plugins send, and must be optional"
                    ));
                }
            }
        }
        _ => {
            compare(what, &["tag", "content"], was, is, changes);
            let cases = format!("{what}: case");
            compare_all(&cases, &["wire", "type"], &before, &now, changes);
        }
    }
}

/// Each of `was`, by name, that `is` lost or holds with another of `keys`.
fn compare_all(
    what: &str,
    keys: &[&str],
    was: &BTreeMap<String, Value>,
    is: &BTreeMap<String, Value>,
    changes: &mut Vec<String>,
) {
    for (name, before) in was {
        let what = format!("{what} {name}");
        match is.get(name) {
            Some(now) => compare(&what, keys, before, now, changes),
            None => changes.push(format!("{what} is gone")),
        }
    }
}

fn compare(what: &str, keys: &[&str], was: &Value, is: &Value, changes: &mut Vec<String>) {
    for key in keys {
        let (before, now) = (was.get(key), is.get(key));
        if before != now {
            let [before, now] = [before, now].map(|value| match value {
                Some(value) => value.to_string(),
                None => "nothing".to_owned(),
            });
            changes.push(format!("{what}: {key} was {before}, is {now}"));
        }
    }
}

/// Its name and major version: plugins built for 1.0.0 also link to a later 1.x.
fn package(api: &Value) -> Option<(&str, &str)> {
    let (name, version) = api["package"].as_str()?.split_once('@')?;
    Some((name, version.split('.').next()?))
}

/// Each function by its public name, with the name of its interface.
fn functions(api: &Value) -> BTreeMap<String, Value> {
    let mut functions = BTreeMap::new();
    for interface in api["interfaces"].as_array().into_iter().flatten() {
        let all = named(&interface["functions"], "api");
        functions.extend(all.into_iter().map(|(name, mut function)| {
            function["interface"] = interface["name"].clone();
            (name, function)
        }));
    }
    functions
}

fn named(list: &Value, key: &str) -> BTreeMap<String, Value> {
    let items = list.as_array().into_iter().flatten();
    let name = |item: &Value| item[key].as_str().unwrap_or_default().to_owned();
    items.map(|item| (name(item), item.clone())).collect()
}

/// The types plugins send, by name: those the params of the calls use.
fn sent(api: &Value) -> BTreeSet<String> {
    let mut used = Vec::new();
    for function in functions(api).values() {
        references(&function["params"], &mut used);
    }
    reached(api, used)
}

/// The types plugins are told, by name: those the answers and the events use.
fn told(api: &Value) -> BTreeSet<String> {
    let mut used = Vec::new();
    for function in functions(api).values() {
        references(&function["result"], &mut used);
    }
    for event in api["events"].as_array().into_iter().flatten() {
        references(&event["payload"], &mut used);
    }
    reached(api, used)
}

/// The types `used`, with those in them.
fn reached(api: &Value, mut used: Vec<String>) -> BTreeSet<String> {
    let mut reached = BTreeSet::new();
    while let Some(name) = used.pop() {
        if reached.insert(name.clone()) {
            references(&api["types"][&name], &mut used);
        }
    }
    reached
}

fn references(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                match value.as_str() {
                    Some(name) if key == "ref" => found.push(name.to_owned()),
                    _ => references(value, found),
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|value| references(value, found)),
        _ => {}
    }
}

/// Whether the daemon takes a call without it, as older plugins send it.
fn may_be_left_out(field: &Value) -> bool {
    field["optional"] == true || field["type"].get("option").is_some()
}

fn function<'a>(api: &'a mut Value, name: &str) -> &'a mut Value {
    let interfaces = api["interfaces"].as_array_mut().unwrap().iter_mut();
    let mut functions = interfaces.flat_map(|interface| {
        let functions = interface["functions"].as_array_mut().unwrap();
        functions.iter_mut()
    });
    functions.find(|function| function["api"] == name).unwrap()
}

fn find<'a>(list: &'a mut Value, key: &str, name: &str) -> &'a mut Value {
    let mut items = list.as_array_mut().unwrap().iter_mut();
    items.find(|item| item[key] == name).unwrap()
}

fn remove(list: &mut Value, key: &str, name: &str) {
    list.as_array_mut()
        .unwrap()
        .retain(|item| item[key] != name);
}

fn push(api: &mut Value, ty: &str, kind: &str, item: Value) {
    api["types"][ty][kind].as_array_mut().unwrap().push(item);
}
