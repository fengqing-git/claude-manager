//! `cm team-task <job> <token>`: the stdio MCP server Claude Manager puts in the settings of
//! a delegated task's agent on this computer (Claude Code, Codex). Its standard input and
//! output are the MCP connection to the task's `task` tools in Claude Manager, so nothing else
//! is written to standard output; a failure is one line on standard error.

use std::io::IsTerminal;

use cm_proto::ErrorCode;

use crate::app::{App, Failure, MANAGER_ERROR};
use crate::relay::tunnel::{self, End};

const USAGE_ERROR: i32 = 2;
const BROKEN_PIPE: i32 = 128 + 13;

pub(crate) async fn run(app: &App, job: &str, token: &str) -> Result<i32, Failure> {
    if std::io::stdin().is_terminal() || std::io::stdout().is_terminal() {
        eprintln!("cm team-task: an agent's MCP settings run this; it is not for people");
        return Err(Failure::Exit(USAGE_ERROR));
    }
    // A task runs only while Claude Manager does: never start it from here.
    let options = app.options_without_start();
    let tunnel = match cm_client::connect_task_tools(&options, job, token).await {
        Ok(tunnel) => tunnel,
        Err(error) => {
            eprintln!("cm team-task: {}", reason(error.code));
            return Err(Failure::Exit(MANAGER_ERROR));
        }
    };
    match tunnel::run(app.texts(), tunnel).await {
        Ok(End::Closed) => Ok(0),
        Ok(End::OutputGone) => Err(Failure::Exit(BROKEN_PIPE)),
        Err(error) => {
            eprintln!("cm team-task: {}", reason(error.code));
            Err(Failure::Exit(MANAGER_ERROR))
        }
    }
}

/// One stable English line: agents show what their MCP servers print.
fn reason(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Disconnected => "Claude Manager is not running",
        ErrorCode::InvalidRequest => "this task's tools are closed (the task is not running)",
        ErrorCode::IncompatibleVersion => {
            "the running Claude Manager is another version; restart Claude Manager"
        }
        _ => "could not reach Claude Manager",
    }
}
