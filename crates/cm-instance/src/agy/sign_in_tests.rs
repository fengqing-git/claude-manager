//! The person's key, agy's settings and its sign-in, each by the script that Linux runs.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::symlink;

use serde_json::{Value, json};

use super::files::write_script;
use super::key::{self, Key};
use super::project::project_script;
use super::sign_in::{forget_script, kept_script};
use super::test_linux::{Linux, mode, put, reason, said};

const KEPT: &str = "/var/lib/cm/agy/key";
const PROGRAM: &str = "/usr/local/libexec/cm/agy-settings";

fn linux() -> Linux {
    let linux = Linux::new();
    linux.has("1.6.6");
    let output = linux.run(&write_script(&linux.root(), "1.6.6"), "");
    assert!(output.status.success(), "{output:?}");
    linux
}

fn keep(linux: &Linux, file: &str) -> std::process::Output {
    linux.run(&key::script(&linux.root(), &linux.user(), "keep"), file)
}

fn kept(linux: &Linux) -> String {
    let output = linux.run(&kept_script(&linux.root()), "");
    assert!(output.status.success(), "{output:?}");
    said(&output).trim_end().to_owned()
}

fn change(linux: &Linux, changes: &Value) -> std::process::Output {
    let program = linux.path(PROGRAM);
    let script = format!("exec {} change", cm_guest::quote(program.to_str().unwrap()));
    linux.run(&script, &changes.to_string())
}

fn settings(linux: &Linux) -> Value {
    serde_json::from_slice(&fs::read(linux.records("settings.json")).unwrap()).unwrap()
}

#[test]
fn a_key_takes_the_place_of_the_last_and_only_its_owner_reads_it() {
    let linux = linux();
    let first = Key::new(" made-up-key\n", None).unwrap();
    let second = Key::new("other", Some("https://gateway.example.com:8443/a/v1beta/")).unwrap();
    for (key, expected) in [
        (first, "key=made-up-key\nend\n"),
        (
            second,
            "key=other\nbase=https://gateway.example.com:8443/a\nhost=gateway.example.com:8443\nend\n",
        ),
    ] {
        linux.write("/var/lib/cm/agy/.key.cm-a1B2c3", "half");
        let output = keep(&linux, &key.file());
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(linux.path(KEPT)).unwrap(), expected);
        assert_eq!(mode(&linux.path(KEPT)), 0o600);
        assert_eq!(
            fs::read_dir(linux.path("/var/lib/cm/agy")).unwrap().count(),
            1
        );
    }

    assert_eq!(settings(&linux), json!({"modelProvider": "gemini"}));

    // One that broke off on the way changes nothing.
    let before = fs::read(linux.path(KEPT)).unwrap();
    let output = keep(&linux, "key=thi");
    assert_eq!(reason(&output), "the key did not arrive whole");
    assert_eq!(fs::read(linux.path(KEPT)).unwrap(), before);
    assert_eq!(
        fs::read_dir(linux.path("/var/lib/cm/agy")).unwrap().count(),
        1
    );

    for _ in 0..2 {
        linux.write("/var/lib/cm/agy/.key.before", "key=older");
        let output = forget(&linux);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            fs::read_dir(linux.path("/var/lib/cm/agy")).unwrap().count(),
            0
        );
        assert_eq!(settings(&linux), json!({}));
    }
}

fn forget(linux: &Linux) -> std::process::Output {
    linux.run(&key::script(&linux.root(), &linux.user(), "forget"), "")
}

/// Else agy would hand it to every command, and nobody be told that it is there.
#[test]
fn a_key_that_agy_does_not_go_by_is_not_kept() {
    let linux = linux();
    let program = fs::read_to_string(linux.path(PROGRAM)).unwrap();
    let fails = "#!/bin/sh\n[ \"$1\" = provider ] || { echo 'cannot write it' >&2; exit 1; }\n";
    let first = "key=first\nend\n";
    for before in [None, Some(first)] {
        fs::write(linux.path(PROGRAM), &program).unwrap();
        if let Some(first) = before {
            assert!(keep(&linux, first).status.success());
        }
        fs::write(linux.path(PROGRAM), fails).unwrap();
        let output = keep(&linux, "key=second\nend\n");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(reason(&output), "cannot write it");
        let kept = fs::read_to_string(linux.path(KEPT)).ok();
        assert_eq!(kept.as_deref(), before);
        let files = fs::read_dir(linux.path("/var/lib/cm/agy")).unwrap().count();
        assert_eq!(files, before.iter().count());
    }
}

/// Linux stops, or the app gives up, right as the settings are written.
#[test]
fn a_key_that_was_cut_off_half_way_is_taken_back() {
    let linux = linux();
    let program = fs::read_to_string(linux.path(PROGRAM)).unwrap();
    let first = "key=first\nend\n";
    for before in [None, Some(first)] {
        for signal in ["TERM", "KILL"] {
            fs::write(linux.path(PROGRAM), &program).unwrap();
            assert!(forget(&linux).status.success());
            if let Some(first) = before {
                assert!(keep(&linux, first).status.success());
            }
            // The script is what waits for all that began with it.
            let ends = format!("#!/bin/sh\n[ \"$1\" = provider ] || kill -{signal} \"$CUT\"\n");
            let ends = ends.replace("$CUT", "$(cat \"${0%/*}/script\")");
            fs::write(linux.path(PROGRAM), ends).unwrap();
            let script = key::script(&linux.root(), &linux.user(), "keep");
            let noted = linux.path("/usr/local/libexec/cm/script");
            let noted = cm_guest::quote(noted.to_str().unwrap());
            let output = linux.run(&format!("echo $$ >{noted}\n{script}"), "key=second\nend\n");
            assert!(!output.status.success(), "{output:?}");
            if signal == "KILL" {
                // Nobody was there to do it: the next one to keep a key does, whatever becomes of
                // that.
                fs::write(linux.path(PROGRAM), &program).unwrap();
                let output = keep(&linux, "key=thi");
                assert_eq!(reason(&output), "the key did not arrive whole");
            }
            let kept = fs::read_to_string(linux.path(KEPT)).ok();
            assert_eq!(kept.as_deref(), before, "{signal}");
            let files = fs::read_dir(linux.path("/var/lib/cm/agy")).unwrap().count();
            assert_eq!(files, before.iter().count(), "{signal}");
        }
    }
}

#[test]
fn settings_that_agy_cannot_read_keep_no_key_and_hold_none_back() {
    let linux = linux();
    assert!(keep(&linux, "key=first\nend\n").status.success());
    put(&linux.records("settings.json"), "{,");
    let output = keep(&linux, "key=second\nend\n");
    assert_eq!(output.status.code(), Some(78), "{output:?}");
    assert!(reason(&output).starts_with("agy cannot read "));
    assert_eq!(
        fs::read_to_string(linux.path(KEPT)).unwrap(),
        "key=first\nend\n"
    );
    let output = forget(&linux);
    assert_eq!(output.status.code(), Some(78), "{output:?}");
    assert!(!linux.path(KEPT).exists());
}

#[test]
fn neither_a_message_nor_a_command_line_has_the_key() {
    let key = Key::new("made-up-key", Some("https://gateway.example.com")).unwrap();
    assert_eq!(format!("{key:?}"), "Key(..)");
    let linux = Linux::new();
    let script = key::script(&linux.root(), &linux.user(), "keep");
    assert!(!script.contains("made-up-key"));
    for refused in [
        Key::new("made up", None),
        Key::new("made-up-key", Some("made-up")),
    ] {
        assert!(!format!("{:?}", refused.unwrap_err()).contains("made"));
    }
}

#[test]
fn a_key_is_one_word_and_an_address_one_of_a_web_server() {
    for bad in ["", "  ", "a b", "a\nbase=x", "ké", "a\u{7f}"] {
        assert!(Key::new(bad, None).is_err(), "{bad:?}");
    }
    for bad in [
        "gateway.example.com",
        "ftp://gateway.example.com",
        "https://",
        "https://me:secret@gateway.example.com",
        "https://gateway.example.com/?key=1",
        "https://gateway.example.com/#a",
        "file:///etc/passwd",
    ] {
        assert!(Key::new("k", Some(bad)).is_err(), "{bad}");
    }
    let file = |address| Key::new("k", Some(address)).unwrap().file();
    assert_eq!(file("  "), "key=k\nend\n");
    for (address, base, host) in [
        (
            "https://a.example.com",
            "https://a.example.com",
            "a.example.com",
        ),
        (
            "https://A.example.com:443//",
            "https://a.example.com",
            "a.example.com",
        ),
        (
            "https://a.example.com/v1beta",
            "https://a.example.com",
            "a.example.com",
        ),
        (
            "https://a.example.com/x/",
            "https://a.example.com/x",
            "a.example.com",
        ),
        (
            "https://a.example.com/x%0Ay",
            "https://a.example.com/x%0Ay",
            "a.example.com",
        ),
        (
            "https://a.example.com/x\nkey=y",
            "https://a.example.com/xkey=y",
            "a.example.com",
        ),
        (
            "http://127.0.0.1:8099",
            "http://127.0.0.1:8099",
            "127.0.0.1:8099",
        ),
        ("http://[::1]:80/", "http://[::1]", "[::1]"),
    ] {
        assert_eq!(
            file(address),
            format!("key=k\nbase={base}\nhost={host}\nend\n")
        );
    }
}

#[test]
fn what_there_is_of_a_sign_in_is_told_and_nothing_in_it() {
    let linux = linux();
    assert_eq!(kept(&linux), "nothing");
    put(&linux.records("antigravity-oauth-token-unified"), "");
    assert_eq!(
        kept(&linux),
        "nothing",
        "agy itself cannot read an empty one"
    );
    put(
        &linux.records("antigravity-oauth-token-unified"),
        "made-up-token",
    );
    assert_eq!(kept(&linux), "google");

    // A key counts once agy goes by it.
    linux.write(KEPT, "key=made-up-key\nend\n");
    assert_eq!(kept(&linux), "google");
    assert!(
        change(&linux, &json!({"modelProvider": "gemini"}))
            .status
            .success()
    );
    assert_eq!(kept(&linux), "key");
    linux.write(
        KEPT,
        "key=made-up-key\nbase=https://a.example.com\nhost=a.example.com\nend\n",
    );
    assert_eq!(kept(&linux), "key a.example.com");
    put(&linux.records("settings.json"), "{");
    assert_eq!(kept(&linux), "key a.example.com");

    // In a copy the settings want a key that did not come along: `agy acp` opens no conversation
    // then, whatever account is signed in.
    fs::remove_file(linux.path(KEPT)).unwrap();
    assert_eq!(kept(&linux), "google", "agy goes by none of such settings");
    put(
        &linux.records("settings.json"),
        "{\"modelProvider\": \"gemini\"}",
    );
    assert_eq!(kept(&linux), "nothing");
    assert!(forget(&linux).status.success());
    assert_eq!(kept(&linux), "google");
}

#[test]
fn signing_out_leaves_the_key_and_nothing_of_the_account() {
    let linux = linux();
    linux.write(KEPT, "key=made-up-key\nend\n");
    let script = forget_script(&linux.root());
    for name in ["", "-unified", "-unified-session"] {
        put(
            &linux.records(&format!("antigravity-oauth-token{name}")),
            "made-up-token",
        );
    }
    let project = linux.records("cache/default_project_id.txt");
    let others = linux.records("cache/something-else.txt");
    let rules = linux.records("../config/projects/default-cli-project.json");
    for file in [&project, &others, &rules] {
        put(file, "made-up-project");
    }
    for _ in 0..2 {
        let output = linux.run(&script, "");
        assert!(output.status.success(), "{output:?}");
        assert!(!project.exists(), "the next one to sign in has their own");
        assert!(others.exists() && rules.exists());
        let left = fs::read_dir(linux.records("")).unwrap().count();
        assert_eq!(left, 1, "the cache alone");
        assert!(linux.path(KEPT).exists());
    }
    // agy says why it cannot.
    let program = linux.path("/usr/local/lib/cm/agy/1.6.6/agy");
    fs::write(&program, "#!/bin/sh\necho \"$*\" >&2\nexit 5\n").unwrap();
    let output = linux.run(&script, "");
    assert_eq!(output.status.code(), Some(5));
    assert_eq!(
        reason(&output),
        "--settings {\"modelProvider\":\"\"} logout"
    );
    fs::remove_file(program).unwrap();
    assert!(linux.run(&script, "").status.success(), "there is no agy");
}

/// Whoever signed in by now may have theirs there already.
#[test]
fn a_google_project_goes_only_while_it_is_the_one_that_was_there() {
    let linux = linux();
    let look = |was: &str| {
        let output = linux.run(&project_script(was), "");
        assert!(output.status.success(), "{output:?}");
        said(&output).trim().to_owned()
    };
    assert_eq!(look(""), "", "there is none yet");
    let project = linux.records("cache/default_project_id.txt");
    let others = linux.records("cache/something-else.txt");
    put(&others, "made-up-project");
    put(&project, "made-up-project");
    let was = look("");
    assert!(!was.is_empty() && !was.contains("made-up"), "{was}");
    assert_eq!(look(""), was);
    put(&project, "their-own-one-1");
    let now = look(&was);
    assert_ne!(now, was);
    assert!(project.exists());
    put(&project, "made-up-project");
    assert_eq!(look(&was), "");
    assert!(!project.exists() && others.exists());
    assert_eq!(look(&was), "", "it is gone already");
}

#[test]
fn only_the_keys_that_are_asked_for_change() {
    let linux = linux();
    let file = linux.records("settings.json");
    let key = json!({"modelProvider": "gemini"});
    assert!(change(&linux, &key).status.success());
    assert_eq!(settings(&linux), key);
    assert_eq!(mode(&file), 0o600);

    let theirs =
        r#"{"colorScheme": "说明", "permissions": {"deny": ["command(rm)"]}, "mine": 1.50}"#;
    put(&file, theirs);
    let output = change(&linux, &json!({"modelProvider": null, "gone": null}));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        theirs,
        "nothing to change"
    );
    assert!(change(&linux, &key).status.success());
    let mut expected: Value = serde_json::from_str(theirs).unwrap();
    expected["modelProvider"] = "gemini".into();
    assert_eq!(settings(&linux), expected);
    assert!(fs::read_to_string(&file).unwrap().contains("说明"));
    assert!(
        change(&linux, &json!({"modelProvider": null}))
            .status
            .success()
    );
    assert_eq!(
        settings(&linux),
        serde_json::from_str::<Value>(theirs).unwrap()
    );
    assert_eq!(fs::read_dir(linux.records("")).unwrap().count(), 1);
}

#[test]
fn settings_that_agy_cannot_read_are_told_of_and_never_changed() {
    let linux = linux();
    let file = linux.records("settings.json");
    // Each is one that agy 1.6.6 does not read either, and says nothing of.
    for (broken, why) in [
        (
            "{\"modelProvider\": \"gemini\"\n \"mine\": 1}",
            "line 2, column 2: ",
        ),
        ("// mine\n{}", "line 1, column 1: "),
        ("[]", "it is not a JSON object"),
        ("null", "it is not a JSON object"),
        ("{\"mine\": NaN}", "NaN is not JSON"),
        ("{} x", "line 1, column 4: "),
        ("{\"mine\": \"a\tb\"}", "line 1, column 12: "),
        ("{\"modelProvider\": 3}", "modelProvider is not a text"),
    ] {
        put(&file, broken);
        let output = change(&linux, &json!({"modelProvider": "gemini"}));
        assert_eq!(output.status.code(), Some(78), "{broken}: {output:?}");
        let expected = format!("agy cannot read {}: {why}", file.display());
        assert!(reason(&output).starts_with(&expected), "{output:?}");
        assert_eq!(fs::read_to_string(&file).unwrap(), broken);
        assert_eq!(fs::read_dir(linux.records("")).unwrap().count(), 1);
    }
    let check = |text: &str| {
        put(&file, text);
        linux.start(PROGRAM, &["check"], &[])
    };
    assert!(reason(&check("")).ends_with(": it is empty"));
    for fine in [
        "\u{feff}{\"colorScheme\": \"no such\"}",
        "{\"a\": 1, \"a\": 2}",
    ] {
        assert!(check(fine).status.success(), "{fine}");
    }
    for fine in ["{\"modelProvider\": null}", "{\"permissions\": null}"] {
        assert!(check(fine).status.success(), "{fine}");
    }
    // Each as agy 1.6.6 takes it: of the wrong ones it drops every rule, and says nothing.
    for (rules, wrong) in [
        (
            "{\"deny\": [\"command(rm)\"], \"allow\": null, \"other\": 3}",
            None,
        ),
        ("{\"deny\": [null, \"no such rule((\"]}", None),
        ("{\"allow\": \"command(ls)\"}", Some("permissions.allow")),
        ("{\"ask\": {}}", Some("permissions.ask")),
        (
            "{\"deny\": [\"command(rm)\"], \"Allow\": \"x\"}",
            Some("permissions.Allow"),
        ),
        ("{\"DENY\": [\"command(rm)\"]}", None),
        ("{\"deny\": [\"command(rm)\", 3]}", Some("permissions.deny")),
        ("[]", Some("permissions")),
        ("\"x\"", Some("permissions")),
    ] {
        let output = check(&format!("{{\"permissions\": {rules}}}"));
        let Some(wrong) = wrong else {
            assert!(output.status.success(), "{rules}: {output:?}");
            continue;
        };
        assert_eq!(output.status.code(), Some(78), "{rules}: {output:?}");
        assert!(
            reason(&output).contains(&format!(": {wrong} is not a ")),
            "{output:?}"
        );
        // That is no reason to refuse a change of something else.
        assert!(change(&linux, &json!({"a": 1})).status.success());
    }
    // There is nothing to lose in an empty one.
    put(&file, "");
    assert!(change(&linux, &json!({"a": 1})).status.success());
    assert_eq!(settings(&linux), json!({"a": 1}));
}

#[test]
fn settings_kept_elsewhere_are_changed_there() {
    let linux = linux();
    let elsewhere = linux.home().join("dotfiles/agy.json");
    put(&elsewhere, "{\"mine\": 1}");
    fs::create_dir_all(linux.records("")).unwrap();
    symlink(&elsewhere, linux.records("settings.json")).unwrap();
    assert!(change(&linux, &json!({"a": 1})).status.success());
    assert!(linux.records("settings.json").is_symlink());
    assert_eq!(settings(&linux), json!({"mine": 1, "a": 1}));
}
