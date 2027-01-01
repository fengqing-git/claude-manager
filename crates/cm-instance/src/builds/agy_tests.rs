//! What agy may do while it plans and what needs no asking, by the programs that Linux runs.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use cm_model::BuildPlace;
use serde_json::{Value, json};

use super::GUARD;
use super::agy::{AGY_GUARD_TEXT, agy_guard_program, agy_hooks, agy_told};
use super::tests::python;

/// Lines, whether each only looks, and whether it is for another computer.
const READING: &str = include_str!("reading_cases.json");
const LIBEXEC: &str = "/usr/local/libexec/cm";
const CHAT: &str = "0f4e2c1a7b3d4e5f8a9b1c2d3e4f5a6b";
const TALK: &str = "9229fc6b-9801-41e8-a1be-37cfdfb47c16";
const SUBAGENT: &str = "11111111-9801-41e8-a1be-37cfdfb47c16";

#[test]
fn only_what_is_known_to_look_is_taken_for_reading() {
    let folder = tempfile::tempdir().unwrap();
    let output = python(
        &agy_guard_program(),
        folder.path(),
        "cases = json.loads(sys.stdin.read())\n\
         print(json.dumps([module.why_it_changes(line, bool(more)) for line, _, *more in cases]))",
        READING.as_bytes(),
    );
    let judged: Vec<Option<String>> = serde_json::from_str(&output).unwrap();
    let cases: Vec<Vec<Value>> = serde_json::from_str(READING).unwrap();
    assert!(cases.len() > 340);
    assert_eq!(judged.len(), cases.len());
    for (case, why) in cases.iter().zip(&judged) {
        assert_eq!(why.is_none(), case[1] == true, "{case:?}: {why:?}");
    }
}

/// A Linux with the guard in it, as far as the hook goes.
struct Linux(tempfile::TempDir);

impl Linux {
    fn new() -> Self {
        let linux = Self(tempfile::tempdir().unwrap());
        for folder in ["bin", "home/.cache/cm/agy-modes", "plugin", "run"] {
            fs::create_dir_all(linux.path(folder)).unwrap();
        }
        let here = |text: &str| text.replace(LIBEXEC, linux.0.path().to_str().unwrap());
        // Everything is shared, and builds run on the computer.
        let guard = here(GUARD).replace(
            "/etc/cm/builds.json",
            linux.path("builds.json").to_str().unwrap(),
        );
        let guard = guard.replace(
            "\nif __name__ ==",
            "\nis_shared = lambda path: True\n\nif __name__ ==",
        );
        linux.put("build-guard", &guard);
        linux.put("heavy-commands.json", cm_model::heavy_command::TABLE_JSON);
        linux.put("builds.json", r#"{"place": "host", "host": "macos"}"#);
        linux.put("agy-guard.py", &here(&agy_guard_program()));
        let wrapper = here(AGY_GUARD_TEXT).replace("/usr/bin/python3", "python3");
        linux.program("agy-guard", &format!("#!/bin/sh\n{wrapper}"));
        // This computer may have none.
        linux.program("bin/timeout", "#!/bin/sh\nshift\nexec \"$@\"\n");
        let approved = json!({ "approved": ["mcp__host", "mcp__cm-plugins__developer_me"] });
        linux.put("plugin/claude-manager.json", &approved.to_string());
        linux
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.0.path().join(name)
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    fn program(&self, name: &str, text: &str) {
        self.put(name, text);
        fs::set_permissions(self.path(name), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The relay heard which mode the conversation is in.
    fn mode(&self, mode: &str) {
        let known = format!(r#"{{"session": "{TALK}", "mode": "{mode}"}}"#);
        self.put(&format!("home/.cache/cm/agy-modes/{CHAT}"), &known);
    }

    /// What agy hears, whole; `chat` for a conversation of the app's.
    fn heard(&self, said: &Value, chat: Option<&str>) -> String {
        self.heard_of(&said.to_string(), chat)
    }

    fn heard_of(&self, said: &str, chat: Option<&str>) -> String {
        let path = std::env::var("PATH").unwrap_or_default();
        let mut command = Command::new(self.path("agy-guard"));
        command
            .env("PATH", format!("{}:{path}", self.path("bin").display()))
            .env("HOME", self.path("home"))
            .env("PLUGIN_ROOT", self.path("plugin"))
            .env("XDG_RUNTIME_DIR", self.path("run"))
            .env_remove("CM_AGY_CHAT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(chat) = chat {
            command.env("CM_AGY_CHAT", chat);
        }
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        let _ = child.stdin.take().unwrap().write_all(said.as_bytes());
        let output = child.wait_with_output().unwrap();
        // Any other end, or a word beside the one object, and agy runs the tool.
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// `None`: agy goes on as if nobody had been asked. Else its decision.
    fn decides(&self, said: &Value, chat: Option<&str>) -> Option<(String, String)> {
        let heard: Value = serde_json::from_str(&self.heard(said, chat)).unwrap();
        let text = |key: &str| heard[key].as_str().unwrap_or_default().to_owned();
        let decision = text("decision");
        (!decision.is_empty()).then(|| (decision, text("reason")))
    }
}

/// A call as agy tells a hook of it.
fn said(tool: &str, args: Value, words: &str) -> Value {
    json!({
        "conversationId": TALK,
        "rootConversationId": TALK,
        "cwd": "/Users/me/app",
        "hookEventName": "PreToolUse",
        "lastUserInput": words,
        "toolCall": { "id": "c1", "name": tool, "args": args },
    })
}

fn run(command: &str) -> Value {
    said("run_command", json!({ "CommandLine": command }), "hello")
}

fn ours(server: &str, tool: &str, arguments: Value) -> Value {
    let args = json!({ "ServerName": server, "ToolName": tool, "Arguments": arguments });
    said("call_mcp_tool", args, "hello")
}

#[test]
fn a_conversation_that_plans_changes_nothing() {
    let linux = Linux::new();
    linux.mode("plan");
    let brain = linux.path(&format!(
        "home/.gemini/antigravity-cli/brain/{TALK}/plan.md"
    ));
    let brain = brain.to_str().unwrap();
    let up = brain.replace("plan.md", "../../../settings.json");
    let write = |path: &str| {
        said(
            "write_file",
            json!({ "Path": path, "Content": "x" }),
            "hello",
        )
    };
    for turned_away in [
        write("/Users/me/app/main.rs"),
        write("main.rs"),
        write(&up),
        said("edit_file", json!({ "Path": "/Users/me/app/main.rs" }), "x"),
        run("rm -rf build"),
        run("echo a > b.txt"),
        run("cargo build"),
        said("run_workflow", json!({ "Script": "print(1)" }), "x"),
        said("swarm", json!({}), "x"),
        said("generate_image", json!({}), "x"),
        said("manage_task", json!({ "Action": "send_input" }), "x"),
        said("a_tool_of_a_later_release", json!({}), "x"),
        ours(
            "claude-manager_host",
            "run",
            json!({ "command": "git push" }),
        ),
        ours("claude-manager_host", "run", json!({ "command": ["ls"] })),
        ours("claude-manager_host", "run", json!("ls")),
        ours(
            "claude-manager_host",
            "run",
            json!({ "command": "ls", "env": { "PATH": "/tmp/x" } }),
        ),
        ours(
            "claude-manager_ssh",
            "job_start",
            json!({ "command": "ls", "of_a_later_release": 1 }),
        ),
        said("run_command", json!({ "CommandLine": ["ls"] }), "x"),
        said("invoke_subagent", json!({ "Workspace": "branch" }), "x"),
        said(
            "invoke_subagent",
            json!({ "Subagents": [{ "Prompt": "x" }, { "Workspace": "share" }] }),
            "x",
        ),
        ours("claude-manager_host", "click", json!({ "x": 1 })),
        ours("claude-manager_host", "clipboard", json!({ "text": "x" })),
        ours("claude-manager_ssh", "upload", json!({})),
        ours("claude-manager_cm-pages", "publish_page", json!({})),
        ours("claude-manager_cm-plugins", "plugin_submit", json!({})),
    ] {
        let call = turned_away["toolCall"].to_string();
        let (decision, reason) = linux.decides(&turned_away, Some(CHAT)).expect(&call);
        assert_eq!(decision, "deny", "{call}");
        assert!(
            reason.contains("this conversation is in plan mode"),
            "{reason}"
        );
    }
    for fine in [
        write(brain),
        run("git log --oneline | head -20"),
        said("read_file", json!({ "Path": "/etc/hosts" }), "x"),
        said("search_web", json!({ "query": "x" }), "x"),
        said("invoke_subagent", json!({ "Prompt": "x" }), "x"),
        said("invoke_subagent", json!({ "Workspace": "inherit" }), "x"),
        said("update_steps", json!({}), "x"),
        said("manage_task", json!({ "Action": "status" }), "x"),
        // The person is asked about these as always.
        ours("notes", "save", json!({})),
        ours("claude-manager_notes", "save", json!({})),
        // And about each command on another computer, though it only looks.
        ours("claude-manager_host", "run", json!({ "command": "ls" })),
        ours(
            "claude-manager_ssh",
            "job_start",
            json!({ "server": "a", "command": "git log", "env": { "LANG": "C" } }),
        ),
    ] {
        let call = fine["toolCall"].to_string();
        assert_eq!(linux.decides(&fine, Some(CHAT)), None, "{call}");
    }
    // As outside plan mode.
    let looks = ours("claude-manager_host", "job_read", json!({}));
    assert_eq!(linux.decides(&looks, Some(CHAT)).unwrap().0, "auto_approve");
}

#[test]
fn a_command_is_judged_by_the_mode_it_is_run_in() {
    let linux = Linux::new();
    let on_the_computer =
        |command: &str| ours("claude-manager_host", "run", json!({ "command": command }));
    let decides = |said: &Value| {
        linux
            .decides(said, Some(CHAT))
            .map(|(decision, _)| decision)
    };
    let (deny, approve) = (Some("deny".to_owned()), Some("auto_approve".to_owned()));
    for not_planning in ["default", "accept-edits", "default"] {
        linux.mode(not_planning);
        assert_eq!(decides(&on_the_computer("touch x")), approve);
        assert_eq!(decides(&on_the_computer("ls")), approve);
        assert_eq!(decides(&run("rm -rf build")), None);
        linux.mode("plan");
        assert_eq!(decides(&on_the_computer("touch x")), deny);
        assert_eq!(decides(&on_the_computer("ls")), None);
        assert_eq!(decides(&run("rm -rf build")), deny);
    }
}

/// A subagent has nothing of the person's words, and is of the conversation it works for.
#[test]
fn whatever_works_for_a_conversation_that_plans_is_held_to_it() {
    let linux = Linux::new();
    let by_subagent = |command: &str| {
        let mut said = run(command);
        said["conversationId"] = SUBAGENT.into();
        said["lastUserInput"] = "".into();
        said
    };
    linux.mode("plan");
    let denied = linux.decides(&by_subagent("touch x"), Some(CHAT)).unwrap();
    assert_eq!(denied.0, "deny");
    // In a terminal the conversation's own words are all there is, and it began before them.
    assert_eq!(linux.decides(&by_subagent("touch x"), None), None);
    let planning = said("run_command", json!({ "CommandLine": "ls" }), "/plan do it");
    assert_eq!(linux.decides(&planning, None), None);
    assert_eq!(
        linux.decides(&by_subagent("touch x"), None).unwrap().0,
        "deny"
    );
    assert_eq!(linux.decides(&run("touch x"), None), None);
    assert_eq!(linux.decides(&by_subagent("touch x"), None), None);
}

#[test]
fn the_mode_the_app_set_counts_and_not_the_words_of_the_turn() {
    let linux = Linux::new();
    let words = |words: &str| said("run_command", json!({ "CommandLine": "touch x" }), words);
    // The person agreed to the plan: the turn goes on, with the words it began with.
    linux.mode("accept-edits");
    assert_eq!(linux.decides(&words("/plan do it"), Some(CHAT)), None);
    // Nobody heard a mode yet, or it is another conversation, as of an `agy` that a command of
    // the app's conversation started.
    let mut other = words("/plan do it");
    other["conversationId"] = SUBAGENT.into();
    other["rootConversationId"] = SUBAGENT.into();
    assert_eq!(linux.decides(&other, Some(CHAT)).unwrap().0, "deny");
    fs::remove_file(linux.path(&format!("home/.cache/cm/agy-modes/{CHAT}"))).unwrap();
    assert_eq!(
        linux.decides(&words("/plan do it"), Some(CHAT)).unwrap().0,
        "deny"
    );
    for no_plan in ["the /planner", "a/plan", "make a plan", "/goal do it"] {
        assert_eq!(linux.decides(&words(no_plan), None), None, "{no_plan}");
    }
}

#[test]
fn builds_go_to_the_computer_as_the_other_agents_do() {
    let linux = Linux::new();
    linux.mode("default");
    for chat in [Some(CHAT), None] {
        let (decision, reason) = linux
            .decides(&run("cd web && npm ci && npm test"), chat)
            .unwrap();
        assert_eq!(decision, "deny");
        assert!(reason.starts_with("npm ci\n"), "{reason}");
        assert!(reason.contains("claude-manager_host"), "{reason}");
        assert!(reason.contains("call_mcp_tool"), "{reason}");
        assert!(reason.contains("\"/Users/me/app/web\""), "{reason}");
        assert_eq!(linux.decides(&run("git status"), chat), None);
    }
    linux.put("builds.json", r#"{"place": "linux", "host": "macos"}"#);
    assert_eq!(linux.decides(&run("cargo build"), Some(CHAT)), None);
    // Without the other agents' guard nothing is turned away, and nothing fails.
    fs::remove_file(linux.path("build-guard")).unwrap();
    assert_eq!(linux.decides(&run("cargo build"), Some(CHAT)), None);
}

#[test]
fn only_our_tools_go_without_asking_and_only_in_the_apps_conversations() {
    let linux = Linux::new();
    linux.mode("default");
    let decides = |server: &str, tool: &str, chat| {
        let decided = linux.decides(&ours(server, tool, json!({ "command": "ls" })), chat);
        decided.map(|(decision, _)| decision)
    };
    let approved = Some("auto_approve".to_owned());
    assert_eq!(decides("claude-manager_host", "run", Some(CHAT)), approved);
    let plugins = "claude-manager_cm-plugins";
    assert_eq!(decides(plugins, "developer_me", Some(CHAT)), approved);
    for (server, tool) in [
        (plugins, "plugin_submit"),
        ("claude-manager_host2", "run"),
        ("claude-manager_notes", "save"),
        ("host", "run"),
        ("mcp__host", "run"),
    ] {
        assert_eq!(decides(server, tool, Some(CHAT)), None, "{server} {tool}");
    }
    // In a terminal, and in one that another program made up.
    assert_eq!(decides("claude-manager_host", "run", None), None);
    let made_up = Some("ffffffffffffffffffffffffffffffff");
    assert_eq!(decides("claude-manager_host", "run", made_up), None);
    fs::remove_file(linux.path("plugin/claude-manager.json")).unwrap();
    assert_eq!(decides("claude-manager_host", "run", Some(CHAT)), None);
}

/// agy runs a tool whose hook fails: `agy-guard` sees to it that a plan stays one.
#[test]
fn a_guard_that_breaks_still_keeps_plan_mode() {
    let breaks: [(&str, &str); 4] = [
        ("it fails", "raise SystemExit(3)\n"),
        ("it says nothing", "\n"),
        ("it is no program", "def (\n"),
        (
            "it is ended",
            "import os, signal\nos.kill(os.getpid(), signal.SIGKILL)\n",
        ),
    ];
    for (what, text) in breaks {
        let linux = Linux::new();
        linux.put("agy-guard.py", text);
        linux.mode("plan");
        let (decision, reason) = linux.decides(&run("touch x"), Some(CHAT)).expect(what);
        assert_eq!(decision, "deny", "{what}");
        assert!(reason.contains("plan mode"), "{reason}");
        linux.mode("default");
        assert_eq!(linux.heard(&run("touch x"), Some(CHAT)), "{}", "{what}");
        // In a terminal, with agy's own spelling of what it says.
        let planning = said("run_command", json!({ "CommandLine": "ls" }), "/plan it");
        assert_eq!(linux.decides(&planning, None).expect(what).0, "deny");
        let spaced = planning.to_string().replace("\":\"", "\": \"");
        assert!(linux.heard_of(&spaced, None).contains("deny"), "{what}");
    }
    let linux = Linux::new();
    fs::remove_file(linux.path("agy-guard.py")).unwrap();
    linux.mode("plan");
    let denied = linux.decides(&run("ls"), Some(CHAT)).unwrap();
    assert_eq!(denied.0, "deny");
    // What nobody understands, neither one reads.
    let linux = Linux::new();
    linux.mode("plan");
    for odd in ["", "null", "[]", "{}", "{\"toolCall\": {}}"] {
        assert!(
            linux.heard_of(odd, Some(CHAT)).contains("\"deny\""),
            "{odd}"
        );
        assert_eq!(linux.heard_of(odd, None), "{}", "{odd}");
    }
}

/// `tell` of the guard is what the other agents hear as a session starts.
#[test]
fn agy_hears_of_builds_what_the_others_do() {
    for place in [BuildPlace::Host, BuildPlace::Linux] {
        let host = if cfg!(windows) { "windows" } else { "macos" };
        let state = json!({ "place": place, "host": host });
        let folder = tempfile::tempdir().unwrap();
        let output = python(
            GUARD,
            Path::new(folder.path()),
            "answer = module.tell({}, json.loads(sys.stdin.read()), 'session', 'agy')\n\
             print(json.dumps(answer['hookSpecificOutput']['additionalContext']))",
            state.to_string().as_bytes(),
        );
        let told: String = serde_json::from_str(&output).unwrap();
        assert_eq!(agy_told(place), told);
    }
}

#[test]
fn every_tool_is_asked_about() {
    let hooks = agy_hooks("claude-manager");
    let hook = &hooks["claude-manager"]["PreToolUse"][0];
    assert_eq!(hook["matcher"], "*");
    assert_eq!(hook["hooks"][0]["command"], super::agy::AGY_GUARD);
    // The guard's program has to be given up on before the hook is.
    let limit = AGY_GUARD_TEXT.split("timeout ").nth(1).unwrap();
    let limit: u64 = limit.split(' ').next().unwrap().parse().unwrap();
    assert!(hook["hooks"][0]["timeout"].as_u64().unwrap() > limit + 2);
}
