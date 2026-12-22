use std::collections::HashSet;
use std::path::Path;

use pretty_assertions::assert_eq;

use super::choice::{NONE, Setting};
use super::*;
use crate::mcp::command::{resolve_windows, windows_batch_line};
use crate::team::agents::kind_name;

/// Everything a shell or Command Prompt would act on, and line breaks.
const HOSTILE: &str = "Fix it; rm -rf ~ && echo $(whoami) `id` | tee x > y < z\n\
    \"quoted\" 'single' %PATH% !PATH! ^caret & more\n\t$HOME \\ end";

/// A model and an effort every CLI that takes one can be given.
const CHOSEN: Choice<'static> = Choice {
    model: Some("example/model-1"),
    effort: Some("low"),
};

const CHOICE_FILE: &str = "/tmp/cm-task-x1.yml";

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

/// Whatever the user set for themselves gives way to these in every run.
#[test]
fn a_run_sets_only_what_its_cli_needs_to_go_on_unasked() {
    let set: Vec<(&str, &[(&str, &str)])> = CLIS
        .iter()
        .filter(|cli| !cli.env.is_empty())
        .map(|cli| (cli.id, cli.env))
        .collect();
    let expected: &[(&str, &[(&str, &str)])] = &[
        ("cline", &[("CLINE_TRUST_WORKSPACE", "1")]),
        (
            "deepseek-harness",
            &[("DSH_PERMISSION_MODE", "danger-full-access")],
        ),
        ("goose", &[("GOOSE_MODE", "auto")]),
    ];
    assert_eq!(set, expected, "docs/security.md lists them");
    for cli in CLIS {
        let users = cli.env.iter().map(|(name, _)| (*name, "the user's"));
        let mut env: Vec<(String, String)> = users
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        cli.environment(&mut env, Path::new("/work"), Choice::default());
        env.retain(|(name, _)| name != "PWD");
        let env: Vec<(&str, &str)> = env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(env, cli.env, "{}", cli.id);
    }
}

/// A run of `cli` with `choice`; the settings it takes from a file are in [`CHOICE_FILE`].
fn launched(cli: &'static Cli, choice: Choice<'_>) -> (Vec<String>, String) {
    let files = Files {
        text: None,
        choice: Some(Path::new(CHOICE_FILE)),
    };
    cli.launch(choice, "Do it", files)
}

#[test]
fn each_cli_is_given_a_model_and_an_effort_in_its_own_way() {
    let patch = &["--patch", CHOICE_FILE][..];
    let expected: &[(&str, &[&str])] = &[
        ("amp", &["--model", "example/model-1", "--effort", "low"]),
        ("cline", &["--thinking", "low"]),
        (
            "codebuddy",
            &["--model", "example/model-1", "--effort", "low"],
        ),
        (
            "crush",
            &["--model", "example/model-1", "--reasoning-effort", "low"],
        ),
        ("deepseek-harness", patch),
        (
            "droid",
            &["--model", "example/model-1", "--reasoning-effort", "low"],
        ),
        (
            "copilot",
            &["--model", "example/model-1", "--reasoning-effort", "low"],
        ),
        ("goose", &["--model", "example/model-1"]),
        (
            "hermes",
            &["--model", "example/model-1", "--reasoning", "low"],
        ),
        ("kilo", &["--model", "example/model-1", "--variant", "low"]),
        ("kimi", &["--model", "example/model-1"]),
        ("kiro", &["--model", "example/model-1", "--effort", "low"]),
        ("vibe", &["--model", "example/model-1", "--thinking", "low"]),
        (
            "opencode",
            &["--model", "example/model-1#low", "--archived"],
        ),
        ("pi", &["--model", "example/model-1", "--thinking", "low"]),
        (
            "qoder",
            &["--model", "example/model-1", "--reasoning-effort", "low"],
        ),
        ("qwen", &["--model", "example/model-1"]),
    ];
    let taking: Vec<&str> = CLIS
        .iter()
        .filter(|cli| cli.choices != NONE)
        .map(|cli| cli.id)
        .collect();
    let named: Vec<&str> = expected.iter().map(|(id, _)| *id).collect();
    assert_eq!(taking, named, "every CLI that takes a choice is below");
    for (id, options) in expected {
        let cli = find(id).unwrap();
        let variables = match *id {
            "crush" => vec![("CRUSH_CLIENT_SERVER", "0")],
            "goose" => vec![("GOOSE_THINKING_EFFORT", "low")],
            "kimi" => vec![("KIMI_MODEL_THINKING_EFFORT", "low")],
            _ => Vec::new(),
        };
        let (args, _) = launched(cli, CHOSEN);
        let (plain, _) = launched(cli, Choice::default());
        let subcommand = cli.run.iter().take_while(|arg| !arg.starts_with('-'));
        let at = subcommand.count();
        assert_eq!(args[..at], plain[..at], "{id}");
        assert_eq!(args[at..at + options.len()], **options, "{id}");
        assert_eq!(args[at + options.len()..], plain[at..], "{id}");
        assert_eq!(cli.variables(CHOSEN), variables, "{id}");
        let has_patch = cli.patch(CHOSEN).is_some();
        assert_eq!(has_patch, *options == patch, "{id}");
        let mut env = Vec::new();
        cli.environment(&mut env, Path::new("/work"), CHOSEN);
        for &(name, value) in cli.env.iter().chain(&variables) {
            let set = env.iter().find(|(set, _)| set == name);
            assert_eq!(set.map(|(_, set)| set.as_str()), Some(value), "{id}");
        }
    }
}

/// Crush's server, where a user has it on, keeps the model it is asked for as the project's.
#[test]
fn crush_keeps_off_its_server_only_for_a_run_with_a_model() {
    let crush = find("crush").unwrap();
    let of = |model, effort| crush.variables(Choice { model, effort });
    let off = [("CRUSH_CLIENT_SERVER", "0")];
    assert_eq!(of(CHOSEN.model, None), off);
    assert_eq!(of(CHOSEN.model, CHOSEN.effort), off);
    for (model, effort) in [(None, None), (None, CHOSEN.effort), (Some("--yolo"), None)] {
        assert!(of(model, effort).is_empty(), "{model:?} {effort:?}");
    }
}

#[test]
fn nothing_but_a_value_is_ever_passed_on() {
    let long = "x".repeat(129);
    for cli in CLIS {
        let plain = launched(cli, Choice::default());
        for bad in [
            "",
            "-",
            "-m",
            "--yolo",
            "two words",
            "a\nb",
            "a\0b",
            "a;b",
            "$(id)",
            "a|b",
            "%PATH%",
            "a\"b",
            long.as_str(),
        ] {
            let choice = Choice {
                model: Some(bad),
                effort: Some(bad),
            };
            assert_eq!(launched(cli, choice), plain, "{}: {bad:?}", cli.id);
            assert!(cli.variables(choice).is_empty(), "{}: {bad:?}", cli.id);
            assert_eq!(cli.patch(choice), None, "{}: {bad:?}", cli.id);
        }
        assert!(cli.patch(Choice::default()).is_none(), "{}", cli.id);
    }
}

#[test]
fn an_effort_goes_without_a_model_only_where_the_cli_takes_it_so() {
    for cli in CLIS {
        let Some(effort) = &cli.choices.effort else {
            assert!(cli.checked_effort("low").is_err(), "{}", cli.id);
            continue;
        };
        for level in effort.levels {
            assert!(cm_proto::is_effort_word(level), "{} {level}", cli.id);
            assert_eq!(cli.checked_effort(level).as_deref(), Ok(*level));
        }
        for refused in ["auto", "ultracode", "-low", "Low", "very high"] {
            assert!(cli.checked_effort(refused).is_err(), "{} {refused}", cli.id);
        }
        let is_with_model = matches!(effort.setting, Setting::Suffix(_) | Setting::Patch(_));
        assert!(!is_with_model || effort.needs_model, "{}", cli.id);
        let alone = Choice {
            model: None,
            effort: CHOSEN.effort,
        };
        let is_taken = launched(cli, alone) != launched(cli, Choice::default())
            || !cli.variables(alone).is_empty();
        assert_eq!(is_taken, !cli.needs_model_for_effort(), "{}", cli.id);
        assert_eq!(cli.patch(alone), None, "{}", cli.id);
        let level = effort.levels[0];
        assert!(cli.checked_effort_with(level, true).is_ok(), "{}", cli.id);
        let without = cli.checked_effort_with(level, false);
        assert_eq!(without.is_ok(), is_taken, "{}", cli.id);
    }
    let needing = CLIS.iter().filter(|cli| cli.needs_model_for_effort());
    let needing: Vec<&str> = needing.map(|cli| cli.id).collect();
    assert_eq!(needing, ["amp", "deepseek-harness", "opencode"]);
}

#[test]
fn what_a_cli_does_not_take_is_refused_with_what_it_does() {
    let refused = |cli: &str, model: &str| find(cli).unwrap().checked_model(model).unwrap_err();
    assert!(refused("cursor", "gpt-6").contains("Cursor CLI takes no model"));
    let with_effort = refused("opencode", "openai/gpt-6#high");
    assert!(
        with_effort.contains("only letters, digits"),
        "{with_effort}"
    );
    assert!(
        with_effort.contains("effort is named apart"),
        "{with_effort}"
    );
    let no_effort = refused("qwen", "gpt 6");
    assert!(!no_effort.contains("effort"), "{no_effort}");
}

#[test]
fn a_cli_is_seen_with_what_it_takes() {
    let seen = |id: &str| find(id).unwrap().view();
    let opencode = seen("opencode");
    assert!(opencode.takes_model && opencode.lists_models && opencode.effort_needs_model);
    assert_eq!(opencode.efforts.first().map(String::as_str), Some("none"));
    let cline = seen("cline");
    assert!(!cline.takes_model && !cline.lists_models && !cline.effort_needs_model);
    assert_eq!(cline.efforts.len(), 5);
    let qwen = seen("qwen");
    assert!(qwen.takes_model && !qwen.lists_models && qwen.efforts.is_empty());
}

#[test]
fn a_version_that_takes_a_choice_otherwise_is_told_apart() {
    let opencode = find("opencode").unwrap();
    let variant = [
        "run",
        "--model",
        "example/model-1",
        "--variant",
        "low",
        "--auto",
    ];
    let reference = ["run", "--model", "example/model-1#low", "--auto"];
    let newest = [
        "run",
        "--model",
        "example/model-1#low",
        "--archived",
        "--auto",
    ];
    let expected: &[(&str, &[&str])] = &[
        ("1.1.0", &variant),
        ("opencode 1.19.6", &variant),
        ("2.0.0", &reference),
        ("v2.4.4", &reference),
        ("2.4.5", &newest),
        ("3.0.0-beta.2", &newest),
        ("0.0.0-dev-202612220101", &newest),
        ("local", &newest),
        ("", &newest),
    ];
    for &(said, args) in expected {
        let (of_version, _) = launched(opencode.as_of(said), CHOSEN);
        assert_eq!(of_version, args, "{said:?}");
    }
    for cli in CLIS {
        let before = cli.older.iter().map(|older| {
            assert_eq!(
                (older.cli.id, older.cli.run, older.cli.task),
                (cli.id, cli.run, cli.task)
            );
            Version::parse(older.before).expect(older.before)
        });
        let before: Vec<Version> = before.collect();
        assert!(before.is_sorted_by(|one, next| one < next), "{}", cli.id);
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
        let (args, stdin) = cli.launch(Choice::default(), HOSTILE, Files::default());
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
        let files = Files {
            text: Some(file),
            choice: Some(Path::new(r"C:\Users\me\AppData\Local\Temp\cm-task-x1.yml")),
        };
        let (args, stdin) = cli.launch(CHOSEN, HOSTILE, files);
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
        for option in cli.options(CHOSEN, files.choice) {
            assert!(line.contains(&option), "{}: {option} in {line}", cli.id);
        }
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
        choices: NONE,
        older: &[],
    };
    assert_eq!(
        argument.launch(Choice::default(), "a\0b", Files::default()),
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
