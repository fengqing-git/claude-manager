//! `protocol.test.ts`: `ready` and `hello`, the bridge's and the plugin's first words.

mod common;

use common::{assert_equal, assert_matches, parse, with};
use serde_json::{Value, json};

const READY: &str =
    r#"{"type":"ready","pluginDir":"/home/u/.cache/cm/plugin-1","rendezvous":"/r.json"}"#;

fn ready(fields: &[(&str, Option<Value>)]) -> Option<Value> {
    let base: Value = serde_json::from_str(READY).expect("valid JSON");
    parse(&with(&base, fields))
}

#[test]
fn ready_reads_where_the_plugin_is_and_takes_an_older_bridges_silence_on_the_rest_for_unknown() {
    assert_equal(
        ready(&[("cli", Some(json!("2.1.325")))]),
        &json!({
            "type": "ready",
            "pluginDir": "/home/u/.cache/cm/plugin-1",
            "rendezvous": "/r.json",
            "cli": "2.1.325",
            "marketplace": null,
        }),
    );
}

#[test]
fn ready_takes_a_null_plugin_directory_as_the_bridges_word_that_the_organization_seats_it() {
    assert_equal(
        ready(&[
            ("pluginDir", Some(Value::Null)),
            ("marketplace", Some(json!("current"))),
        ]),
        &json!({ "type": "ready", "pluginDir": null, "rendezvous": "/r.json", "cli": null, "marketplace": "current" }),
    );
}

#[test]
fn ready_drops_one_whose_plugin_directory_is_missing_or_is_neither_a_path_nor_null() {
    for dir in [
        None,
        Some(json!("")),
        Some(json!(7)),
        Some(json!(false)),
        Some(json!(["/p"])),
        Some(json!({ "path": "/p" })),
        Some(json!("p".repeat(257))),
    ] {
        assert_eq!(ready(&[("pluginDir", dir.clone())]), None, "{dir:?}");
    }
}

#[test]
fn ready_still_needs_somewhere_to_meet_the_plugin_with_or_without_a_directory() {
    for dir in [json!("/p"), Value::Null] {
        assert_eq!(
            ready(&[("pluginDir", Some(dir.clone())), ("rendezvous", None)]),
            None
        );
        assert_eq!(
            ready(&[("pluginDir", Some(dir)), ("rendezvous", Some(json!("")))]),
            None
        );
    }
}

#[test]
fn ready_reads_the_folders_of_account_plugins_and_leaves_out_what_is_no_folder() {
    let said = json!([
        "/home/u/.cache/cm/plugin-2",
        "",
        "relative/plugin",
        7,
        null,
        "/home/u/\u{7}",
        "/home/u/.cache/cm/plugin-3",
    ]);
    assert_matches(
        ready(&[("pluginDirs", Some(said))]),
        &json!({ "pluginDirs": ["/home/u/.cache/cm/plugin-2", "/home/u/.cache/cm/plugin-3"] }),
    );
    for said in [
        None,
        Some(Value::Null),
        Some(json!("/p")),
        Some(json!({ "dir": "/p" })),
    ] {
        let ready = ready(&[("pluginDirs", said.clone())]).expect("still ready");
        assert!(ready.get("pluginDirs").is_none(), "{said:?}");
    }
    let many: Vec<String> = (0..40).map(|n| format!("/p{n}")).collect();
    let ready = ready(&[("pluginDirs", Some(json!(many)))]).expect("still ready");
    assert_eq!(
        ready["pluginDirs"].as_array().map(Vec::len),
        Some(cm_chat::wire::MAX_PLUGIN_DIRS)
    );
}

#[test]
fn ready_reads_each_thing_the_bridge_can_say_of_the_managed_directory() {
    for state in ["installed", "current", "repaired", "unavailable"] {
        assert_matches(
            ready(&[("marketplace", Some(json!(state)))]),
            &json!({ "marketplace": state }),
        );
    }
}

#[test]
fn ready_takes_anything_else_said_of_the_managed_directory_for_nothing_said() {
    for state in [
        None,
        Some(Value::Null),
        Some(json!("")),
        Some(json!("broken")),
        Some(json!("Installed")),
        Some(json!(1)),
        Some(json!(true)),
        Some(json!(["current"])),
    ] {
        assert_matches(
            ready(&[("marketplace", state)]),
            &json!({ "pluginDir": "/home/u/.cache/cm/plugin-1", "marketplace": null }),
        );
    }
}

fn hello(fields: &[(&str, Option<Value>)]) -> Option<Value> {
    parse(&with(
        &json!({ "type": "hello", "protocol": 2, "cli": "2.1.325" }),
        fields,
    ))
}

#[test]
fn hello_reads_the_plugins_version_where_it_sits_and_whether_the_session_is_managed() {
    assert_equal(
        hello(&[
            ("plugin", Some(json!("0.1.3"))),
            ("tier", Some(json!("prepend"))),
            ("managed", Some(json!(true))),
        ]),
        &json!({
            "type": "hello",
            "protocol": 2,
            "cli": "2.1.325",
            "model": null,
            "effort": null,
            "session": null,
            "plugin": "0.1.3",
            "tier": "prepend",
            "managed": true,
            "baseRef": null,
        }),
    );
}

#[test]
fn hello_takes_an_older_plugins_silence_on_all_three_for_unknown() {
    let unknown = json!({ "plugin": null, "tier": null, "managed": null });
    assert_matches(hello(&[]), &unknown);
    assert_matches(
        hello(&[
            ("plugin", Some(Value::Null)),
            ("tier", Some(Value::Null)),
            ("managed", Some(Value::Null)),
        ]),
        &unknown,
    );
}

#[test]
fn hello_keeps_a_version_of_up_to_32_characters_and_none_that_is_longer_or_not_text() {
    assert_matches(
        hello(&[("plugin", Some(json!("v".repeat(32))))]),
        &json!({ "plugin": "v".repeat(32) }),
    );
    for plugin in [
        json!("v".repeat(33)),
        json!(""),
        json!(13),
        json!(true),
        json!(["0.1.3"]),
        json!({ "version": "0.1.3" }),
    ] {
        assert_matches(
            hello(&[("plugin", Some(plugin))]),
            &json!({ "cli": "2.1.325", "plugin": null }),
        );
    }
}

#[test]
fn hello_reads_each_tier_and_takes_any_other_for_unknown() {
    for tier in ["prepend", "user", "append", "builtin"] {
        assert_matches(
            hello(&[("tier", Some(json!(tier)))]),
            &json!({ "tier": tier }),
        );
    }
    for tier in [
        json!(""),
        json!("managed"),
        json!("User"),
        json!("prepend "),
        json!(0),
        json!(true),
        json!(["user"]),
    ] {
        assert_matches(
            hello(&[("tier", Some(tier))]),
            &json!({ "cli": "2.1.325", "tier": null }),
        );
    }
}

#[test]
fn hello_believes_only_true_or_false_about_managed_settings() {
    assert_matches(
        hello(&[("managed", Some(json!(true)))]),
        &json!({ "managed": true }),
    );
    assert_matches(
        hello(&[("managed", Some(json!(false)))]),
        &json!({ "managed": false }),
    );
    for managed in [
        json!("true"),
        json!("false"),
        json!(1),
        json!(0),
        json!(""),
        json!([]),
        json!({}),
    ] {
        assert_matches(
            hello(&[("managed", Some(managed))]),
            &json!({ "cli": "2.1.325", "managed": null }),
        );
    }
}
