use std::collections::HashSet;
use std::path::Path;

use super::*;
use crate::mcp::command::{resolve_windows, windows_batch_line};
use crate::team::agents::kind_name;

/// Everything a shell or Command Prompt would act on, and line breaks.
const HOSTILE: &str = "Fix it; rm -rf ~ && echo $(whoami) `id` | tee x > y < z\n\
    \"quoted\" 'single' %PATH% !PATH! ^caret & more\n\t$HOME \\ end";

/// What each CLI is started with for one run, besides the task: the unattended flags.
const EXPECTED: &[(&str, &[&str], Task)] = &[
    ("amp", &["-x"], Task::Stdin),
    ("cline", &["-y"], Task::Stdin),
    ("codebuddy", &["-p", "-y"], Task::Stdin),
    ("crush", &["run", "-q"], Task::Stdin),
    (
        "cursor",
        &["-p", "--force", "--trust", "--approve-mcps"],
        Task::Argument,
    ),
    (
        "deepseek-harness",
        &[
            "headless",
            "--permission-mode",
            "danger-full-access",
            "--approval-policy",
            "never",
            "-",
        ],
        Task::Stdin,
    ),
    ("droid", &["exec", "--skip-permissions-unsafe"], Task::Stdin),
    (
        "copilot",
        &["--allow-all", "--no-ask-user", "-s"],
        Task::Stdin,
    ),
    (
        "goose",
        &["run", "--no-session", "--quiet", "--instructions", "-"],
        Task::Stdin,
    ),
    (
        "hermes",
        &[
            "chat",
            "--query-file",
            "-",
            "--oneshot",
            "--yolo",
            "--quiet",
            "--source",
            "tool",
        ],
        Task::Stdin,
    ),
    ("kilo", &["run", "--auto"], Task::Stdin),
    ("kimi", &["-p"], Task::Argument),
    (
        "kiro",
        &["chat", "--no-interactive", "--trust-all-tools"],
        Task::Stdin,
    ),
    ("vibe", &["--auto-approve", "-p"], Task::Stdin),
    ("opencode", &["run", "--auto"], Task::Stdin),
    ("pi", &["--print"], Task::Stdin),
    ("qoder", &["-p", "--yolo"], Task::Stdin),
    ("qwen", &["--yolo"], Task::Stdin),
];

#[test]
fn every_entry_starts_with_its_unattended_flags() {
    let ids: Vec<&str> = CLIS.iter().map(|cli| cli.id).collect();
    let expected: Vec<&str> = EXPECTED.iter().map(|(id, _, _)| *id).collect();
    assert_eq!(ids, expected, "every entry has its command line below");
    for (id, run, task) in EXPECTED {
        let cli = find(id).unwrap();
        assert_eq!((cli.run, cli.task), (*run, *task), "{id}");
    }
}

#[test]
fn ids_and_names_are_unique_and_never_a_kind() {
    let kinds: HashSet<&str> = [
        cm_proto::HostAgentKind::Codex,
        cm_proto::HostAgentKind::ClaudeCode,
        cm_proto::HostAgentKind::Gemini,
        cm_proto::HostAgentKind::Antigravity,
        cm_proto::HostAgentKind::Custom,
        cm_proto::HostAgentKind::Cli,
    ]
    .into_iter()
    .map(kind_name)
    .collect();
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for cli in CLIS {
        assert!(
            !cli.id.is_empty()
                && cli
                    .id
                    .chars()
                    .all(|character| character.is_ascii_lowercase()
                        || character.is_ascii_digit()
                        || character == '-'),
            "{}",
            cli.id
        );
        assert!(!kinds.contains(cli.id), "{} is a kind", cli.id);
        assert!(ids.insert(cli.id), "{} twice", cli.id);
        assert!(
            !cli.name.trim().is_empty() && names.insert(cli.name.to_ascii_lowercase()),
            "{}",
            cli.name
        );
        assert!(
            !cli.programs.is_empty() && !cli.version.is_empty(),
            "{}",
            cli.id
        );
        for program in cli.programs {
            assert!(
                !program.is_empty()
                    && !program.contains(['/', '\\', '.', ' '])
                    && program.is_ascii(),
                "{program}: a bare name, Windows adds its extension"
            );
        }
        assert!(
            cli.run.iter().chain(cli.version).all(|arg| !arg.is_empty()),
            "{}",
            cli.id
        );
    }
    let sorted: Vec<String> = CLIS.iter().map(|cli| cli.name.to_lowercase()).collect();
    let mut by_name = sorted.clone();
    by_name.sort();
    assert_eq!(sorted, by_name, "sorted by name");
    assert_eq!(views().len(), CLIS.len());
    assert_eq!(find("no-such-cli"), None);
}

#[test]
fn the_task_reaches_each_cli_untouched_and_never_as_a_flag_or_a_command() {
    for cli in CLIS {
        let (args, stdin) = cli.launch(HOSTILE, None);
        match cli.task {
            Task::Stdin => {
                assert_eq!(stdin, HOSTILE, "{}", cli.id);
                assert_eq!(
                    args, cli.run,
                    "{}: nothing of the task is an argument",
                    cli.id
                );
            }
            Task::Argument => {
                assert!(stdin.is_empty(), "{}", cli.id);
                assert_eq!(&args[..cli.run.len()], cli.run, "{}", cli.id);
                assert_eq!(args[cli.run.len()..], [HOSTILE], "{}: one argument", cli.id);
            }
        }
    }
}

#[test]
fn on_windows_the_command_line_holds_only_the_flags_and_a_file_name() {
    let file = Path::new(r"C:\Users\me\AppData\Local\Claude Manager\t7k2-task-x1.md");
    for cli in CLIS {
        let (args, stdin) = cli.launch(HOSTILE, Some(file));
        if cli.task == Task::Argument {
            assert!(stdin.is_empty(), "{}", cli.id);
            let pointer = args.last().unwrap();
            assert!(pointer.contains(&file.display().to_string()), "{pointer}");
            assert!(!pointer.contains('\n') && !pointer.contains("rm -rf"));
        } else {
            assert_eq!(stdin, HOSTILE, "{}", cli.id);
        }
        // An npm launcher (`.cmd`) runs through Command Prompt: the line must build, and
        // every argument stays inside quotes there.
        let line = windows_batch_line(r"C:\Users\me\AppData\Roaming\npm\agent.cmd", &args)
            .unwrap_or_else(|why| panic!("{}: {why}", cli.id));
        assert!(!line.contains("rm -rf"), "{}", cli.id);
    }
}

#[test]
fn a_task_without_room_on_the_command_line_has_no_nul_either() {
    let argument = Cli {
        id: "example",
        name: "Example",
        programs: &["example"],
        version: &["--version"],
        marker: None,
        run: &["-p"],
        task: Task::Argument,
        env: &[],
    };
    assert_eq!(
        argument.launch("a\0b", None),
        (vec!["-p".into(), "ab".into()], String::new())
    );
    assert_eq!(argument.is_written(), cfg!(windows));
}

#[test]
fn windows_finds_each_cli_by_its_npm_launcher_or_its_program() {
    let npm = r"C:\Users\me\AppData\Roaming\npm";
    let path = format!(r"C:\Windows\System32;{npm}\");
    let pathext = Some(".COM;.EXE;.BAT;.CMD;.VBS;.JS");
    for cli in CLIS {
        for program in cli.programs {
            for extension in [".cmd", ".exe"] {
                let file = format!(r"{npm}\{program}{extension}");
                let found =
                    resolve_windows(program, r"C:\work", Some(&path), pathext, |candidate| {
                        candidate == file
                    });
                assert_eq!(found.as_deref(), Some(file.as_str()), "{}", cli.id);
            }
            let script = format!(r"{npm}\{program}.ps1");
            assert_eq!(
                resolve_windows(program, r"C:\work", Some(&path), pathext, |candidate| {
                    candidate == script
                }),
                None,
                "{}: a PowerShell script needs a shell",
                cli.id
            );
        }
    }
}

#[test]
fn shared_program_names_must_say_which_tool_they_are() {
    let goose = find("goose").unwrap();
    assert!(goose.is_marked("Commands:\n  recipe   Recipe utilities"));
    assert!(!goose.is_marked("Usage: goose [OPTIONS] DRIVER DBSTRING COMMAND"));
    let hermes = find("hermes").unwrap();
    assert!(hermes.is_marked("Hermes Agent v0.22.2 (2026.9.24) · stable"));
    assert!(!hermes.is_marked("Hermes JavaScript compiler"));
    assert!(find("opencode").unwrap().is_marked("anything"), "no marker");
}
