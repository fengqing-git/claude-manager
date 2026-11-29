//! Agent tasks end to end: the `team` tools and methods with fake agent programs (small
//! shell scripts in a scratch folder) run on this computer, and git scripted in the main
//! account's Linux. Each script records its arguments, folder, environment and input.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{Event, HostAgentKind, NewHostAgent, TeamJobState};
use cm_store::TeamSettingsRecord;
use serde_json::{Value, json};

use crate::team::tests::{Fixture, fixture};

#[path = "tests_models.rs"]
mod models;

const THREAD: &str = "01a1d6aa-a4c0-72a2-b06f-ce07465de3e5";
/// What a fake Codex's `app-server` answers `model/list` with.
const CODEX_MODELS: &str = r#"{"id":2,"result":{"data":[{"id":"gpt-a","displayName":"GPT A","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"high"}],"defaultReasoningEffort":"low","isDefault":true},{"id":"gpt-b","displayName":"GPT B","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"medium"}],"isDefault":false}],"nextCursor":null}}"#;
/// What a fake Claude Code answers `initialize` with; the account is never read.
const CLAUDE_MODELS: &str = r#"{"type":"control_response","response":{"subtype":"success","request_id":"cm-models","response":{"account":{"email":"never@example.invalid"},"models":[{"value":"default","displayName":"Default","supportsEffort":true,"supportedEffortLevels":["low","high"]},{"value":"haiku","displayName":"Haiku","supportsEffort":false}]}}}"#;

/// A fake agent: answers `--version` and sign-in checks (with the file `login` in `control`
/// when there is one), records run `n` as `args.n`, `cwd.n`, `env.n` and `stdin.n` in
/// `control`, then runs `body` (with `$n` and `$CONTROL`).
pub(super) fn fake(control: &Path, name: &str, body: &str) -> PathBuf {
    std::fs::create_dir_all(control).unwrap();
    let program = control.join(name);
    let script = format!(
        "#!/bin/sh\n\
         CONTROL='{control}'\n\
         case \"$1\" in --version) echo '{name} 9.9.9'; exit 0;; login|auth) cat \"$CONTROL/login\" >&2 2>/dev/null || echo '{{\"loggedIn\": true}}'; exit 0;; esac\n\
         case \"$1\" in app-server) read -r l; echo '{{\"id\":1,\"result\":{{}}}}'; read -r l; read -r l; echo '{CODEX_MODELS}'; cat > /dev/null; exit 0;; esac\n\
         case \"$1\" in models) echo 'Fetching available models...' >&2; printf 'agy-fast\\tAgy Fast\\nagy-deep\\tAgy Deep\\n'; exit 0;; --help) echo '  --effort   Reasoning effort (low|high)' >&2; exit 0;; esac\n\
         case \"$*\" in *--strict-mcp-config*) read -r l; echo '{CLAUDE_MODELS}'; cat > /dev/null; exit 0;; esac\n\
         n=$(cat \"$CONTROL/count\" 2>/dev/null || echo 0); n=$((n+1)); echo $n > \"$CONTROL/count\"\n\
         printf '%s\\n' \"$@\" > \"$CONTROL/args.$n\"\n\
         pwd > \"$CONTROL/cwd.$n\"\n\
         env > \"$CONTROL/env.$n\"\n\
         case \"$*\" in *--replay-user-messages*) IFS= read -r l; printf '%s\\n' \"$l\" > \"$CONTROL/stdin.$n\";; *) cat > \"$CONTROL/stdin.$n\";; esac\n\
         {body}\n",
        control = control.display(),
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

pub(super) fn recorded(control: &Path, what: &str, run: u32) -> String {
    std::fs::read_to_string(control.join(format!("{what}.{run}"))).unwrap_or_default()
}

async fn until_file(path: &Path) {
    for _ in 0..500 {
        if path.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{} never appeared", path.display());
}

/// Registers the agent and lets the main account use it, alongside its accounts.
pub(super) async fn register(
    fixture: &Fixture,
    name: &str,
    kind: HostAgentKind,
    program: &Path,
    args: Vec<String>,
) -> String {
    let agent = fixture
        .team
        .add_agent(NewHostAgent {
            name: name.into(),
            kind,
            cli: None,
            program: program.display().to_string(),
            args,
            model: None,
            effort: None,
            concurrency: 1,
        })
        .await
        .unwrap();
    let (main, helper, id) = (fixture.main, fixture.helper, agent.id.clone());
    fixture
        .store
        .call(move |store| {
            let mut agents = store.team_settings(main)?.agents;
            agents.push(id);
            store.set_team_settings(&TeamSettingsRecord {
                instance: main,
                enabled: true,
                helpers: vec![helper],
                agents,
                factory_running: true,
            })
        })
        .await
        .unwrap();
    agent.id
}

pub(super) async fn delegate(fixture: &Fixture, agent: &str, task: &str) -> String {
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"agent": agent, "task": task, "title": "Fix login"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["type"], "agent");
    answer["job"].as_str().unwrap().to_owned()
}

/// What a fake Antigravity CLI prints for a task, as 1.5.8 does.
pub(super) const AGY_DONE: &str = r###"printf '%s\n' '{"event":"init","conversation_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5","init":{"cwd":"/w","model":"agy-deep","permission_mode":"always-proceed"}}' '{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{"parameters":{"CommandLine":"cargo test"}}}}' '{"event":"step_update","step_update":{"step_index":2,"state":"DONE","step_type":"tool","tool_name":"run_command"}}' '{"event":"result","result":{"status":"SUCCESS","response":"## What I did\nFixed it."}}'"###;

pub(super) const CODEX_DONE: &str = r###"printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}' '{"type":"turn.started"}' '{"type":"item.started","item":{"id":"i1","type":"command_execution","command":"bash -lc '"'"'cargo test'"'"'"}}' '{"type":"item.completed","item":{"id":"i1","type":"command_execution","exit_code":0}}' '{"type":"item.completed","item":{"id":"i2","type":"agent_message","text":"## What I did\nFixed it."}}' '{"type":"turn.completed","usage":{}}'"###;

#[tokio::test]
async fn codex_works_in_its_worktree_on_this_computer_and_reports_back() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let program = fake(&control, "codex", CODEX_DONE);
    let id = register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "codex", "Fix the login test").await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "review", "{snapshot}");
    assert_eq!(snapshot["helper"], "Codex");
    assert_eq!(snapshot["type"], "agent");
    assert_eq!(snapshot["report"], "## What I did\nFixed it.");
    assert_eq!(snapshot["commits"], json!(["abc1234 Fix the test"]));

    let worktree = fixture
        .repo
        .join(format!(".claude/worktrees/cm-codex-{job}"));
    let args: Vec<String> = recorded(&control, "args", 1)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        args[..6],
        [
            "exec",
            "--json",
            "--dangerously-bypass-approvals-and-sandbox",
            "--skip-git-repo-check",
            "-C",
            worktree.to_str().unwrap(),
        ]
    );
    // Its way to the main account, as Codex's own MCP settings, ahead of the stdin marker.
    let cm = fixture.root.join("cm");
    assert_eq!(
        args[6..9],
        [
            "-c".to_owned(),
            format!("mcp_servers.task.command='{}'", cm.display()),
            "-c".to_owned()
        ]
    );
    assert!(args[9].starts_with(&format!("mcp_servers.task.args=['team-task','{job}','k")));
    assert_eq!(args[10..], ["-"]);
    assert_eq!(
        recorded(&control, "cwd", 1).trim(),
        worktree.to_str().unwrap()
    );
    let input = recorded(&control, "stdin", 1);
    assert!(
        input.contains("You run directly on this computer"),
        "{input}"
    );
    assert!(input.ends_with("## Task\n\nFix the login test"), "{input}");
    let env = recorded(&control, "env", 1);
    assert!(
        env.contains("GIT_AUTHOR_NAME=Codex (Claude Manager)\n"),
        "{env}"
    );
    assert!(env.contains("GIT_COMMITTER_EMAIL=codex@claude-manager.invalid\n"));
    assert!(env.contains("PATH=/usr/bin:/bin\n"));

    let done = fixture.team.job(&job).unwrap();
    assert_eq!(done.helper, None);
    assert_eq!(done.agent.as_deref(), Some(id.as_str()));
    assert_eq!(done.helper_name, "Codex");
    assert_eq!(done.session.as_deref(), Some(THREAD));
    assert_eq!(done.branch, format!("cm/codex/{job}"));
    // Git ran only in the main account's Linux.
    let accounts: Vec<_> = fixture
        .linux
        .programs
        .lock()
        .unwrap()
        .iter()
        .map(|(account, _, _)| *account)
        .collect();
    assert!(accounts.iter().all(|account| *account == fixture.main));
    assert!(
        fixture
            .linux
            .git()
            .iter()
            .any(|git| git[..2] == ["worktree", "add"])
    );
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert_eq!(stored[0].agent.as_deref(), Some(id.as_str()));
    assert_eq!(stored[0].helper, None);
    assert!(!fixture.team.board().is_helping(fixture.main));
}

#[tokio::test]
async fn a_pause_waits_for_the_step_then_resume_continues_the_thread() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let body = r###"case "$*" in
*resume*) printf '%s\n' '{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"resumed"}}' '{"type":"turn.completed"}'; exit 0;;
esac
trap 'echo stopped > "$CONTROL/interrupted.$n"; exit 130' INT
printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}' '{"type":"item.started","item":{"id":"i1","type":"command_execution","command":"cargo test"}}'
while [ ! -e "$CONTROL/go" ]; do sleep 0.02; done
printf '%s\n' '{"type":"item.completed","item":{"id":"i1","type":"command_execution","exit_code":0}}'
while true; do sleep 0.02; done"###;
    let program = fake(&control, "codex", body);
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Codex", "Fix it").await;
    fixture
        .until(&job, |job| job.step.as_deref() == Some("Bash cargo test"))
        .await;
    let (answer, is_error) = fixture.call("pause", json!({"job": job})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["state"], "pausing");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !control.join("interrupted.1").exists(),
        "the command under way finishes first"
    );
    std::fs::write(control.join("go"), "").unwrap();
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "paused", "{snapshot}");
    assert!(
        control.join("interrupted.1").exists(),
        "the group got SIGINT"
    );
    assert_eq!(snapshot["note"], "Paused after a step finished.");

    let (answer, is_error) = fixture.call("resume", json!({"job": job})).await;
    assert!(!is_error, "{answer}");
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "review", "{snapshot}");
    assert_eq!(snapshot["report"], "resumed");
    let args = recorded(&control, "args", 2);
    assert!(
        args.starts_with("exec\nresume\n--json\n--dangerously-bypass-approvals-and-sandbox\n"),
        "{args}"
    );
    assert!(args.ends_with(&format!("{THREAD}\n-\n")), "{args}");
    assert_eq!(
        recorded(&control, "stdin", 2),
        "Continue the task you were working on."
    );
}

#[tokio::test]
async fn cancel_ends_everything_the_agent_started() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let body = r###"sleep 60 & echo $! > "$CONTROL/child"
perl -e 'use POSIX; POSIX::setsid(); sleep 300' & echo $! > "$CONTROL/session"
printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}'
trap '' TERM
while true; do sleep 0.02; done"###;
    let program = fake(&control, "codex", body);
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Codex", "Fix it").await;
    until_file(&control.join("child")).await;
    until_file(&control.join("session")).await;
    fixture.until(&job, |job| job.session.is_some()).await;
    let (_, is_error) = fixture.call("cancel", json!({"job": job})).await;
    assert!(!is_error);
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "cancelled", "{snapshot}");
    let child: i32 = std::fs::read_to_string(control.join("child"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // Codex starts its commands in groups and sessions of their own; they end too.
    let session: i32 = std::fs::read_to_string(control.join("session"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    for pid in [child, session] {
        let pid = nix::unistd::Pid::from_raw(pid);
        let mut is_gone = false;
        for _ in 0..200 {
            if cm_platform::ProcessIdentity::of(pid.as_raw() as u32)
                .unwrap()
                .is_none()
            {
                is_gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(is_gone, "{pid} outlived the cancel");
    }
}

#[tokio::test]
async fn a_custom_program_reruns_its_task_with_what_it_reported() {
    let fixture = fixture().await;
    let control = fixture.root.join("runner");
    let body = r###"echo "Working"
echo "Done with run $n""###;
    let program = fake(&control, "runner", body);
    register(
        &fixture,
        "Runner",
        HostAgentKind::Custom,
        &program,
        vec!["--quiet".into()],
    )
    .await;
    let job = delegate(&fixture, "Runner", "Make it faster").await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "review", "{snapshot}");
    assert_eq!(snapshot["report"], "Working\nDone with run 1");
    assert_eq!(recorded(&control, "args", 1), "--quiet\n");
    assert!(recorded(&control, "stdin", 1).ends_with("## Task\n\nMake it faster"));
    assert_eq!(fixture.team.job(&job).unwrap().session, None);

    let (answer, is_error) = fixture
        .call("reply", json!({"job": job, "message": "Now the docs"}))
        .await;
    assert!(!is_error, "{answer}");
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["report"], "Working\nDone with run 2");
    let input = recorded(&control, "stdin", 2);
    assert!(input.contains("## Task\n\nMake it faster"), "{input}");
    assert!(
        input.contains("## What you reported last time\n\nWorking\nDone with run 1"),
        "{input}"
    );
    assert!(input.ends_with("## Follow-up\n\nNow the docs"), "{input}");
}

#[tokio::test]
async fn a_failing_custom_program_fails_with_its_last_line() {
    let fixture = fixture().await;
    let control = fixture.root.join("runner");
    let program = fake(
        &control,
        "runner",
        "echo 'compiling'; echo 'error: 2 tests failed'; exit 3",
    );
    register(
        &fixture,
        "Runner",
        HostAgentKind::Custom,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Runner", "Go").await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "failed");
    assert_eq!(
        snapshot["note"],
        "Runner reported an error: error: 2 tests failed"
    );
}

#[tokio::test]
async fn claude_code_here_gets_the_instructions_as_a_system_prompt() {
    let fixture = fixture().await;
    let control = fixture.root.join("claude");
    let body = r###"printf '%s\n' '{"type":"system","subtype":"init","session_id":"5f0c7d2e-1111-4a5b-9c3d-000000000001","model":"claude-opus-4-1"}' '{"type":"result","is_error":false,"result":"## What I did\nDone"}'"###;
    let program = fake(&control, "claude", body);
    register(
        &fixture,
        "Claude here",
        HostAgentKind::ClaudeCode,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Claude here", "Fix the login test").await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "review", "{snapshot}");
    assert_eq!(snapshot["model"], "claude-opus-4-1");
    assert_eq!(
        fixture.team.job(&job).unwrap().branch,
        format!("cm/claude-here/{job}")
    );
    let args: Vec<String> = recorded(&control, "args", 1)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        args[..6],
        [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-mode",
            "bypassPermissions"
        ]
    );
    assert_eq!(
        args[6..9],
        ["--input-format", "stream-json", "--replay-user-messages"]
    );
    assert_eq!(args[9], "--append-system-prompt");
    let config = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--mcp-config="))
        .expect("its way to the main account");
    let config: serde_json::Value = serde_json::from_str(config).unwrap();
    assert_eq!(config["mcpServers"]["task"]["args"][0], "team-task");
    assert_eq!(config["mcpServers"]["task"]["args"][1], job.as_str());
    assert!(args.contains(&"--allowedTools=mcp__task".to_owned()));
    let message: serde_json::Value =
        serde_json::from_str(recorded(&control, "stdin", 1).trim_end()).unwrap();
    assert_eq!(message["type"], "user");
    assert_eq!(
        message["message"]["content"][0]["text"],
        "Fix the login test"
    );
}

#[tokio::test]
async fn agents_are_listed_and_refused_like_accounts() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let program = fake(&control, "codex", CODEX_DONE);
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let (answer, is_error) = fixture.call("helpers", json!({})).await;
    assert!(!is_error, "{answer}");
    let agent = answer["helpers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|helper| helper["type"] == "agent")
        .cloned()
        .unwrap();
    let mut agent = agent;
    let models = agent.as_object_mut().unwrap().remove("models").unwrap();
    assert_eq!(models.as_array().unwrap().len(), 2, "{models}");
    assert_eq!(
        agent,
        json!({"type": "agent", "agent": "Codex", "kind": "codex", "version": "codex 9.9.9",
            "available": true, "writable": true, "activeJobs": 0, "concurrency": 1})
    );
    let refusal = |answer: Value| answer["error"].as_str().unwrap().to_owned();
    for (arguments, expected) in [
        (
            json!({"agent": "Codex", "account": "Lucky", "task": "x", "title": "t"}),
            "not both",
        ),
        (
            json!({"task": "x", "title": "t"}),
            "name the account or the agent",
        ),
        (
            json!({"agent": "Codex", "task": "x", "title": "t", "model": "opus"}),
            "not one of its models",
        ),
        (
            json!({"agent": "Gemini", "task": "x", "title": "t"}),
            "not one of the agents",
        ),
    ] {
        let (answer, is_error) = fixture.call("delegate", arguments).await;
        assert!(is_error);
        assert!(refusal(answer.clone()).contains(expected), "{answer}");
    }
    let (folder, main) = (fixture.folder, fixture.main);
    fixture
        .store
        .call(move |store| store.set_folder_read_only(folder, main, true))
        .await
        .unwrap();
    let (answer, _) = fixture
        .call(
            "delegate",
            json!({"agent": "Codex", "task": "x", "title": "t"}),
        )
        .await;
    assert!(refusal(answer).contains("this account may only read"));
    std::fs::remove_file(&program).unwrap();
    let (answer, _) = fixture.call("helpers", json!({})).await;
    let agent = answer["helpers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|helper| helper["type"] == "agent")
        .cloned()
        .unwrap();
    assert_eq!(agent["available"], false, "{agent}");
    assert!(agent["problem"].as_str().unwrap().contains("not found"));
}

#[tokio::test]
async fn removing_an_agent_waits_for_its_task_and_leaves_every_list() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let body = r###"printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}'
while [ ! -e "$CONTROL/go" ]; do sleep 0.02; done
printf '%s\n' '{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"ok"}}' '{"type":"turn.completed"}'"###;
    let program = fake(&control, "codex", body);
    let id = register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Codex", "Fix it").await;
    fixture.until(&job, |job| job.session.is_some()).await;
    let refused = fixture.team.remove_agent(&id).await.unwrap_err();
    assert_eq!(refused.code, cm_proto::ErrorCode::InvalidRequest);
    std::fs::write(control.join("go"), "").unwrap();
    assert_eq!(fixture.waited(&job).await["state"], "review");

    let mut events = fixture.events.subscribe();
    fixture.team.remove_agent(&id).await.unwrap();
    let main = fixture.main;
    let settings = fixture
        .store
        .call(move |store| store.team_settings(main))
        .await
        .unwrap();
    assert!(settings.agents.is_empty());
    let mut changed = false;
    let mut listed = None;
    while let Ok(event) = events.try_recv() {
        match event {
            Event::TeamChanged(settings) => changed = settings.agents.is_empty(),
            Event::TeamAgents(agents) => listed = Some(agents),
            _ => {}
        }
    }
    assert!(changed, "the main account hears its list changed");
    assert_eq!(listed, Some(Vec::new()));
    // The finished task stays, and cannot go on without its agent.
    let (answer, is_error) = fixture
        .call("reply", json!({"job": job, "message": "more"}))
        .await;
    assert!(is_error);
    assert!(
        answer["error"].as_str().unwrap().contains("may no longer"),
        "{answer}"
    );
}

#[tokio::test]
async fn stopping_claude_manager_pauses_an_agent_at_work() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let body = r###"trap 'exit 130' INT
printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}'
while true; do sleep 0.02; done"###;
    let program = fake(&control, "codex", body);
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Codex", "Fix it").await;
    fixture.until(&job, |job| job.session.is_some()).await;
    fixture.team.shutdown().await;
    let stopped = fixture.team.job(&job).unwrap();
    assert_eq!(stopped.state, TeamJobState::Paused);
    assert!(stopped.note.unwrap().contains("Claude Manager stopped"));
}

#[tokio::test]
async fn an_agent_that_goes_quiet_is_ended_though_it_ignores_term() {
    use tokio::sync::watch;

    use crate::team::board::Wish;
    use crate::team::output::Parser;
    use crate::team::runner::{Doer, Task};
    use crate::team::watchdog::{WATCHDOG, Watchdog};

    WATCHDOG.with(|watchdog| {
        watchdog.set(Some(Watchdog {
            report_exit: Duration::from_secs(120),
            account_gone: Duration::from_secs(30),
            liveness_every: Duration::from_secs(30),
            quiet_between: Duration::from_millis(300),
            quiet_during: Duration::from_millis(300),
            quiet_most: Duration::from_secs(1),
        }));
    });
    let fixture = fixture().await;
    let control = fixture.root.join("slow");
    let program = fake(&control, "slow", "trap '' TERM; sleep 30");
    let agent = super::Agent {
        id: "a0001".into(),
        name: "Slow".into(),
        kind: HostAgentKind::Custom,
        cli: None,
        program: program.clone(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        version: None,
    };
    let launch = super::process::Launch {
        program,
        args: Vec::new(),
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        cwd: fixture.root.clone(),
        verbatim: None,
    };
    let process = fixture.team.computer.spawn(&launch).unwrap();
    let task = Task {
        leader: fixture.main,
        leader_name: "Main".into(),
        git: fixture.main,
        git_name: "Main".into(),
        doer: Doer::Agent(agent),
        helper_name: "Slow".into(),
        helper_slug: "slow".into(),
        branch: "cm/slow/t0000a".into(),
        worktree: fixture.root.clone(),
        repository: fixture.repo.clone(),
        base_folder: fixture.repo.clone(),
        base: "abc".into(),
        session: None,
        model: None,
        effort: None,
        origin: "team:t0000a".into(),
        kept_task: Some("x".into()),
        brief: None,
    };
    let (_wishes, mut wish) = watch::channel(Wish::Run);
    let started = std::time::Instant::now();
    let ended = crate::team::supervise::supervise(
        &fixture.team,
        "t0000a",
        &task,
        process,
        crate::team::live::feed::Feed::Text("go".into()),
        Parser::of(HostAgentKind::Custom),
        &mut wish,
    )
    .await;
    // It reruns its task to go on, so it waits rather than fails.
    assert_eq!(ended.state, TeamJobState::Paused);
    assert!(
        matches!(
            ended.note,
            Some(crate::team::note::Note::Unresponsive { step: None, .. })
        ),
        "{:?}",
        ended.note
    );
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "SIGTERM was ignored, then killed"
    );
    assert!(
        std::fs::read_dir(fixture.root.join("pids"))
            .unwrap()
            .count()
            == 0,
        "the record of the program is gone"
    );
}

#[tokio::test]
async fn antigravity_gets_the_task_as_one_message_with_the_chosen_model_and_effort() {
    let fixture = fixture().await;
    let control = fixture.root.join("agy");
    let program = fake(&control, "agy", AGY_DONE);
    let options = fixture
        .team
        .agent_options(cm_proto::AgentOptionsQuery {
            kind: HostAgentKind::Antigravity,
            program: program.display().to_string(),
            refresh: false,
        })
        .await
        .unwrap();
    assert_eq!(options.problem, None);
    let ids: Vec<&str> = options
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(ids, ["agy-fast", "agy-deep"]);
    assert_eq!(options.models[1].efforts, ["low", "high"]);
    assert!(!control.join("count").exists(), "asking is not a task run");

    register(
        &fixture,
        "Antigravity",
        HostAgentKind::Antigravity,
        &program,
        Vec::new(),
    )
    .await;
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"agent": "antigravity", "task": "Fix the login test", "title": "Fix login",
                   "model": "agy-deep", "effort": "high"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "review", "{snapshot}");
    assert_eq!(snapshot["report"], "## What I did\nFixed it.");

    let worktree = fixture
        .repo
        .join(format!(".claude/worktrees/cm-antigravity-{job}"));
    let args: Vec<String> = recorded(&control, "args", 1)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        args,
        [
            "--print=",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--dangerously-skip-permissions",
            "--disable-slash-commands",
            "--model",
            "agy-deep",
            "--effort",
            "high"
        ]
    );
    assert_eq!(
        recorded(&control, "cwd", 1).trim(),
        worktree.to_str().unwrap()
    );
    let input = recorded(&control, "stdin", 1);
    let message: Value = serde_json::from_str(input.trim_end()).unwrap();
    assert_eq!(message["event"], "user");
    let text = message["message"]["content"].as_str().unwrap();
    assert!(text.contains("You run directly on this computer"), "{text}");
    assert!(text.ends_with("## Task\n\nFix the login test"), "{text}");

    let done = fixture.team.job(&job).unwrap();
    assert_eq!(done.session.as_deref(), Some(THREAD));
    assert_eq!(
        (done.model.as_deref(), done.effort.as_deref()),
        (Some("agy-deep"), Some("high"))
    );
}
