//! `cm daemon`: the background service itself.

use std::io::IsTerminal;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_proto::method;
use cm_proto::{ErrorCode, ShutdownParams};

use super::status::print_service;
use crate::app::{App, Failure, MANAGER_ERROR};
use crate::cli::DaemonCommand;
use crate::output::{print_error, print_hint};
use crate::terminal::confirm;

const STOP_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) async fn run(app: &mut App, command: DaemonCommand) -> Result<i32, Failure> {
    match command {
        DaemonCommand::Status => status(app).await,
        DaemonCommand::Stop { force } => stop(app, force).await,
        DaemonCommand::Run { .. } => run_in_foreground(app),
    }
}

/// Connects only if a daemon is already running.
async fn existing(app: &App) -> Result<Option<Client>, Failure> {
    match Client::connect(&app.options_without_start()).await {
        Ok(client) => Ok(Some(client)),
        Err(error) if error.code == ErrorCode::Disconnected => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn status(app: &mut App) -> Result<i32, Failure> {
    let Some(client) = existing(app).await? else {
        println!("{}", app.texts().get("daemon.not_running"));
        return Ok(1);
    };
    app.use_language(client.welcome().language);
    let status = client.call::<method::SystemStatus>(()).await?;
    print_service(app, &status);
    let texts = app.texts();
    println!(
        "{}",
        texts.format("daemon.profile", &[("profile", &status.profile)])
    );
    println!(
        "{}",
        texts.format("daemon.data", &[("path", &status.data_dir)])
    );
    println!(
        "{}",
        texts.format("daemon.logs", &[("path", &status.log_dir)])
    );
    Ok(0)
}

async fn stop(app: &mut App, force: bool) -> Result<i32, Failure> {
    let Some(client) = existing(app).await? else {
        println!("{}", app.texts().get("daemon.not_running"));
        return Ok(0);
    };
    app.use_language(client.welcome().language);
    let texts = app.texts();
    let mut force = force;
    loop {
        match client
            .call::<method::SystemShutdown>(ShutdownParams { force })
            .await
        {
            Ok(()) => break,
            Err(error) if error.code == ErrorCode::Busy && !force && can_ask() => {
                let status = client.call::<method::SystemStatus>(()).await?;
                let question = texts.format("daemon.stop_prompt", &[("count", &status.running)]);
                let accepted = confirm(&question, false)
                    .map_err(|error| Failure::Message(error.to_string()))?;
                if !accepted {
                    return Err(Failure::Exit(MANAGER_ERROR));
                }
                force = true;
            }
            Err(error) if error.code == ErrorCode::Busy => {
                print_error(texts, &error);
                print_hint(texts.get("daemon.busy_hint"));
                return Err(Failure::Exit(MANAGER_ERROR));
            }
            Err(error) => return Err(error.into()),
        }
    }
    drop(client);
    wait_until_stopped(&app.options_without_start()).await;
    println!("{}", app.texts().get("daemon.stopped"));
    Ok(0)
}

fn can_ask() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

async fn wait_until_stopped(options: &ConnectOptions) {
    let deadline = tokio::time::Instant::now() + STOP_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        if cm_platform::ipc::connect(&options.socket).await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Replaces this process with the daemon, logging to this terminal.
#[cfg(unix)]
fn run_in_foreground(app: &App) -> Result<i32, Failure> {
    let Some(program) = app.options().daemon_program.clone() else {
        return Err(Failure::Exit(MANAGER_ERROR));
    };
    let error = std::process::Command::new(&program)
        .args(["run", "--foreground"])
        .exec();
    Err(Failure::Message(format!("{}: {error}", program.display())))
}

#[cfg(windows)]
fn run_in_foreground(app: &App) -> Result<i32, Failure> {
    let Some(program) = app.options().daemon_program.clone() else {
        return Err(Failure::Exit(MANAGER_ERROR));
    };
    let status = std::process::Command::new(&program)
        .args(["run", "--foreground"])
        .status()
        .map_err(|error| Failure::Message(error.to_string()))?;
    Ok(status.code().unwrap_or(MANAGER_ERROR))
}
