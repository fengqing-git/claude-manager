//! Our own plugin of agy, as `plugin.py` puts it into a home folder.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt as _, symlink};
use std::path::{Path, PathBuf};

use cm_model::BuildPlace;
use serde_json::{Value, json};

use super::files::{PLUGIN, write_script};
use super::plugin::{AgyTools, contents, server_name};
use super::test_linux::{Linux, mode, put, reason, said};
use crate::codex::install_tests::guest::names_in;

const KEY: &str = "made-up-key-of-a-server";

fn with_programs() -> Linux {
    let linux = Linux::new();
    let output = linux.run(&write_script(&linux.root(), "1.6.6"), "");
    assert!(output.status.success(), "{output:?}");
    linux
}

fn tools() -> AgyTools {
    let servers = json!({
        "host": { "command": "/usr/local/libexec/cm/agy-mcp", "args": ["builtin:host"] },
        "notes": {
            "serverUrl": "https://notes.example.com/mcp",
            "headers": { "Authorization": KEY },
        },
    });
    AgyTools {
        servers: servers.as_object().unwrap().clone(),
        approved: vec!["mcp__host".to_owned()],
    }
}

fn files(place: BuildPlace) -> BTreeMap<&'static str, String> {
    contents(&tools(), place)
}

fn folder(linux: &Linux) -> PathBuf {
    linux.home().join(".gemini/config/plugins/claude-manager")
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// How `agy-plugin write` ends, its last word and its reason.
fn write(linux: &Linux, files: &BTreeMap<&'static str, String>) -> (Option<i32>, String, String) {
    let line = format!(
        "exec {} write",
        cm_guest::quote(linux.path(PLUGIN).to_str().unwrap())
    );
    let output = linux.run(&line, &json!(files).to_string());
    (output.status.code(), said(&output), reason(&output))
}

fn look(linux: &Linux, place: &Path) -> String {
    let output = linux.start(PLUGIN, &["look", place.to_str().unwrap()], &[]);
    assert!(output.status.success(), "{output:?}");
    said(&output).trim().to_owned()
}

fn done(word: &str) -> (Option<i32>, String, String) {
    (Some(0), format!("{word}\n"), String::new())
}

#[test]
fn it_has_our_servers_hook_and_words_and_only_the_person_can_read_it() {
    let linux = with_programs();
    assert_eq!(look(&linux, &linux.home()), "missing");
    assert_eq!(write(&linux, &files(BuildPlace::Host)), done("written"));
    assert_eq!(look(&linux, &linux.home()), "on");
    let folder = folder(&linux);
    assert_eq!(read(&folder.join("plugin.json"))["name"], "claude-manager");
    let servers = &read(&folder.join("mcp_config.json"))["mcpServers"];
    assert_eq!(servers["notes"]["headers"]["Authorization"], KEY);
    let hooks = read(&folder.join("hooks.json"));
    assert!(hooks["claude-manager"]["PreToolUse"].is_array());
    let approved = read(&folder.join("claude-manager.json"));
    assert_eq!(approved, json!({ "approved": ["mcp__host"] }));
    let rule = fs::read_to_string(folder.join("rules/claude-manager.md")).unwrap();
    assert!(rule.starts_with("---\ntrigger: always_on\n"), "{rule}");
    assert!(rule.contains("mcp__host__run"), "{rule}");
    assert!(!rule.contains('{'), "{rule}");

    assert_eq!(mode(&folder), 0o700);
    for name in names_in(&folder) {
        assert_eq!(mode(&folder.join(&name)), 0o600, "{name}");
    }
    for way in [".gemini", ".gemini/config", ".gemini/config/plugins"] {
        assert_eq!(mode(&linux.home().join(way)), 0o700, "{way}");
    }
}

#[test]
fn it_is_written_once_and_then_only_when_something_changed() {
    let linux = with_programs();
    let folder = folder(&linux);
    write(&linux, &files(BuildPlace::Host));
    let before = fs::metadata(&folder).unwrap().ino();
    for _ in 0..3 {
        assert_eq!(write(&linux, &files(BuildPlace::Host)), done("same"));
    }
    assert_eq!(fs::metadata(&folder).unwrap().ino(), before);

    assert_eq!(write(&linux, &files(BuildPlace::Linux)), done("written"));
    let rule = fs::read_to_string(folder.join("rules/claude-manager.md")).unwrap();
    assert!(rule.contains("run in this Linux VM"), "{rule}");
    // What somebody put in it goes, and nothing gathers beside it.
    put(&folder.join("skills/mine/SKILL.md"), "mine");
    put(&folder.join("hooks.json"), "{ broken");
    assert_eq!(write(&linux, &files(BuildPlace::Linux)), done("written"));
    let expected: Vec<String> = files(BuildPlace::Linux)
        .keys()
        .map(|&name| name.to_owned())
        .collect();
    let mut found = names_in(&folder);
    found.sort_unstable();
    assert_eq!(found, expected);
    let config = linux.home().join(".gemini/config");
    let beside: Vec<_> = fs::read_dir(config).unwrap().collect();
    assert_eq!(beside.len(), 1, "{beside:?}");
}

/// Whatever a power cut left of one is no plugin of agy's, and goes with the next.
#[test]
fn half_a_folder_is_never_in_its_place() {
    let linux = with_programs();
    write(&linux, &files(BuildPlace::Host));
    let config = linux.home().join(".gemini/config");
    let half = config.join(".claude-manager-0a1b2c3d4e5f");
    put(&half.join("plugin.json"), "{");
    // The new one cannot be written whole: the old one stays as it was.
    let mut odd = files(BuildPlace::Linux);
    odd.insert("plugin.json/below", "x".to_owned());
    let (code, _, why) = write(&linux, &odd);
    assert_ne!(code, Some(0));
    assert!(!why.contains(KEY), "{why}");
    assert!(!half.exists());
    assert_eq!(fs::read_dir(&config).unwrap().count(), 1);
    let rule = fs::read_to_string(folder(&linux).join("rules/claude-manager.md")).unwrap();
    assert!(rule.contains("mcp__host__run"), "{rule}");
}

#[test]
fn the_persons_own_files_stay_to_the_letter() {
    let linux = with_programs();
    let theirs = [
        (".gemini/GEMINI.md", "mine\r\n"),
        (".gemini/config/mcp_config.json", "{ \"mcpServers\": {,"),
        (".gemini/config/hooks.json", "{\"claude-manager\": 1}"),
        (".gemini/config/config.json", "{}\n\n"),
        (".gemini/config/plugins/mine/plugin.json", "{}"),
        (".gemini/config/.claude-manager.txt", "a note"),
    ];
    for (name, text) in theirs {
        put(&linux.home().join(name), text);
    }
    for place in [BuildPlace::Host, BuildPlace::Linux, BuildPlace::Host] {
        assert_eq!(write(&linux, &files(place)), done("written"));
    }
    for (name, text) in theirs {
        let now = fs::read_to_string(linux.home().join(name)).unwrap();
        assert_eq!(now, text, "{name}");
    }
}

#[test]
fn what_is_not_ours_stays_and_the_reason_is_told() {
    let linux = with_programs();
    let folder = folder(&linux);
    put(&folder.join("plugin.json"), "theirs");
    let (code, _, why) = write(&linux, &files(BuildPlace::Host));
    assert_eq!(code, Some(73));
    let place = "~/.gemini/config/plugins/claude-manager";
    assert_eq!(why, format!("{place} is somebody else's"));
    assert_eq!(names_in(&folder), ["plugin.json"]);
    assert_eq!(look(&linux, &linux.home()), "missing");

    // The folder of the computer, say, which every account would write to.
    let linux = with_programs();
    let elsewhere = linux.path("/srv/config");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::create_dir_all(linux.home().join(".gemini")).unwrap();
    symlink(&elsewhere, linux.home().join(".gemini/config")).unwrap();
    let (code, _, why) = write(&linux, &files(BuildPlace::Host));
    assert_eq!(code, Some(73));
    assert_eq!(why, "~/.gemini/config leads to another folder");
    assert_eq!(names_in(&elsewhere), Vec::<String>::new());
}

#[test]
fn one_that_the_person_turned_off_stays_off() {
    let linux = with_programs();
    write(&linux, &files(BuildPlace::Host));
    let settings = linux.home().join(".gemini/config/config.json");
    let off = r#"{"plugins": {"claude-manager": {"enabled": false}}}"#;
    put(&settings, off);
    assert_eq!(look(&linux, &linux.home()), "off");
    assert_eq!(write(&linux, &files(BuildPlace::Linux)), done("written"));
    assert_eq!(look(&linux, &linux.home()), "off");
    assert_eq!(fs::read_to_string(&settings).unwrap(), off);
    for on in [
        r#"{"plugins": {"claude-manager": {"enabled": true}}}"#,
        r#"{"plugins": {"mine": {"enabled": false}}}"#,
        r#"{"plugins": []}"#,
        "{ broken",
    ] {
        put(&settings, on);
        assert_eq!(look(&linux, &linux.home()), "on", "{on}");
    }
}

/// agy looks for a project's settings in every folder above the one it works in.
#[test]
fn a_project_that_leaves_it_out_is_seen_from_below() {
    let linux = with_programs();
    write(&linux, &files(BuildPlace::Host));
    let project = linux.home().join("project");
    let below = project.join("web/src");
    fs::create_dir_all(&below).unwrap();
    assert_eq!(look(&linux, &below), "on");
    for folder in [".agents", ".agent", "_agents", "_agent"] {
        for (name, text) in OUT {
            put(&project.join(folder).join(name), text);
            assert_eq!(look(&linux, &below), "hidden", "{folder}/{name}: {text}");
            assert_eq!(look(&linux, &linux.home()), "on", "{folder}/{name}: {text}");
            fs::remove_dir_all(project.join(folder)).unwrap();
        }
    }
    let far = linux.home().join("far");
    put(&far.join("plugin.json"), r#"{"name": "claude-manager"}"#);
    let past = linux.home().join("none/../far");
    for path in [&far, &far.join("plugin.json"), &past] {
        let entries = json!({ "entries": [{ "path": path }] });
        put(&project.join(".agents/plugins.json"), &entries.to_string());
        assert_eq!(look(&linux, &below), "hidden", "{entries}");
    }
    put(&far.join("plugin.json"), r#"{"name": "mine"}"#);
    assert_eq!(look(&linux, &below), "on");
    let entries = r#"{"exclude": ["mine"]}"#;
    put(&project.join(".agents/plugins.json"), entries);
    put(&project.join(".agents/hooks.json"), "{ broken");
    assert_eq!(look(&linux, &below), "on");
}

/// What keeps agy from our hook, by the file it is in; all of it is tried with Google's own agy
/// (scene `hidden`).
const OUT: [(&str, &str); 9] = [
    (
        "plugins.json",
        r#"{"entries": [], "exclude": ["claude-manager"]}"#,
    ),
    ("plugins.json", r#"/* a */ {"Exclude": ["claude-manager"]}"#),
    ("hooks.json", r#"{"claude-manager": {"enabled": false}}"#),
    ("hooks.json", r#"{"claude-manager": {"Enabled": false}}"#),
    (
        "hooks.json",
        r#"{"\u0063laude-manager": {"enabled": false}}"#,
    ),
    ("plugins/claude-manager/plugin.json", "{}"),
    ("plugins/o/plugin.json", r#"{"name": "claude-manager"}"#),
    ("plugins/o/plugin.json", r#"{"name": "claude-manager",}"#),
    (
        "plugins/o/hooks.json",
        r#"{"claude-manager": {"enabled": false}}"#,
    ),
];

#[test]
fn the_persons_own_settings_can_keep_it_out_too() {
    let linux = with_programs();
    write(&linux, &files(BuildPlace::Host));
    let config = linux.home().join(".gemini/config");
    for (name, text) in OUT {
        // That one is ours.
        if name.starts_with("plugins/claude-manager/") {
            continue;
        }
        let path = config.join(name);
        put(&path, text);
        assert_eq!(look(&linux, &linux.home()), "off", "{name}: {text}");
        fs::remove_file(&path).unwrap();
        assert_eq!(look(&linux, &linux.home()), "on", "{name}: {text}");
    }
    // Neither can anybody tell what is in one that cannot be read.
    fs::create_dir_all(config.join("hooks.json")).unwrap();
    assert_eq!(look(&linux, &linux.home()), "off");
}

/// Somebody, or the model itself, changed it: the next boot writes it anew.
#[test]
fn one_whose_hook_is_gone_is_not_on() {
    let linux = with_programs();
    let folder = folder(&linux);
    for (name, text) in [
        ("hooks.json", "{}"),
        ("hooks.json", r#"{"claude-manager": {"PreToolUse": []}}"#),
        ("plugin.json", r#"{"name": "another"}"#),
        ("claude-manager.json", ""),
    ] {
        write(&linux, &files(BuildPlace::Host));
        assert_eq!(look(&linux, &linux.home()), "on");
        if text.is_empty() {
            fs::remove_file(folder.join(name)).unwrap();
        } else {
            put(&folder.join(name), text);
        }
        assert_eq!(look(&linux, &linux.home()), "missing", "{name}: {text}");
        fs::remove_dir_all(&folder).unwrap();
    }
    write(&linux, &files(BuildPlace::Host));
    fs::remove_file(linux.path("/usr/local/libexec/cm/agy-guard")).unwrap();
    assert_eq!(look(&linux, &linux.home()), "missing");
}

#[test]
fn a_server_gets_a_name_that_agy_gives_tools_to() {
    for (name, taken) in [
        ("host", Some("host")),
        ("cm-plugins", Some("cm-plugins")),
        ("my notes", Some("my_notes")),
        ("a.b/c:d@e", Some("a_b_c_d_e")),
        ("笔记 2", Some("___2")),
        ("笔记", None),
        ("", None),
    ] {
        assert_eq!(server_name(name).as_deref(), taken, "{name}");
    }
    assert_eq!(server_name(&"x".repeat(80)).unwrap().len(), 32);
}

#[test]
fn addresses_and_keys_are_not_for_a_log() {
    assert!(format!("{:?}", tools()).contains("notes"));
    assert!(!format!("{:?}", tools()).contains(KEY));
}
