//! `cm shell`, `cm claude`, and the `claudeN` shortcuts.

use std::io::IsTerminal;
#[cfg(unix)]
use std::os::fd::AsFd;

use cm_client::Session;
use cm_model::Slot;
use cm_proto::{ApiError, AttachParams, ErrorCode, Program, TerminalEnv, TtyRequest};

use super::sharing;
use crate::app::{App, Failure, MANAGER_ERROR};
use crate::clipboard;
use crate::output::{home_relative, print_error, print_hint, quoted};
use crate::relay;
use crate::terminal::{ScratchLines, renderer};

const DEFAULT_TERM: &str = "xterm-256color";

pub(crate) async fn shell(
    app: &mut App,
    account: &str,
    argv: Option<Vec<String>>,
    tty: Option<bool>,
) -> Result<i32, Failure> {
    run(app, account, Program::Shell { argv }, tty).await
}

pub(crate) async fn claude(
    app: &mut App,
    account: &str,
    args: Vec<String>,
    tty: Option<bool>,
) -> Result<i32, Failure> {
    run(app, account, Program::Claude { args }, tty).await
}

/// `claude2 <args…>` behaves exactly like `cm claude 2 <args…>`.
pub(crate) async fn run_claude_shortcut(
    app: &mut App,
    slot: Slot,
    args: Vec<String>,
) -> Result<i32, Failure> {
    run(app, &slot.command(), Program::Claude { args }, None).await
}

async fn run(
    app: &mut App,
    account: &str,
    program: Program,
    tty: Option<bool>,
) -> Result<i32, Failure> {
    let is_interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let use_tty = tty.unwrap_or(is_interactive);
    let paste_images = cfg!(any(target_os = "macos", windows))
        && is_interactive
        && use_tty
        && matches!(&program, Program::Claude { .. });
    let cwd = std::env::current_dir()
        .map_err(|error| Failure::Api(ApiError::invalid_request(error.to_string())))?;
    // Connecting first starts the daemon early and settles the language for messages.
    app.client().await?;
    let params = AttachParams {
        instance: account.to_owned(),
        program,
        cwd: cwd.to_string_lossy().into_owned(),
        tty: use_tty.then(terminal_request),
        env: terminal_env(use_tty).await,
        origin: origin(),
        // Copies in Linux go to this computer's clipboard instead of the terminal.
        clipboard: use_tty && clipboard::is_available(),
        sub_session: false,
    };
    let session = open(app, params).await?;
    app.use_language(session.welcome().language);
    relay::run(app.texts(), session, account, use_tty, paste_images).await
}

/// Opens the session; when the folder is not shared, offers to share it (in a terminal) or
/// explains how to. Questions answered on the way are taken off the screen once it opens.
async fn open(app: &mut App, params: AttachParams) -> Result<Session, Failure> {
    let can_ask = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let mut has_shared = false;
    let mut scratch = ScratchLines::default();
    loop {
        let error = match cm_client::attach(app.options(), params.clone()).await {
            Ok(session) => {
                scratch.clear();
                return Ok(session);
            }
            Err(error) if error.code == ErrorCode::FolderNotShared && !has_shared => error,
            Err(error) => return Err(error.into()),
        };
        let texts = app.texts();
        let Some(path) = error.param("suggestion").map(str::to_owned) else {
            // Neither this folder nor its repository may be shared at all.
            let path = error.param("path").unwrap_or(&params.cwd);
            let forbidden =
                ApiError::new(ErrorCode::FolderForbidden, "the folder cannot be shared")
                    .with_param("path", path);
            return Err(forbidden.into());
        };
        let command = error
            .param("account")
            .unwrap_or(&params.instance)
            .to_owned();
        if !can_ask {
            let manager = app.manager_command().await;
            print_error(texts, &error);
            print_hint(&texts.format(
                "share.hint",
                &[
                    ("manager", &manager),
                    ("path", &quoted(&path)),
                    ("command", &command),
                ],
            ));
            return Err(Failure::Exit(MANAGER_ERROR));
        }
        let question = texts.format(
            "share.prompt",
            &[("path", &home_relative(&path)), ("command", &command)],
        );
        let accepted = scratch
            .confirm(&question, true)
            .map_err(|error| Failure::Message(error.to_string()))?;
        if !accepted {
            return Err(Failure::Exit(MANAGER_ERROR));
        }
        sharing::share(
            app,
            path,
            vec![params.instance.clone()],
            false,
            &mut scratch,
        )
        .await?;
        has_shared = true;
    }
}

fn terminal_request() -> TtyRequest {
    // Some pseudo-terminals report no size at all; those get the classic one.
    let (cols, rows) = crossterm::terminal::size()
        .ok()
        .filter(|&(cols, rows)| cols > 0 && rows > 0)
        .unwrap_or((80, 24));
    let term = std::env::var("TERM")
        .ok()
        .filter(|term| !term.is_empty())
        .unwrap_or_else(|| DEFAULT_TERM.to_owned());
    TtyRequest { cols, rows, term }
}

/// The only environment variables passed on to sessions. With a terminal, they include which
/// of Claude Code's interfaces this one can show (`terminal::renderer`).
async fn terminal_env(use_tty: bool) -> TerminalEnv {
    let read = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let mut env = TerminalEnv {
        colorterm: read("COLORTERM"),
        term_program: read("TERM_PROGRAM"),
        term_program_version: read("TERM_PROGRAM_VERSION"),
        ..TerminalEnv::default()
    };
    if use_tty {
        renderer::fill(&mut env, read, renderer::here().await);
    }
    env
}

/// The terminal device this session comes from, such as `ttys003`, for the session list.
#[cfg(unix)]
fn origin() -> String {
    nix::unistd::ttyname(std::io::stdin().as_fd())
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "pipe".to_owned())
}

#[cfg(windows)]
fn origin() -> String {
    if std::io::stdin().is_terminal() {
        "console"
    } else {
        "pipe"
    }
    .to_owned()
}
