//! `cm ssh list`, `enable`, `disable` and `test`: what they ask of the background service, what
//! they print, and their exit status.

use std::process::Output;

use serde_json::{Value, json};

use crate::endpoint::{Home, Peer, run, text};

const WORK: &str = "01920000-0000-7000-8000-000000000001";
const PLAY: &str = "01920000-0000-7000-8000-000000000002";
const LAB: &str = "01920000-0000-7000-8000-000000000003";

/// An account as `instance.list` and `instance.get` describe it.
fn account(id: &str, slot: u32, name: &str) -> Value {
    json!({
        "instance": {
            "id": id,
            "slot": slot,
            "name": name,
            "color": "blue",
            "proxyId": null,
            "environment": {"timezone": "UTC", "locale": "en_US.UTF-8"},
            "resources": {"cpus": 2, "memoryMib": 4096, "diskGib": 64},
            "shareSessions": false,
            "sortOrder": slot,
            "createdAt": "2026-11-09T00:00:00Z",
            "updatedAt": "2026-11-09T00:00:00Z",
        },
        "status": {
            "state": {"kind": "stopped"},
            "since": "2026-11-09T00:00:00Z",
            "sessions": 0,
            "pendingRestart": false,
            "signedInAs": null,
            "lastError": null,
        },
    })
}

fn accounts() -> Value {
    json!([
        account(WORK, 1, "Work"),
        account(PLAY, 2, "Play"),
        account(LAB, 3, "Lab")
    ])
}

fn access(id: &str, slot: u32, state: &str) -> Value {
    json!({
        "instanceId": id,
        "alias": format!("claude{slot}"),
        "command": format!("ssh claude{slot}"),
        "user": "claude",
        "enabled": state != "disabled",
        "state": state,
    })
}

fn alias_conflict(slot: u32) -> Value {
    json!({
        "code": "ssh_alias_conflict",
        "message": "the alias is taken",
        "params": {"alias": format!("claude{slot}")},
    })
}

fn slot_of(params: &Value) -> u32 {
    match params["instance"].as_str().unwrap() {
        WORK | "Work" => 1,
        PLAY | "Play" => 2,
        LAB | "Lab" => 3,
        other => panic!("unexpected account {other}"),
    }
}

fn id_of(slot: u32) -> &'static str {
    [WORK, PLAY, LAB][slot as usize - 1]
}

/// Runs `cm` with `args` against an endpoint answering with `answer`; returns what `cm`
/// printed and the calls the endpoint saw.
async fn cm(
    language: &'static str,
    args: &[&str],
    answer: impl Fn(&str, &Value) -> Result<Value, Value> + Send + 'static,
) -> (Output, Vec<(String, Value)>) {
    let home = Home::new();
    let listener = home.listen();
    let endpoint =
        tokio::spawn(async move { Peer::serve_requests(&listener, language, answer).await });
    let output = run(home.cm(args), Vec::new()).await;
    let calls = endpoint.await.unwrap();
    assert!(!home.started_marker().exists());
    (output, calls)
}

fn methods(calls: &[(String, Value)]) -> Vec<&str> {
    calls.iter().map(|(method, _)| method.as_str()).collect()
}

fn listing() -> Value {
    let mut broken = access(LAB, 3, "error");
    broken["problem"] = alias_conflict(3);
    json!([
        access(WORK, 1, "ready"),
        access(PLAY, 2, "disabled"),
        broken
    ])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lists_each_account_with_its_state_and_command() {
    let (output, calls) = cm("en", &["ssh", "list"], |method, _| match method {
        "ssh.list" => Ok(listing()),
        "instance.list" => Ok(accounts()),
        other => panic!("unexpected call {other}"),
    })
    .await;

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(methods(&calls), ["ssh.list", "instance.list"]);
    let stdout = text(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[0], "ACCOUNT  SSH HOST  CONNECT WITH  STATUS");
    assert_eq!(lines[1], "Work     claude1   ssh claude1   Ready");
    assert_eq!(lines[2], "Play     claude2   —             Off");
    assert_eq!(
        lines[3],
        "Lab      claude3   ssh claude3   Problem: Your SSH settings already have a host named claude3"
    );
    // How to fix the problem follows the table, once.
    assert_eq!(lines.len(), 5, "{stdout}");
    assert!(lines[4].contains("Host claude3"), "{stdout}");
    assert_eq!(text(&output.stderr), "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lists_in_the_language_the_user_picked_and_as_json() {
    let (output, _) = cm("zh-TW", &["ssh", "list"], |method, _| match method {
        "ssh.list" => Ok(json!([
            access(WORK, 1, "stopped"),
            access(PLAY, 2, "disabled")
        ])),
        "instance.list" => Ok(accounts()),
        other => panic!("unexpected call {other}"),
    })
    .await;
    let stdout = text(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[0], "帳號  SSH 主機  連線指令     狀態");
    assert_eq!(lines[1], "Work  claude1   ssh claude1  帳號已停止");
    assert_eq!(lines[2], "Play  claude2   —            未開啟");
    assert!(lines[3].contains("cm start <帳號>"), "{stdout}");

    let (output, calls) = cm("en", &["ssh", "list", "--json"], |method, _| match method {
        "ssh.list" => Ok(listing()),
        other => panic!("unexpected call {other}"),
    })
    .await;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(methods(&calls), ["ssh.list"]);
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed, listing());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turning_access_on_says_what_to_type_next() {
    let (output, calls) = cm(
        "en",
        &["ssh", "enable", "Work"],
        |method, params| match method {
            "instance.get" => Ok(account(WORK, 1, "Work")),
            "ssh.enable" => Ok(access(id_of(slot_of(params)), 1, "ready")),
            other => panic!("unexpected call {other}"),
        },
    )
    .await;
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        calls,
        [
            ("instance.get".to_owned(), json!({"instance": "Work"})),
            ("ssh.enable".to_owned(), json!({"instance": WORK})),
        ]
    );
    assert_eq!(
        text(&output.stdout),
        "SSH access is on for Work. Connect with `ssh claude1`.\n"
    );
    assert_eq!(text(&output.stderr), "");

    // A stopped account needs starting first: ssh never starts one.
    let (output, _) = cm("en", &["ssh", "enable", "Work"], |method, _| match method {
        "instance.get" => Ok(account(WORK, 1, "Work")),
        "ssh.enable" => Ok(access(WORK, 1, "stopped")),
        other => panic!("unexpected call {other}"),
    })
    .await;
    assert_eq!(output.status.code(), Some(0));
    let stdout = text(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0],
        "SSH access is on for Work. Connect with `ssh claude1`."
    );
    assert!(lines[1].contains("`cm start claude1`"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_is_explained_from_the_error_catalog() {
    let (output, _) = cm("en", &["ssh", "enable", "Work"], |method, _| match method {
        "instance.get" => Ok(account(WORK, 1, "Work")),
        "ssh.enable" => Err(alias_conflict(1)),
        other => panic!("unexpected call {other}"),
    })
    .await;
    assert_eq!(output.status.code(), Some(125));
    assert_eq!(text(&output.stdout), "");
    let stderr = text(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        lines[0],
        "Error: Your SSH settings already have a host named claude1"
    );
    assert!(lines[1].contains("Host claude1"), "{stderr}");

    // Access that was turned on but cannot work is a failure too, with its reason.
    let (output, _) = cm("en", &["ssh", "enable", "Work"], |method, _| match method {
        "instance.get" => Ok(account(WORK, 1, "Work")),
        "ssh.enable" => {
            let mut broken = access(WORK, 1, "error");
            broken["problem"] = json!({"code": "ssh_client_missing", "message": "no ssh"});
            Ok(broken)
        }
        other => panic!("unexpected call {other}"),
    })
    .await;
    assert_eq!(output.status.code(), Some(125));
    assert_eq!(text(&output.stdout), "");
    assert!(
        text(&output.stderr).starts_with("Error: This Mac has no ssh program\n"),
        "{}",
        text(&output.stderr)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_account_goes_on_past_a_failure_and_ends_with_a_count() {
    let (output, calls) = cm(
        "en",
        &["ssh", "enable", "--all"],
        |method, params| match method {
            "instance.list" => Ok(accounts()),
            "ssh.enable" => match slot_of(params) {
                2 => Err(alias_conflict(2)),
                slot => Ok(access(id_of(slot), slot, "ready")),
            },
            other => panic!("unexpected call {other}"),
        },
    )
    .await;
    assert_eq!(output.status.code(), Some(125));
    assert_eq!(
        calls,
        [
            ("instance.list".to_owned(), Value::Null),
            ("ssh.enable".to_owned(), json!({"instance": WORK})),
            ("ssh.enable".to_owned(), json!({"instance": PLAY})),
            ("ssh.enable".to_owned(), json!({"instance": LAB})),
        ]
    );
    assert_eq!(
        text(&output.stdout),
        "SSH access is on for Work. Connect with `ssh claude1`.\n\
         SSH access is on for Lab. Connect with `ssh claude3`.\n\
         SSH access is on for 2 of 3 accounts.\n"
    );
    let stderr = text(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines[0], "Play");
    assert_eq!(
        lines[1],
        "Error: Your SSH settings already have a host named claude2"
    );
    assert_eq!(lines.len(), 3, "{stderr}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turning_access_off_for_one_account_or_all() {
    let off = |method: &str, params: &Value| match method {
        "instance.get" => Ok(account(PLAY, 2, "Play")),
        "instance.list" => Ok(accounts()),
        "ssh.disable" => {
            let slot = slot_of(params);
            Ok(access(id_of(slot), slot, "disabled"))
        }
        other => panic!("unexpected call {other}"),
    };
    let (output, calls) = cm("en", &["ssh", "disable", "claude2"], off).await;
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(methods(&calls), ["instance.get", "ssh.disable"]);
    assert_eq!(calls[1].1, json!({"instance": PLAY}));
    assert_eq!(
        text(&output.stdout),
        "SSH access is off for Play. `ssh claude2` no longer connects.\n"
    );

    let (output, calls) = cm("en", &["ssh", "disable", "--all"], off).await;
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        methods(&calls),
        ["instance.list", "ssh.disable", "ssh.disable", "ssh.disable"]
    );
    let stdout = text(&output.stdout);
    assert_eq!(stdout.lines().count(), 4, "{stdout}");
    assert!(
        stdout.ends_with("SSH access is off for 3 of 3 accounts.\n"),
        "{stdout}"
    );
    assert_eq!(text(&output.stderr), "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn testing_reports_whether_ssh_signs_in_through_the_exit_status() {
    let with = |result: Result<Value, Value>| {
        move |method: &str, _: &Value| match method {
            "instance.get" => Ok(account(WORK, 1, "Work")),
            "ssh.test" => result.clone(),
            other => panic!("unexpected call {other}"),
        }
    };

    let reachable = Ok(json!({"instanceId": WORK, "isReachable": true}));
    let (output, calls) = cm("en", &["ssh", "test", "Work"], with(reachable)).await;
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(calls[1], ("ssh.test".to_owned(), json!({"instance": WORK})));
    assert_eq!(
        text(&output.stdout),
        "✓ This computer's ssh can sign in to Work.\n"
    );

    // What ssh printed comes from the account's Linux: nothing in it may drive the terminal.
    let denied = Ok(json!({
        "instanceId": WORK,
        "isReachable": false,
        "detail": "\u{1b}[2JPermission denied (publickey).\r",
    }));
    let (output, _) = cm("en", &["ssh", "test", "Work"], with(denied)).await;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        "✗ This computer's ssh can't sign in to Work: [2JPermission denied (publickey).\n"
    );
    assert_eq!(text(&output.stderr), "");

    let silent = Ok(json!({"instanceId": WORK, "isReachable": false}));
    let (output, _) = cm("en", &["ssh", "test", "Work"], with(silent)).await;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        "✗ This computer's ssh can't sign in to Work.\n"
    );

    let refused = Err(json!({"code": "ssh_access_disabled", "message": "off"}));
    let (output, _) = cm("en", &["ssh", "test", "Work"], with(refused)).await;
    assert_eq!(output.status.code(), Some(125));
    assert_eq!(text(&output.stdout), "");
    assert!(
        text(&output.stderr).starts_with("Error: SSH access is turned off for this account\n"),
        "{}",
        text(&output.stderr)
    );
}
