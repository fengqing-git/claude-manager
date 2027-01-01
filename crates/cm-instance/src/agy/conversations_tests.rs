//! What the program leaves of a conversation, by the very program that Linux runs. That agy really
//! writes these files is seen with the official one (`scripts/agy`, the scenes `history` and
//! `deleting`).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::LAUNCHER;
use super::conversations::command;
use super::test_linux::{Linux, put, said};

const ONE: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const CHILD: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const OTHER: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// As agy's own command does, it takes the databases and leaves everything else.
const CLEANS: &str = "for name in \"$4\" $CHILD; do rm -f \"$HOME/.gemini/antigravity-cli/conversations/$name.db\"; done\n";

/// An `agy acp` that makes a copy of a conversation, which then has a step 5 whatever was asked.
const FORKS: &str = r#"
import json, os, sys
folder = os.path.expanduser("~/.gemini/antigravity-cli/conversations")
for line in sys.stdin:
    asked = json.loads(line)
    result = {}
    if asked["method"] == "session/fork":
        result = {"sessionId": os.environ["COPY"]}
        with open(f"{folder}/{os.environ['COPY']}.db", "w") as file:
            file.write(json.dumps(asked["params"]))
    if asked["method"] == "session/load" and os.environ.get("LOADS") == "no":
        print(json.dumps({"id": asked["id"], "error": {"code": -32603, "message": "no"}}), flush=True)
        continue
    if asked["method"] == "session/load" and os.environ.get("LOADS") == "never":
        continue
    if asked["method"] == "session/load":
        update = {"sessionUpdate": "agent_message_chunk", "messageId": "step-5"}
        print(json.dumps({"method": "session/update", "params": {"update": update}}))
    print(json.dumps({"id": asked["id"], "result": result}), flush=True)
"#;

/// An `agy acp` that lists one conversation.
const LISTS: &str = r#"
import json, os, sys
for line in sys.stdin:
    asked = json.loads(line)
    result = {"sessions": [json.loads(os.environ["ROW"])]} if asked["method"] == "session/list" else {}
    print(json.dumps({"id": asked["id"], "result": result}), flush=True)
"#;

fn linux() -> Linux {
    let linux = Linux::new();
    for name in [ONE, CHILD, OTHER] {
        put(&linux.records(&format!("conversations/{name}.db")), name);
        put(&transcript(&linux, name), &format!("words of {name}\n"));
        put(&linux.records(&format!("annotations/{name}.pbtxt")), "");
    }
    let subagents = format!("brain/{ONE}/.system_generated/subagents");
    put(&linux.records(&format!("{subagents}/{CHILD}.json")), "{}");
    linux.stand_in("agy", &format!("CHILD={CHILD}\n{CLEANS}"));
    linux
}

fn transcript(linux: &Linux, name: &str) -> std::path::PathBuf {
    linux.records(&format!(
        "brain/{name}/.system_generated/logs/transcript.jsonl"
    ))
}

fn ask(linux: &Linux, word: &str, given: &Value) -> Vec<Value> {
    let agy = linux.folder().join("bin/agy");
    let script = command(word).replace(LAUNCHER, agy.to_str().unwrap());
    let output = linux.run(&script, &given.to_string());
    assert!(output.status.success(), "{output:?}");
    let said = said(&output);
    said.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn clean(linux: &Linux, name: &str) -> Value {
    ask(linux, "clean", &json!({ "conversation": name })).remove(0)
}

/// Every file below that says any of these.
fn saying(folder: &Path, words: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.to_str().unwrap().to_owned();
        let is_named = words.iter().any(|word| name.contains(word));
        let says = || {
            let text = fs::read_to_string(&path).unwrap();
            words.iter().any(|word| text.contains(word))
        };
        if is_named || (path.is_file() && says()) {
            found.push(name);
        } else if path.is_dir() {
            found.extend(saying(&path, words));
        }
    }
    found
}

#[test]
fn a_deleted_one_leaves_no_word_and_the_others_are_whole() {
    let linux = linux();
    let typed = |words: &str, at: u32, name: Option<&str>| {
        let mut line = json!({ "display": words, "timestamp": at, "workspace": "/Users/me/app" });
        if let Some(name) = name {
            line["conversationId"] = name.into();
        }
        format!("{line}\n")
    };
    // The first of each is there from before it had a name.
    let others = [
        typed("same words", 7, None),
        typed("same words", 7, Some(OTHER)),
    ];
    let own = [
        typed("same words", 5, None),
        typed("same words", 5, Some(ONE)),
        typed("SECRET", 6, Some(ONE)),
    ];
    let history = linux.records("history.jsonl");
    put(&history, &format!("{}{}", own.concat(), others.concat()));
    let cached = |name: &str| json!({ "id": name, "preview": format!("words of {name}") });
    let cache = linux.records("cache/conversation_metadata.json");
    put(
        &cache,
        &json!({ "conversations": { ONE: cached(ONE), OTHER: cached(OTHER) } }).to_string(),
    );
    let last = linux.records("cache/last_conversations.json");
    put(
        &last,
        &json!({ "/Users/me/app": ONE, "/Users/me/b": OTHER }).to_string(),
    );
    let log = linux.records("log/cli-1.log");
    let kept = "I1231 started\n";
    let gone = format!(
        "I1231 x.go:1] HandleUserInput called with text: \"SECRET\"\nI1231 created {CHILD}\n"
    );
    put(&log, &format!("{kept}{gone}{kept}"));

    assert_eq!(clean(&linux, ONE), json!({ "wasThere": true }));
    let folder = linux.records("");
    assert_eq!(
        saying(&folder, &[ONE, CHILD, "SECRET"]),
        Vec::<String>::new()
    );
    assert_eq!(fs::read_to_string(&history).unwrap(), others.concat());
    let read = |path: &Path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
    assert_eq!(
        read(&cache),
        json!({ "conversations": { OTHER: cached(OTHER) } })
    );
    assert_eq!(read(&last), json!({ "/Users/me/b": OTHER }));
    // Whoever writes the log goes on where it was.
    let log = fs::read_to_string(&log).unwrap();
    assert_eq!(log.len(), kept.len() * 2 + gone.len());
    assert!(log.starts_with(kept) && log.ends_with(kept), "{log:?}");
    let left = [
        format!("conversations/{OTHER}.db"),
        format!("annotations/{OTHER}.pbtxt"),
    ];
    for path in left {
        assert!(linux.records(&path).exists(), "{path}");
    }
    assert!(transcript(&linux, OTHER).exists());
    assert_eq!(clean(&linux, ONE), json!({ "wasThere": false }));
}

/// agy's command was through, and Linux went off before the rest was.
#[test]
fn one_that_was_cut_off_is_finished_by_the_next() {
    let linux = linux();
    for name in [ONE, CHILD] {
        fs::remove_file(linux.records(&format!("conversations/{name}.db"))).unwrap();
    }
    linux.stand_in("agy", "exit 1\n");
    assert_eq!(clean(&linux, ONE), json!({ "wasThere": true }));
    assert_eq!(
        saying(&linux.records(""), &[ONE, CHILD]),
        Vec::<String>::new()
    );
}

/// The official command says that all went well where it left one alone.
#[test]
fn one_that_agy_does_not_delete_is_not_said_to_be_gone() {
    let linux = linux();
    linux.stand_in("agy", "exit 0\n");
    assert_eq!(clean(&linux, ONE)["problem"], "kept");
    assert!(transcript(&linux, ONE).exists() && transcript(&linux, CHILD).exists());
}

#[test]
fn one_that_a_terminal_locks_is_left_alone() {
    let linux = linux();
    let lock = linux.records(&format!("presence/{ONE}.lock"));
    put(&lock, "");
    let nobody = json!({ "inTerminal": false, "elsewhere": false });
    let asked = json!({ "conversation": ONE });
    assert_eq!(ask(&linux, "open", &asked)[0], nobody);
    let file = fs::File::open(&lock).unwrap();
    file.lock().unwrap();
    assert_eq!(ask(&linux, "open", &asked)[0]["inTerminal"], true);
    assert_eq!(clean(&linux, ONE)["problem"], "inTerminal");
    assert!(linux.records(&format!("conversations/{ONE}.db")).exists());
    drop(file);
    assert_eq!(clean(&linux, ONE), json!({ "wasThere": true }));
}

#[test]
fn agy_is_not_started_where_there_is_none_or_nothing_new() {
    let linux = Linux::new();
    linux.stand_in("agy", "exit 1\n");
    let empty = ask(&linux, "look", &json!({ "mark": null }));
    assert_eq!(empty.last().unwrap(), &json!({ "isDone": true }));
    put(&linux.records(&format!("conversations/{ONE}.db")), "x");
    let failed = ask(&linux, "look", &json!({ "mark": empty[0]["mark"] }));
    assert_eq!(failed[0]["problem"], "ended");
}

/// Whoever hears that one is gone forgets it, and in a month what is kept of it.
#[test]
fn what_cannot_be_read_is_not_said_to_be_gone() {
    let linux = linux();
    linux.stand_in("agy", "exit 1\n");
    let folder = linux.records("conversations");
    let fork = json!({ "conversation": ONE, "cwd": "/", "step": null });
    let one = json!({ "conversation": ONE });
    let problems = || {
        let asked = [
            ("look", &json!({})),
            ("past", &one),
            ("fork", &fork),
            ("clean", &one),
        ];
        asked.map(|(word, given)| ask(&linux, word, given)[0]["problem"].clone())
    };
    // Root reads everything.
    let is_root = linux.user().uid == 0;
    if !is_root {
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        let said = problems();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(said, ["unreadable"; 4]);
    }
    let away = linux.folder().join("away");
    fs::rename(linux.records(""), &away).unwrap();
    symlink(
        "/nowhere",
        linux.records("").with_file_name("antigravity-cli"),
    )
    .unwrap();
    assert_eq!(problems(), ["unreadable"; 4]);
    // Nothing leads there any more: it is known to be gone.
    fs::remove_file(linux.records("").with_file_name("antigravity-cli")).unwrap();
    let said = ask(&linux, "look", &json!({})).remove(0);
    assert_eq!(said["there"], json!([]));
    assert_eq!(ask(&linux, "past", &one)[0]["problem"], "missing");
    assert_eq!(clean(&linux, ONE), json!({ "wasThere": false }));
    assert!(away.join(format!("conversations/{ONE}.db")).exists());
}

/// Reading one takes agy, and all that it says of it: once is enough while nothing is said in it.
#[test]
fn one_that_was_too_long_is_not_told_again() {
    let linux = linux();
    linux.stand_in("agy", "exit 1\n");
    let past = |more: Value| {
        let mut given = json!({ "conversation": ONE });
        given
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        ask(&linux, "past", &given).remove(0)
    };
    // Its size and time, as it says them once it was read.
    let database = linux.records(&format!("conversations/{ONE}.db"));
    let info = database.metadata().unwrap();
    let stamp = format!("{}.{}{:09}/", info.len(), info.mtime(), info.mtime_nsec());
    let too_long = json!({ "problem": "tooLong", "why": stamp });
    assert_eq!(past(json!({ "tooLong": stamp })), too_long);
    assert_eq!(past(json!({ "tooLong": "1.2/" }))["problem"], "ended");
    put(&database, "somebody went on with it");
    assert_eq!(past(json!({ "tooLong": stamp }))["problem"], "ended");
}

/// What it is called here goes to the app's database, and to every list there is.
#[test]
fn a_key_is_in_no_list() {
    let linux = Linux::new();
    let saved = "kept-now-1234";
    let old = format!("AIza{}", "Fake-".repeat(7));
    let key = linux.folder().join("key");
    put(&key, &format!("key={saved}\n"));
    put(&linux.records(&format!("conversations/{ONE}.db")), "x");
    let words = format!("GEMINI_API_KEY=old-one is refused, as {saved} and {old}");
    let step = json!({
        "step_index": 0, "created_at": "2026-12-31T07:14:25Z", "type": "USER_INPUT",
        "content": format!("<USER_REQUEST>\n{words}\n</USER_REQUEST>"),
    });
    put(&transcript(&linux, ONE), &format!("{step}\n"));
    let title = format!("Rotate {old} for {saved}");
    let row = json!({ "sessionId": ONE, "cwd": "/Users/me/app", "title": title }).to_string();
    let (row, acp) = (cm_guest::quote(&row), cm_guest::quote(LISTS));
    linux.stand_in("agy", &format!("ROW={row} exec python3 -I -c {acp}\n"));
    let agy = linux.folder().join("bin/agy");
    let script = command("look")
        .replace(LAUNCHER, agy.to_str().unwrap())
        .replace("/var/lib/cm/agy/key", key.to_str().unwrap());
    let output = linux.run(&script, "{}");
    let said = said(&output);
    let listed: Value = serde_json::from_str(said.lines().next().unwrap()).unwrap();
    assert_eq!(listed["title"], "Rotate ••• for •••", "{output:?}");
    let shown = "GEMINI_API_KEY=••• is refused, as ••• and •••";
    assert_eq!(listed["words"], shown);
    assert_eq!(listed["conversation"], ONE);
}

/// Nobody was told what it is called, so nobody would know what it is doing in the list.
#[test]
fn a_copy_that_cannot_be_looked_at_is_taken_back() {
    let linux = linux();
    let copy = "3f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let made = linux.records(&format!("conversations/{copy}.db"));
    // The second is given no time for it but five seconds, enough for a busy computer to make the copy.
    for (loads, problem, seconds) in [("no", "refused", 60), ("never", "ended", 25)] {
        let acp = cm_guest::quote(FORKS);
        let forks = format!("LOADS={loads} COPY={copy} exec python3 -I -c {acp}");
        let cleans = CLEANS.replace("rm -f", "echo \"$name\" >>\"$HOME/cleaned\"; rm -f");
        linux.stand_in(
            "agy",
            &format!("if [ \"$1\" = acp ]; then {forks}; fi\nCHILD=\n{cleans}"),
        );
        let given = json!({ "conversation": ONE, "cwd": "/", "step": 5, "seconds": seconds });
        assert_eq!(ask(&linux, "fork", &given)[0]["problem"], problem);
        assert!(!made.exists(), "{loads}");
        let cleaned = linux.home().join("cleaned");
        assert!(
            fs::read_to_string(&cleaned).unwrap().contains(copy),
            "it was there"
        );
        fs::remove_file(cleaned).unwrap();
    }
}

/// A newer agy might not know the way this one is told where a copy ends, and says nothing then.
#[test]
fn a_copy_that_goes_further_than_was_asked_is_taken_back() {
    let linux = linux();
    let copy = "3f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let acp = cm_guest::quote(FORKS);
    let stand_in = format!(
        "if [ \"$1\" = acp ]; then COPY={copy} exec python3 -I -c {acp}; fi\nCHILD=\n{CLEANS}"
    );
    linux.stand_in("agy", &stand_in);
    let made = linux.records(&format!("conversations/{copy}.db"));
    let fork = |step: Value| {
        let given = json!({ "conversation": ONE, "cwd": "/Users/me/app", "step": step });
        ask(&linux, "fork", &given).remove(0)
    };
    assert_eq!(fork(json!(3))["problem"], "refused");
    assert!(!made.exists());
    assert_eq!(fork(json!(5)), json!({ "fork": copy }));
    let asked: Value = serde_json::from_str(&fs::read_to_string(&made).unwrap()).unwrap();
    assert_eq!(
        (&asked["sessionId"], &asked["cwd"]),
        (&json!(ONE), &json!("/Users/me/app"))
    );
    let step = &asked["_meta"]["jetbrains"]["air"]["fork"]["messageId"];
    assert_eq!(step, "step-5");
    // By agy's own record of which steps are the person's, step 5 may be of the same turn: the
    // error that ended it.
    let record = |steps: &str| {
        let steps = steps.split(' ').map(|step| {
            let number = step.trim_end_matches('p');
            let kind = if step == number {
                "PLANNER_RESPONSE"
            } else {
                "USER_INPUT"
            };
            let number: u64 = number.parse().unwrap();
            let at = "2026-12-31T07:14:25Z";
            let step =
                json!({ "step_index": number, "created_at": at, "type": kind, "content": "x" });
            format!("{step}\n")
        });
        put(&transcript(&linux, ONE), &steps.collect::<String>());
    };
    let (made, refused) = (json!({ "fork": copy }), json!("refused"));
    record("0p 1 2p 3 6p 7");
    assert_eq!(fork(json!(3)), made);
    record("0p 1 2p 3 4p 5");
    assert_eq!(fork(json!(3))["problem"], refused);
    // Somebody went back in a terminal, and the turn was longer then.
    record("0p 1 2p 3 4p 5 2p 3 4 6p 7");
    assert_eq!(fork(json!(3)), made);
    record("0p 1 2p 3 6p 7 2p 3 4p 5");
    assert_eq!(fork(json!(3))["problem"], refused);
    // Who goes back to a step saw it by then, by a clock that may be another one.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = i64::try_from(now.as_secs()).unwrap();
    let back = |by: i64, now: i64| {
        let given = json!({ "conversation": ONE, "cwd": "/", "step": 3, "by": by, "now": now });
        ask(&linux, "fork", &given).remove(0)
    };
    // When every step was, as above.
    let (at, changed) = (1_798_701_265, json!("changed"));
    record("0p 1 2p 3 6p 7");
    assert_eq!(back(at, now), made);
    assert_eq!(back(at - 60, now)["problem"], changed);
    assert_eq!(back(at - 60, now - 90), made);
    // It is there no more, which was no earlier.
    record("0p 1 2p 3 6p 7 1 2p");
    assert_eq!(back(at - 60, now)["problem"], changed);
    record("0p 1 6p 7");
    assert_eq!(back(at - 60, now), made);
    // All of it is what was asked for.
    assert_eq!(fork(Value::Null), json!({ "fork": copy }));
    let gone = json!({ "conversation": copy.replace('3', "4"), "cwd": "/", "step": null });
    assert_eq!(ask(&linux, "fork", &gone)[0]["problem"], "missing");
}
