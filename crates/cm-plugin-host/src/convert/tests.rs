use pretty_assertions::assert_eq;
use serde_json::json;
use wasmtime::component::types::ComponentItem;
use wasmtime::component::{Component, Type, Val};

use super::*;

/// The app's side: `api.json` as this version of the app has it.
fn api() -> Api {
    Api::from_json(json!({
        "interfaces": [],
        "types": {
            "status": {"record": [
                {"name": "state", "wire": "state", "type": {"ref": "state"}},
                {"name": "sessions", "wire": "sessions", "type": "u32"},
                {"name": "signed-in-as", "wire": "signedInAs", "type": {"option": "string"}},
                {"name": "labels", "wire": "labels", "type": {"option": {"map": "string"}},
                    "optional": true}
            ]},
            "state": {"tag": "kind", "variant": [
                {"name": "stopped", "wire": "stopped"},
                {"name": "running", "wire": "running"},
                {"name": "failed", "wire": "failed", "type": {"ref": "failure"}},
                {"name": "deleting", "wire": "deleting"},
                {"name": "unknown"}
            ]},
            "failure": {"record": [{"name": "reason", "wire": "reason", "type": "string"}]},
            "color": {"enum": [
                {"name": "light", "wire": "light"},
                {"name": "dark", "wire": "dark"},
                {"name": "unknown"}
            ]},
            "cause": {"enum": [
                {"name": "network", "wire": "network"},
                {"name": "disk-moving", "wire": "disk_moving"},
                {"name": "unknown"}
            ]},
            "lead-change": {"record": [
                {"name": "cause", "wire": "cause", "type": {"option": {"ref": "handover-cause"}},
                    "optional": true},
                {"name": "at", "wire": "at", "type": "string"}
            ]},
            "handover-cause": {"enum": [
                {"name": "record-missing", "wire": "record_missing"},
                {"name": "usage-limit", "wire": "usage_limit"},
                {"name": "unknown"}
            ]},
            "account-id": {"alias": "string"}
        }
    }))
    .unwrap()
}

/// The plugin's side, as an older plugin was built: `state` has no `deleting`, `cause` no
/// `disk-moving`, `handover-cause` no `usage-limit`, `status` has no `labels` but a field of its
/// own, and `color` has no `unknown`.
const PLUGIN: &str = r#"(component
  (import "claude-manager:plugin/test@1.0.0" (instance
    (type $failure' (record (field "reason" string)))
    (export "failure" (type $failure (eq $failure')))
    (type $state' (variant (case "stopped") (case "running") (case "failed" $failure)
      (case "unknown")))
    (export "state" (type $state (eq $state')))
    (type $status' (record (field "state" $state) (field "sessions" u32)
      (field "signed-in-as" (option string)) (field "nickname" (option string))))
    (export "status" (type $status (eq $status')))
    (type $color' (enum "light" "dark"))
    (export "color" (type $color (eq $color')))
    (type $cause' (enum "network" "unknown"))
    (export "cause" (type $cause (eq $cause')))
    (type $handover' (enum "record-missing" "unknown"))
    (export "handover-cause" (type $handover (eq $handover')))
    (type $change' (record (field "cause" (option $handover)) (field "at" string)))
    (export "lead-change" (type $change (eq $change')))
    (export "take-status" (func (param "p" $status)))
    (export "take-color" (func (param "p" $color)))
    (export "take-cause" (func (param "p" (option $cause))))
    (export "take-change" (func (param "p" $change)))
    (export "take-labels" (func (param "p" (option (list (tuple string string))))))
    (export "take-id" (func (param "p" string)))
  ))
)"#;

/// The plugin's type of the parameter of `take-<name>`.
fn plugin_type(name: &str) -> Type {
    let engine = wasmtime::Engine::default();
    let component = Component::new(&engine, PLUGIN).unwrap();
    let ty = component.component_type();
    let (_, item) = ty.imports(&engine).next().unwrap();
    let ComponentItem::ComponentInstance(instance) = item.ty else {
        panic!("an instance")
    };
    let function = instance
        .exports(&engine)
        .find(|(export, _)| *export == format!("take-{name}"))
        .unwrap();
    let ComponentItem::ComponentFunc(function) = function.1.ty else {
        panic!("a function")
    };
    function.params().next().unwrap().1
}

fn reference(name: &str) -> Value {
    json!({"ref": name})
}

fn status(state: Val, nickname: Option<&str>) -> Val {
    Val::Record(vec![
        ("state".into(), state),
        ("sessions".into(), Val::U32(2)),
        (
            "signed-in-as".into(),
            Val::Option(Some(Box::new(Val::String("a@b".into())))),
        ),
        (
            "nickname".into(),
            Val::Option(nickname.map(|name| Box::new(Val::String(name.into())))),
        ),
    ])
}

fn failed(reason: &str) -> Val {
    Val::Variant(
        "failed".into(),
        Some(Box::new(Val::Record(vec![(
            "reason".into(),
            Val::String(reason.into()),
        )]))),
    )
}

#[test]
fn answers_are_converted_by_name() {
    let json = json!({
        "sessions": 2,
        "state": {"kind": "failed", "reason": "disk full"},
        "signedInAs": "a@b",
        "somethingNewer": true
    });
    let val = to_val(&api(), &reference("status"), &json, &plugin_type("status")).unwrap();
    assert_eq!(val, status(failed("disk full"), None));
}

#[test]
fn a_state_the_plugin_does_not_know_becomes_unknown() {
    let json = json!({"sessions": 2, "state": {"kind": "deleting"}, "signedInAs": "a@b"});
    let val = to_val(&api(), &reference("status"), &json, &plugin_type("status")).unwrap();
    assert_eq!(val, status(Val::Variant("unknown".into(), None), None));
    let newer = json!({"sessions": 2, "state": {"kind": "frozen"}, "signedInAs": "a@b"});
    let val = to_val(&api(), &reference("status"), &newer, &plugin_type("status")).unwrap();
    assert_eq!(val, status(Val::Variant("unknown".into(), None), None));
}

/// Such as why a task of a crew stopped: the task still arrives.
#[test]
fn a_cause_the_plugin_does_not_know_becomes_unknown() {
    let ty = json!({"option": {"ref": "cause"}});
    let plugin = plugin_type("cause");
    let read = |wire: Value| to_val(&api(), &ty, &wire, &plugin).unwrap();
    let cause = |name: &str| Val::Option(Some(Box::new(Val::Enum(name.into()))));
    assert_eq!(read(json!("network")), cause("network"));
    // One this app has a name for, and one that even this app does not.
    assert_eq!(read(json!("disk_moving")), cause("unknown"));
    assert_eq!(read(json!("frozen")), cause("unknown"));
    assert_eq!(read(Value::Null), Val::Option(None));
}

#[test]
fn a_change_of_leads_arrives_whatever_its_cause() {
    let plugin = plugin_type("change");
    let at = "2026-12-23T06:00:00Z";
    for (wire, name) in [
        ("record_missing", "record-missing"),
        ("usage_limit", "unknown"),
    ] {
        let json = json!({"cause": wire, "at": at});
        let change = to_val(&api(), &reference("lead-change"), &json, &plugin).unwrap();
        let cause = Val::Option(Some(Box::new(Val::Enum(name.into()))));
        let expected = Val::Record(vec![
            ("cause".into(), cause),
            ("at".into(), Val::String(at.into())),
        ]);
        assert_eq!(change, expected, "{wire}");
    }
}

#[test]
fn an_enum_without_unknown_cannot_take_a_newer_case() {
    let color = plugin_type("color");
    assert_eq!(
        to_val(&api(), &reference("color"), &json!("dark"), &color).unwrap(),
        Val::Enum("dark".into())
    );
    assert!(matches!(
        to_val(&api(), &reference("color"), &json!("sepia"), &color),
        Err(Mismatch::Unknown(_))
    ));
}

#[test]
fn what_the_plugin_passes_is_converted_by_name() {
    let json = to_json(&api(), &reference("status"), &status(failed("x"), None)).unwrap();
    assert_eq!(
        json,
        json!({"state": {"kind": "failed", "reason": "x"}, "sessions": 2, "signedInAs": "a@b"})
    );
}

#[test]
fn a_field_the_app_does_not_know_is_refused_unless_empty() {
    let refused = to_json(
        &api(),
        &reference("status"),
        &status(failed("x"), Some("bob")),
    );
    assert!(matches!(refused, Err(Mismatch::Unknown(_))));
}

#[test]
fn a_plugin_cannot_send_unknown() {
    let state = status(Val::Variant("unknown".into(), None), None);
    assert!(matches!(
        to_json(&api(), &reference("status"), &state),
        Err(Mismatch::Unknown(_))
    ));
}

#[test]
fn maps_are_lists_of_pairs_for_the_plugin() {
    let ty = json!({"option": {"map": "string"}});
    let labels = plugin_type("labels");
    let json = json!({"a": "1", "b": "2"});
    let val = to_val(&api(), &ty, &json, &labels).unwrap();
    let pair = |key: &str, value: &str| {
        Val::Tuple(vec![Val::String(key.into()), Val::String(value.into())])
    };
    assert_eq!(
        val,
        Val::Option(Some(Box::new(Val::List(vec![
            pair("a", "1"),
            pair("b", "2")
        ]))))
    );
    assert_eq!(to_json(&api(), &ty, &val).unwrap(), json);
}

#[test]
fn aliases_and_shapes() {
    let id = plugin_type("id");
    assert_eq!(
        to_val(&api(), &reference("account-id"), &json!("abc"), &id).unwrap(),
        Val::String("abc".into())
    );
    assert!(matches!(
        to_val(&api(), &reference("account-id"), &json!(5), &id),
        Err(Mismatch::Shape(_))
    ));
    assert_eq!(
        to_json(&api(), &json!("json"), &Val::String("{\"a\":1}".into())).unwrap(),
        json!({"a": 1})
    );
    assert!(to_json(&api(), &json!("json"), &Val::String("{".into())).is_err());
}
