use std::path::PathBuf;

use super::*;

fn agent(kind: HostAgentKind, model: Option<&str>) -> Agent {
    Agent {
        id: "a0001".into(),
        name: "Agent".into(),
        kind,
        cli: None,
        program: PathBuf::from("/usr/local/bin/agent"),
        args: if kind == HostAgentKind::Custom {
            vec!["--quiet".into(), "run".into()]
        } else {
            Vec::new()
        },
        model: model.map(str::to_owned),
        effort: None,
        concurrency: 1,
        version: None,
        codex_home: None,
    }
}

const SESSION: &str = "01a1d6aa-a4c0-72a2-b06f-ce07465de3e5";

/// The agent's own model and effort, as a task without a choice of its own runs with.
fn choice(agent: &Agent) -> Choice<'_> {
    Choice {
        model: agent.model.as_deref(),
        effort: agent.effort.as_deref(),
    }
}

fn again(session: Option<&'static str>) -> Turn<'static> {
    Turn::Again {
        session,
        message: "And the docs",
        task: None,
        previous: None,
        images: &[],
    }
}

#[test]
fn codex_runs_unsandboxed_with_json_events_in_the_worktree() {
    let codex = agent(HostAgentKind::Codex, Some("gpt-5-codex"));
    assert_eq!(
        arguments(
            &codex,
            choice(&codex),
            &Turn::Fresh { task: "x" },
            "rules",
            "/r/.claude/worktrees/w"
        ),
        [
            "exec",
            "--json",
            "--dangerously-bypass-approvals-and-sandbox",
            "--skip-git-repo-check",
            "-C",
            "/r/.claude/worktrees/w",
            "-m",
            "gpt-5-codex",
            "-"
        ]
    );
    assert_eq!(
        arguments(&codex, choice(&codex), &again(Some(SESSION)), "rules", "/w"),
        [
            "exec",
            "resume",
            "--json",
            "--dangerously-bypass-approvals-and-sandbox",
            "--skip-git-repo-check",
            "-m",
            "gpt-5-codex",
            SESSION,
            "-"
        ]
    );
}

#[test]
fn claude_code_and_gemini_never_ask() {
    let claude = agent(HostAgentKind::ClaudeCode, None);
    let args = arguments(
        &claude,
        choice(&claude),
        &again(Some(SESSION)),
        "rules",
        "/w",
    );
    assert_eq!(
        args,
        [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-mode",
            "bypassPermissions",
            "--input-format",
            "stream-json",
            "--replay-user-messages",
            "--resume",
            SESSION,
            "--append-system-prompt",
            "rules"
        ]
    );
    let gemini = agent(HostAgentKind::Gemini, Some("gemini-2.5-pro"));
    assert_eq!(
        arguments(
            &gemini,
            choice(&gemini),
            &Turn::Fresh { task: "x" },
            "rules",
            "/w"
        ),
        [
            "--output-format",
            "stream-json",
            "--yolo",
            "--model",
            "gemini-2.5-pro"
        ]
    );
    assert_eq!(
        arguments(
            &gemini,
            choice(&gemini),
            &again(Some(SESSION)),
            "rules",
            "/w"
        )[5..],
        ["--resume", SESSION]
    );
}

#[test]
fn antigravity_reads_one_stream_json_message_and_never_asks() {
    let mut agy = agent(HostAgentKind::Antigravity, Some("gemini-3.8-flash-low"));
    agy.effort = Some("low".into());
    let fresh = arguments(
        &agy,
        choice(&agy),
        &Turn::Fresh { task: "x" },
        "rules",
        "/w",
    );
    assert_eq!(
        fresh,
        [
            "--print=",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--dangerously-skip-permissions",
            "--disable-slash-commands",
            "--model",
            "gemini-3.8-flash-low",
            "--effort",
            "low"
        ]
    );
    assert_eq!(
        arguments(&agy, choice(&agy), &again(Some(SESSION)), "rules", "/w")[11..],
        ["--conversation", SESSION]
    );
    let line = input(
        HostAgentKind::Antigravity,
        &Turn::Fresh {
            task: "Add \"subtract\"\nthen test",
        },
        "rules",
    );
    assert!(
        line.ends_with('\n') && line.matches('\n').count() == 1,
        "{line}"
    );
    let message: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(message["event"], "user");
    assert_eq!(
        message["message"]["content"],
        "rules\n\n## Task\n\nAdd \"subtract\"\nthen test"
    );
    let reply: serde_json::Value = serde_json::from_str(&input(
        HostAgentKind::Antigravity,
        &again(Some(SESSION)),
        "rules",
    ))
    .unwrap();
    assert_eq!(reply["message"]["content"], "And the docs");
}

#[test]
fn every_run_carries_the_reasoning_effort() {
    let mut codex = agent(HostAgentKind::Codex, None);
    codex.effort = Some("max".into());
    let reply = Turn::Again {
        session: Some(SESSION),
        message: "Fix the docs too",
        task: None,
        previous: None,
        images: &[],
    };
    for turn in [Turn::Fresh { task: "x" }, again(Some(SESSION)), reply] {
        let args = arguments(&codex, choice(&codex), &turn, "rules", "/w");
        let at = args.iter().position(|arg| arg == "-c").unwrap();
        assert_eq!(args[at + 1], "model_reasoning_effort=\"max\"");
        assert!(
            at < args.len() - 2,
            "an option, before the session and stdin"
        );
        assert_eq!(args.last().map(String::as_str), Some("-"));
    }
    let mut claude = agent(HostAgentKind::ClaudeCode, Some("opus"));
    claude.effort = Some("xhigh".into());
    for turn in [Turn::Fresh { task: "x" }, again(Some(SESSION))] {
        let args = arguments(&claude, choice(&claude), &turn, "rules", "/w");
        let at = args.iter().position(|arg| arg == "--effort").unwrap();
        assert_eq!(args[at + 1], "xhigh");
        assert_eq!(args[args.len() - 2], "--append-system-prompt");
    }
    assert!(
        !arguments(
            &agent(HostAgentKind::Codex, None),
            Choice::default(),
            &again(Some(SESSION)),
            "rules",
            "/w"
        )
        .contains(&"-c".to_owned()),
        "the agent's own default"
    );
}

#[test]
fn a_tasks_own_model_and_effort_win_and_claudes_default_is_no_model() {
    let codex = agent(HostAgentKind::Codex, Some("gpt-6.1-sol"));
    let picked = Choice {
        model: Some("gpt-6-luna"),
        effort: Some("low"),
    };
    for turn in [Turn::Fresh { task: "x" }, again(Some(SESSION))] {
        let args = arguments(&codex, picked, &turn, "rules", "/w");
        assert!(
            args.windows(2).any(|pair| pair == ["-m", "gpt-6-luna"]),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-c", "model_reasoning_effort=\"low\""])
        );
        assert!(!args.contains(&"gpt-6.1-sol".to_owned()));
    }
    let claude = agent(HostAgentKind::ClaudeCode, None);
    let default = Choice {
        model: Some("default"),
        effort: Some("high"),
    };
    let args = arguments(&claude, default, &Turn::Fresh { task: "x" }, "rules", "/w");
    assert!(!args.contains(&"--model".to_owned()), "{args:?}");
    assert!(args.windows(2).any(|pair| pair == ["--effort", "high"]));
}

#[test]
fn what_a_kind_takes_is_what_its_runs_are_given() {
    let chosen = Choice {
        model: Some("m-1"),
        effort: Some("high"),
    };
    for kind in [
        HostAgentKind::Codex,
        HostAgentKind::ClaudeCode,
        HostAgentKind::Gemini,
        HostAgentKind::Antigravity,
        HostAgentKind::Custom,
    ] {
        let turn = Turn::Fresh { task: "x" };
        let args = arguments(&agent(kind, None), chosen, &turn, "rules", "/w");
        let is_given = |named: &str| args.iter().any(|arg| arg.contains(named));
        assert_eq!(takes_model(kind), is_given("m-1"), "{kind:?} {args:?}");
        assert_eq!(takes_effort(kind), is_given("high"), "{kind:?} {args:?}");
    }
}

#[test]
fn custom_programs_get_only_the_users_arguments() {
    let custom = agent(HostAgentKind::Custom, None);
    assert_eq!(
        arguments(
            &custom,
            choice(&custom),
            &Turn::Fresh { task: "--rm -rf" },
            "rules",
            "/w"
        ),
        ["--quiet", "run"]
    );
}

#[test]
fn the_text_carries_the_instructions_unless_a_conversation_has_them() {
    let fresh = Turn::Fresh { task: "Fix it" };
    assert_eq!(input(HostAgentKind::ClaudeCode, &fresh, "rules"), "Fix it");
    assert_eq!(
        input(HostAgentKind::Codex, &fresh, "rules"),
        "rules\n\n## Task\n\nFix it"
    );
    assert_eq!(
        input(HostAgentKind::Gemini, &again(Some(SESSION)), "rules"),
        "And the docs"
    );
    let rerun = Turn::Again {
        session: None,
        message: "And the docs",
        task: Some("Fix it"),
        previous: Some("## What I did\nFixed it"),
        images: &[],
    };
    assert_eq!(
        input(HostAgentKind::Custom, &rerun, "rules"),
        "rules\n\n## Task\n\nFix it\n\n## What you reported last time\n\n## What I did\nFixed it\n\n## Follow-up\n\nAnd the docs"
    );
}

#[test]
fn codex_takes_a_message_s_images_when_it_resumes() {
    let codex = agent(HostAgentKind::Codex, None);
    let images = [
        "/w/.cm-attachments/m1-1.png".to_owned(),
        "/w/.cm-attachments/m1-2.png".to_owned(),
    ];
    let turn = Turn::Again {
        session: Some(SESSION),
        message: "Like this",
        task: None,
        previous: None,
        images: &images,
    };
    let args = arguments(&codex, choice(&codex), &turn, "rules", "/w");
    let at = args.iter().position(|arg| arg == "--image").unwrap();
    assert_eq!(
        args[at..],
        [
            "--image",
            "/w/.cm-attachments/m1-1.png",
            "--image",
            "/w/.cm-attachments/m1-2.png",
            SESSION,
            "-"
        ]
    );
}

#[test]
fn codex_takes_the_task_tools_ahead_of_its_positional_arguments() {
    let codex = agent(HostAgentKind::Codex, None);
    let tools = TaskTools {
        cm: "/Applications/Claude Manager.app/Contents/MacOS/cm",
        job: "t7k2a",
        token: "k0123456789ab",
    };
    let (resumed, _) = launch(
        &codex,
        choice(&codex),
        &again(Some(SESSION)),
        "rules",
        "/w",
        Files::default(),
        Some(tools),
    );
    let at = resumed.iter().position(|arg| arg == "-c").unwrap();
    assert_eq!(
        resumed[at..],
        [
            "-c",
            "mcp_servers.task.command='/Applications/Claude Manager.app/Contents/MacOS/cm'",
            "-c",
            "mcp_servers.task.args=['team-task','t7k2a','k0123456789ab']",
            SESSION,
            "-"
        ]
    );
    let quoted = TaskTools {
        cm: "/Users/o'neil/cm",
        ..tools
    };
    let (fresh, _) = launch(
        &codex,
        choice(&codex),
        &Turn::Fresh { task: "x" },
        "rules",
        "/w",
        Files::default(),
        Some(quoted),
    );
    assert!(
        !fresh.iter().any(|arg| arg == "-c"),
        "a path TOML cannot quote is left out"
    );
    let gemini = agent(HostAgentKind::Gemini, None);
    let (plain, _) = launch(
        &gemini,
        choice(&gemini),
        &Turn::Fresh { task: "x" },
        "rules",
        "/w",
        Files::default(),
        Some(tools),
    );
    assert!(
        !plain.iter().any(|arg| arg.contains("team-task")),
        "no MCP flag to give it"
    );
}

#[test]
fn a_value_is_never_an_option_nor_ends_its_string() {
    for said in [
        "gpt-5.5",
        "claude-opus-5-5[1m]",
        "openai/gpt-5@latest",
        "Gemini 3 Pro (High)",
        "9b",
    ] {
        assert_eq!(value(Some(said)), Some(said));
    }
    for said in [
        "",
        "-m",
        "--yolo",
        "_x",
        " high",
        "\u{2014}x",
        "a\nb",
        "a\"",
        "a\\",
    ] {
        assert_eq!(value(Some(said)), None, "{said:?}");
    }
    assert_eq!(value(None), None);
    let refused = Choice {
        model: Some("--dangerously-skip-permissions"),
        effort: Some("-high"),
    };
    for kind in [
        HostAgentKind::Codex,
        HostAgentKind::ClaudeCode,
        HostAgentKind::Gemini,
        HostAgentKind::Antigravity,
    ] {
        let agent = agent(kind, None);
        let turn = Turn::Fresh { task: "x" };
        assert_eq!(
            arguments(&agent, refused, &turn, "rules", "/w"),
            arguments(&agent, Choice::default(), &turn, "rules", "/w"),
        );
    }
}
