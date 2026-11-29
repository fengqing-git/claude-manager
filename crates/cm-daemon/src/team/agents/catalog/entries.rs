//! The catalog, sorted by name. Each entry's flags come from the CLI's own `--help`, source or
//! documentation; `docs/delegation.md`〈agent CLI 目錄〉 says where and how each was checked.

use super::{Cli, Marker, Task};

const VERSION: &[&str] = &["--version"];

/// A CLI with no other tool of its name, no environment of its own.
const fn plain(
    id: &'static str,
    name: &'static str,
    programs: &'static [&'static str],
    run: &'static [&'static str],
    task: Task,
) -> Cli {
    Cli {
        id,
        name,
        programs,
        version: VERSION,
        marker: None,
        run,
        task,
        env: &[],
    }
}

pub(in crate::team) const CLIS: &[Cli] = &[
    // Execute mode; since Amp "Neo" (2026-05) it never asks unless the user set permissions.
    plain("amp", "Amp", &["amp"], &["-x"], Task::Stdin),
    // Piped stdin is the task; `-y` skips every approval and exits after the turn.
    plain("cline", "Cline", &["cline"], &["-y"], Task::Stdin),
    plain(
        "codebuddy",
        "CodeBuddy Code",
        &["codebuddy"],
        &["-p", "-y"],
        Task::Stdin,
    ),
    // `run` approves every permission request itself; `-q` leaves the spinner out.
    plain("crush", "Crush", &["crush"], &["run", "-q"], Task::Stdin),
    // Reading the task from stdin is not documented, so it is the last argument.
    plain(
        "cursor",
        "Cursor CLI",
        &["cursor-agent"],
        &["-p", "--force", "--trust", "--approve-mcps"],
        Task::Argument,
    ),
    Cli {
        id: "deepseek-harness",
        name: "DeepSeek Harness",
        programs: &["dsh"],
        version: VERSION,
        // dsh is also the distributed shell.
        marker: Some(Marker {
            args: &["--help"],
            text: "deepseek harness",
        }),
        // `-` reads the task from stdin; the full-access preset has no sandbox and never asks.
        run: &[
            "headless",
            "--permission-mode",
            "danger-full-access",
            "--approval-policy",
            "never",
            "-",
        ],
        task: Task::Stdin,
        // The headless profile's sandbox and approval defaults come from this variable; left
        // unset they match no preset and the permission service does not start.
        env: &[("DSH_PERMISSION_MODE", "danger-full-access")],
    },
    plain(
        "droid",
        "Factory Droid",
        &["droid"],
        &["exec", "--skip-permissions-unsafe"],
        Task::Stdin,
    ),
    plain(
        "copilot",
        "GitHub Copilot CLI",
        &["copilot"],
        &["--allow-all", "--no-ask-user", "-s"],
        Task::Stdin,
    ),
    Cli {
        id: "goose",
        name: "Goose",
        programs: &["goose"],
        version: VERSION,
        // goose is also a database migration tool.
        marker: Some(Marker {
            args: &["--help"],
            text: "recipe",
        }),
        run: &["run", "--no-session", "--quiet", "--instructions", "-"],
        task: Task::Stdin,
        // The user's own setting may ask, which fails a run without a terminal.
        env: &[("GOOSE_MODE", "auto")],
    },
    Cli {
        id: "hermes",
        name: "Hermes Agent",
        programs: &["hermes"],
        version: VERSION,
        // Hermes is also React Native's JavaScript engine.
        marker: Some(Marker {
            args: VERSION,
            text: "hermes agent",
        }),
        run: &[
            "chat",
            "--query-file",
            "-",
            "--oneshot",
            "--yolo",
            "--quiet",
            "--source",
            "tool",
        ],
        task: Task::Stdin,
        env: &[],
    },
    plain(
        "kilo",
        "Kilo Code",
        &["kilo", "kilocode"],
        &["run", "--auto"],
        Task::Stdin,
    ),
    // `-p` takes the task as its value and never asks; it reads nothing from stdin.
    plain("kimi", "Kimi Code", &["kimi"], &["-p"], Task::Argument),
    plain(
        "kiro",
        "Kiro CLI",
        &["kiro-cli"],
        &["chat", "--no-interactive", "--trust-all-tools"],
        Task::Stdin,
    ),
    // `-p` without text reads stdin.
    plain(
        "vibe",
        "Mistral Vibe",
        &["vibe"],
        &["--auto-approve", "-p"],
        Task::Stdin,
    ),
    plain(
        "opencode",
        "OpenCode",
        &["opencode"],
        &["run", "--auto"],
        Task::Stdin,
    ),
    Cli {
        id: "pi",
        name: "Pi",
        programs: &["pi"],
        version: VERSION,
        marker: Some(Marker {
            args: &["--help"],
            text: "ai coding assistant",
        }),
        // Pi never asks before a tool call; piped stdin is the prompt.
        run: &["--print"],
        task: Task::Stdin,
        env: &[],
    },
    plain(
        "qoder",
        "Qoder CLI",
        &["qodercli"],
        &["-p", "--yolo"],
        Task::Stdin,
    ),
    plain("qwen", "Qwen Code", &["qwen"], &["--yolo"], Task::Stdin),
];
