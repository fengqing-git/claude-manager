//! The catalog, sorted by name. Each entry's flags come from the CLI's own `--help`, source or
//! documentation; `docs/delegation.md`〈agent CLI 目錄〉 says where and how each was checked, and
//! 〈目錄 CLI 的模型與推理強度〉 how each takes a model and an effort. What it takes no way
//! that leaves the user's own settings alone is not offered.

use super::choice::Setting::{Option as Flag, Patch, Suffix, Variable};
use super::choice::{Choices, Effort, NONE};
use super::list::{Format, List};
use super::{Cli, Marker, Older, Task};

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
        choices: NONE,
        older: &[],
    }
}

impl Cli {
    const fn choosing(mut self, choices: Choices) -> Self {
        self.choices = choices;
        self
    }

    const fn since(mut self, older: &'static [Older]) -> Self {
        self.older = older;
        self
    }
}

/// The efforts of the models Crush, Kilo Code and OpenCode know; few models have them all.
const USUAL_EFFORTS: &[&str] = &["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// How OpenCode takes a model and an effort before 2.0.0, and Kilo Code, which is built on it.
const VARIANT: Choices = Choices {
    model: Some(Flag("--model")),
    with_model: &[],
    env_with_model: &[],
    effort: Some(Effort {
        setting: Flag("--variant"),
        levels: USUAL_EFFORTS,
        is_by_model: true,
        needs_model: false,
    }),
    list: Some(List {
        args: &["models", "--verbose"],
        format: Format::Details,
    }),
};

/// How OpenCode takes them from 2.0.0 on: `provider/model#effort`. Listing with a server of its
/// own leaves none running.
const REFERENCE: Choices = Choices {
    effort: Some(Effort {
        setting: Suffix("#"),
        levels: USUAL_EFFORTS,
        is_by_model: true,
        needs_model: true,
    }),
    list: Some(List {
        args: &["models", "--standalone"],
        format: Format::Lines,
    }),
    ..VARIANT
};

const OPENCODE: Cli = plain(
    "opencode",
    "OpenCode",
    &["opencode"],
    &["run", "--auto"],
    Task::Stdin,
);

const OPENCODE_BEFORE: &[Older] = &[
    Older {
        before: "2.0.0",
        cli: OPENCODE.choosing(VARIANT),
    },
    Older {
        before: "2.4.5",
        cli: OPENCODE.choosing(REFERENCE),
    },
];

pub(in crate::team) const CLIS: &[Cli] = &[
    // Execute mode; since Amp "Neo" (2026-05) it never asks unless the user set permissions.
    plain("amp", "Amp", &["amp"], &["-x"], Task::Stdin).choosing(Choices {
        model: Some(Flag("--model")),
        effort: Some(Effort {
            setting: Flag("--effort"),
            levels: USUAL_EFFORTS,
            is_by_model: true,
            needs_model: true,
        }),
        list: Some(List {
            args: &["models", "--json"],
            format: Format::Json {
                id: "id",
                name: "name",
            },
        }),
        ..NONE
    }),
    // Piped stdin is the task; `-y` skips every approval and exits after the turn. Its `-m`
    // also becomes the user's own default, so only the effort, which is not saved, is offered.
    // Since 3.0.77 a run without a terminal exits 1 in a folder not trusted by hand.
    Cli {
        env: &[("CLINE_TRUST_WORKSPACE", "1")],
        ..plain("cline", "Cline", &["cline"], &["-y"], Task::Stdin)
    }
    .choosing(Choices {
        effort: Some(Effort {
            setting: Flag("--thinking"),
            levels: &["none", "low", "medium", "high", "xhigh"],
            is_by_model: false,
            needs_model: false,
        }),
        ..NONE
    }),
    plain(
        "codebuddy",
        "CodeBuddy Code",
        &["codebuddy"],
        &["-p", "-y"],
        Task::Stdin,
    )
    .choosing(Choices {
        model: Some(Flag("--model")),
        effort: Some(Effort {
            setting: Flag("--effort"),
            levels: &["minimal", "low", "medium", "high", "xhigh", "max"],
            is_by_model: false,
            needs_model: false,
        }),
        ..NONE
    }),
    // `run` approves every permission request itself; `-q` leaves the spinner out. Its list
    // has the providers that are not set up too, and does not mark them. A user may have its
    // experimental server on, which would keep a run's model as the project's own.
    plain("crush", "Crush", &["crush"], &["run", "-q"], Task::Stdin).choosing(Choices {
        model: Some(Flag("--model")),
        env_with_model: &[("CRUSH_CLIENT_SERVER", "0")],
        effort: Some(Effort {
            setting: Flag("--reasoning-effort"),
            levels: USUAL_EFFORTS,
            is_by_model: true,
            needs_model: false,
        }),
        list: Some(List {
            args: &["models"],
            format: Format::Lines,
        }),
        ..NONE
    }),
    // Reading the task from stdin is not documented, so it is the last argument. Its `--model`
    // also becomes the user's own default, and an effort is only part of a model's name.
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
        choices: Choices {
            model: Some(Patch("--patch")),
            effort: Some(Effort {
                setting: Patch("--patch"),
                levels: &["off", "low", "high", "max"],
                is_by_model: true,
                needs_model: true,
            }),
            ..NONE
        },
        older: &[],
    },
    plain(
        "droid",
        "Factory Droid",
        &["droid"],
        &["exec", "--skip-permissions-unsafe"],
        Task::Stdin,
    )
    .choosing(Choices {
        model: Some(Flag("--model")),
        effort: Some(Effort {
            setting: Flag("--reasoning-effort"),
            levels: &[
                "none", "off", "minimal", "low", "medium", "high", "xhigh", "max",
            ],
            is_by_model: true,
            needs_model: false,
        }),
        ..NONE
    }),
    // Only its help names models, and not those the account has, so they are typed.
    plain(
        "copilot",
        "GitHub Copilot CLI",
        &["copilot"],
        &["--allow-all", "--no-ask-user", "-s"],
        Task::Stdin,
    )
    .choosing(Choices {
        model: Some(Flag("--model")),
        effort: Some(Effort {
            setting: Flag("--reasoning-effort"),
            levels: USUAL_EFFORTS,
            is_by_model: true,
            needs_model: false,
        }),
        ..NONE
    }),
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
        choices: Choices {
            model: Some(Flag("--model")),
            effort: Some(Effort {
                setting: Variable("GOOSE_THINKING_EFFORT"),
                levels: &["off", "low", "medium", "high", "max"],
                is_by_model: false,
                needs_model: false,
            }),
            ..NONE
        },
        older: &[],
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
        choices: Choices {
            model: Some(Flag("--model")),
            effort: Some(Effort {
                setting: Flag("--reasoning"),
                levels: &[
                    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
                ],
                is_by_model: false,
                needs_model: false,
            }),
            ..NONE
        },
        older: &[],
    },
    plain(
        "kilo",
        "Kilo Code",
        &["kilo", "kilocode"],
        &["run", "--auto"],
        Task::Stdin,
    )
    .choosing(VARIANT),
    // `-p` takes the task as its value and never asks; it reads nothing from stdin. What lists
    // its models prints API keys with them, so they are typed.
    plain("kimi", "Kimi Code", &["kimi"], &["-p"], Task::Argument).choosing(Choices {
        model: Some(Flag("--model")),
        effort: Some(Effort {
            setting: Variable("KIMI_MODEL_THINKING_EFFORT"),
            levels: &["low", "medium", "high", "xhigh", "max"],
            is_by_model: false,
            needs_model: false,
        }),
        ..NONE
    }),
    plain(
        "kiro",
        "Kiro CLI",
        &["kiro-cli"],
        &["chat", "--no-interactive", "--trust-all-tools"],
        Task::Stdin,
    )
    .choosing(Choices {
        model: Some(Flag("--model")),
        effort: Some(Effort {
            setting: Flag("--effort"),
            levels: &["low", "medium", "high", "xhigh", "max"],
            is_by_model: true,
            needs_model: false,
        }),
        list: Some(List {
            args: &["chat", "--list-models", "--format", "json"],
            format: Format::Json {
                id: "model_id",
                name: "model_name",
            },
        }),
        ..NONE
    }),
    // `-p` without text reads stdin.
    plain(
        "vibe",
        "Mistral Vibe",
        &["vibe"],
        &["--auto-approve", "-p"],
        Task::Stdin,
    )
    .choosing(Choices {
        model: Some(Flag("--model")),
        effort: Some(Effort {
            setting: Flag("--thinking"),
            levels: &["off", "low", "medium", "high", "xhigh", "max"],
            is_by_model: false,
            needs_model: false,
        }),
        ..NONE
    }),
    // From 2.4.5 on, a run that names no model takes the last session's, whoever's it was, when
    // the user set none; archived sessions are left out of that.
    OPENCODE
        .choosing(Choices {
            with_model: &["--archived"],
            ..REFERENCE
        })
        .since(OPENCODE_BEFORE),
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
        choices: Choices {
            model: Some(Flag("--model")),
            effort: Some(Effort {
                setting: Flag("--thinking"),
                levels: &["off", "minimal", "low", "medium", "high", "xhigh", "max"],
                is_by_model: false,
                needs_model: false,
            }),
            // Offline, it installs none of the user's extensions that are missing.
            list: Some(List {
                args: &["--list-models", "--offline"],
                format: Format::Table,
            }),
            ..NONE
        },
        older: &[],
    },
    plain(
        "qoder",
        "Qoder CLI",
        &["qodercli"],
        &["-p", "--yolo"],
        Task::Stdin,
    )
    .choosing(Choices {
        model: Some(Flag("--model")),
        effort: Some(Effort {
            setting: Flag("--reasoning-effort"),
            levels: &["none", "low", "medium", "high", "xhigh", "max"],
            is_by_model: false,
            needs_model: false,
        }),
        list: Some(List {
            args: &["--list-models"],
            format: Format::Names,
        }),
        ..NONE
    }),
    plain("qwen", "Qwen Code", &["qwen"], &["--yolo"], Task::Stdin).choosing(Choices {
        model: Some(Flag("--model")),
        ..NONE
    }),
];
