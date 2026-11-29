//! Inspect an existing daemon, or open and close one exclusively reserved test account.
//! `browser_probe [inspect|open] --socket <absolute path> [--instance <UUID>] [--expect-pid <PID>]`
//! Open requires both account and PID. Run as the daemon's user; no daemon is started or replaced.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_model::InstanceId;
use cm_proto::method::{self, Unary};
use cm_proto::{
    BrowserState, BrowserStatus, ClientKind, InstanceState, InstanceTarget, OpenBrowser,
};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout, timeout_at};

const INSPECT_LIMIT: Duration = Duration::from_secs(30);
const CONNECT_LIMIT: Duration = Duration::from_secs(10);
const OPEN_LIMIT: Duration = Duration::from_secs(180);
const CLOSE_LIMIT: Duration = Duration::from_secs(180);
const READ_LIMIT: Duration = Duration::from_secs(10);
const TEST_URL: &str = "http://cm-service-probe.invalid/";

struct Arguments {
    socket: PathBuf,
    instance: Option<InstanceId>,
    expected_pid: Option<u32>,
    is_open: bool,
}

#[derive(Clone, Copy, Serialize)]
struct Failure {
    stage: &'static str,
    code: &'static str,
}

impl Failure {
    fn new(stage: &'static str, code: &'static str) -> Self {
        Self { stage, code }
    }
}

fn arguments() -> Result<Arguments, Failure> {
    let invalid = |code| Failure::new("arguments", code);
    let mut args = std::env::args_os().skip(1);
    let (mut socket, mut instance, mut expected_pid, mut action) = (None, None, None, None);
    while let Some(argument) = args.next() {
        match argument.to_str() {
            Some("inspect" | "open") if action.is_none() => {
                action = Some(argument == "open");
            }
            Some("--socket") if socket.is_none() => {
                let path = PathBuf::from(args.next().ok_or_else(|| invalid("missing_value"))?);
                if !path.is_absolute() || path.as_os_str().len() > 32768 {
                    return Err(invalid("invalid_socket"));
                }
                socket = Some(path);
            }
            Some("--instance") if instance.is_none() => {
                let value = args.next().ok_or_else(|| invalid("missing_value"))?;
                instance = Some(
                    value
                        .to_str()
                        .and_then(|text| text.parse::<InstanceId>().ok())
                        .ok_or_else(|| invalid("invalid_instance"))?,
                );
            }
            Some("--expect-pid") if expected_pid.is_none() => {
                let value = args.next().ok_or_else(|| invalid("missing_value"))?;
                expected_pid = Some(
                    value
                        .to_str()
                        .and_then(|text| text.parse::<u32>().ok())
                        .filter(|pid| *pid != 0)
                        .ok_or_else(|| invalid("invalid_pid"))?,
                );
            }
            _ => return Err(invalid("unknown_or_repeated_argument")),
        }
    }
    let is_open = action.unwrap_or(false);
    if is_open && (instance.is_none() || expected_pid.is_none()) {
        return Err(invalid("open_requires_instance_and_pid"));
    }
    Ok(Arguments {
        socket: socket.ok_or_else(|| invalid("missing_socket"))?,
        instance,
        expected_pid,
        is_open,
    })
}

async fn call<M: Unary>(
    client: &Client,
    params: M::Params,
    deadline: Instant,
    stage: &'static str,
) -> Result<M::Output, Failure> {
    match timeout_at(deadline, client.call::<M>(params)).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(Failure::new(stage, error.code.as_str())),
        Err(_elapsed) => Err(Failure::new(stage, "timeout")),
    }
}

fn target(instance: InstanceId) -> InstanceTarget {
    InstanceTarget {
        instance: instance.to_string(),
    }
}

fn browser(status: &BrowserStatus) -> Value {
    json!({
        "state": status.state,
        "unavailable": status.unavailable,
        "errorCode": status.error.as_ref().map(|error| error.code.as_str()),
    })
}

fn is_stopped(status: &BrowserStatus) -> bool {
    status.state == BrowserState::Stopped && status.unavailable.is_none() && status.error.is_none()
}

fn vm_state(state: &InstanceState) -> &'static str {
    match state {
        InstanceState::Stopped => "stopped",
        InstanceState::Starting { .. } => "starting",
        InstanceState::Running => "running",
        InstanceState::Stopping => "stopping",
        InstanceState::Failed { .. } => "failed",
        InstanceState::Deleting => "deleting",
    }
}

fn operation(result: &Result<BrowserStatus, Failure>) -> Value {
    match result {
        Ok(status) => json!({"responded": true, "browser": browser(status)}),
        Err(error) => json!({"responded": false, "error": error}),
    }
}

async fn run(args: Arguments, report: &mut Value) -> Result<(), Failure> {
    report["mode"] = json!(if args.is_open { "open" } else { "inspect" });
    let options = ConnectOptions::existing(ClientKind::Cli, args.socket);
    let client = match timeout(CONNECT_LIMIT, Client::connect(&options)).await {
        Ok(Ok(client)) => client,
        Ok(Err(error)) => return Err(Failure::new("connect", error.code.as_str())),
        Err(_elapsed) => return Err(Failure::new("connect", "timeout")),
    };
    let welcome = client.welcome();
    report["daemon"] = json!({
        "pid": welcome.pid, "profile": welcome.profile, "outdated": welcome.outdated,
    });
    if args
        .expected_pid
        .is_some_and(|expected| expected != welcome.pid)
    {
        return Err(Failure::new("preflight", "daemon_pid_mismatch"));
    }
    if args.is_open && welcome.outdated {
        return Err(Failure::new("preflight", "daemon_outdated"));
    }
    let deadline = Instant::now() + INSPECT_LIMIT;
    let before = call::<method::SystemStatus>(&client, (), deadline, "system_before").await?;
    if before.pid != welcome.pid {
        return Err(Failure::new("preflight", "daemon_pid_changed"));
    }
    report["systemBefore"] = json!({"runningVms": before.running, "sessions": before.sessions});
    let auth = call::<method::AuthStatusGet>(&client, (), deadline, "auth_status").await?;
    report["auth"] = json!({"state": auth.state});
    let instances = match args.instance {
        Some(instance) => {
            vec![
                call::<method::InstanceGet>(&client, target(instance), deadline, "instance_get")
                    .await?,
            ]
        }
        None => call::<method::InstanceList>(&client, (), deadline, "instance_list").await?,
    };
    if instances.len() > 1024 {
        return Err(Failure::new("inspect", "too_many_accounts"));
    }
    let mut accounts = Vec::new();
    let mut selected = None;
    for view in instances {
        let id = view.instance.id;
        let status =
            call::<method::BrowserStatusGet>(&client, target(id), deadline, "browser_status")
                .await?;
        if status.instance != id {
            return Err(Failure::new("browser_status", "unexpected_account"));
        }
        accounts.push(json!({
            "id": id, "name": view.instance.name.as_str(),
            "hasProxy": view.instance.proxy_id.is_some(),
            "browser": browser(&status), "vmState": vm_state(&view.status.state),
            "sessions": view.status.sessions,
        }));
        if args.instance == Some(id) {
            selected = Some((view, status));
        }
    }
    report["accounts"] = json!(accounts);
    if !args.is_open {
        report["executionCompleted"] = json!(true);
        return Ok(());
    }
    let (view, status) = selected.ok_or_else(|| Failure::new("preflight", "account_not_found"))?;
    let instance = view.instance.id;
    if !is_stopped(&status) {
        return Err(Failure::new("preflight", "browser_not_stopped"));
    }
    if matches!(
        view.status.state,
        InstanceState::Starting { .. } | InstanceState::Stopping | InstanceState::Deleting
    ) {
        return Err(Failure::new("preflight", "vm_transitioning"));
    }
    if view.instance.proxy_id.is_none() {
        return Err(Failure::new("preflight", "proxy_missing"));
    }
    let sessions =
        call::<method::InstanceSessions>(&client, target(instance), deadline, "instance_sessions")
            .await?;
    if view.status.sessions != 0 || !sessions.is_empty() {
        return Err(Failure::new("preflight", "active_terminal_sessions"));
    }
    report["openRequested"] = json!(true);
    let opened = call::<method::BrowserOpen>(
        &client,
        OpenBrowser {
            instance,
            url: Some(TEST_URL.to_owned()),
        },
        Instant::now() + OPEN_LIMIT,
        "open",
    )
    .await;
    report["open"] = operation(&opened);
    // A timed-out RPC can still be running in the daemon; its account lock orders this close.
    let closed = call::<method::BrowserClose>(
        &client,
        target(instance),
        Instant::now() + CLOSE_LIMIT,
        "close",
    )
    .await;
    report["close"] = operation(&closed);
    let after = call::<method::BrowserStatusGet>(
        &client,
        target(instance),
        Instant::now() + READ_LIMIT,
        "browser_after",
    )
    .await;
    report["after"] = operation(&after);
    let cleanup_completed = closed
        .as_ref()
        .is_ok_and(|status| status.instance == instance && is_stopped(status))
        && after
            .as_ref()
            .is_ok_and(|status| status.instance == instance && is_stopped(status));
    report["cleanupCompleted"] = json!(cleanup_completed);
    report["executionCompleted"] = json!(true);
    let system_after =
        call::<method::SystemStatus>(&client, (), Instant::now() + READ_LIMIT, "system_after")
            .await;
    match &system_after {
        Ok(status) => {
            report["systemAfter"] =
                json!({"runningVms": status.running, "sessions": status.sessions});
        }
        Err(error) => report["systemAfter"] = json!({"error": error}),
    }
    closed?;
    after?;
    if !cleanup_completed {
        return Err(Failure::new("close", "browser_not_stopped_after_close"));
    }
    system_after?;
    let opened = opened?;
    if opened.instance != instance
        || opened.state != BrowserState::Running
        || opened.error.is_some()
        || opened.unavailable.is_some()
    {
        return Err(Failure::new("open", "browser_did_not_start"));
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let mut report = json!({
        "version": 1, "mode": "inspect", "ok": false, "daemon": null, "auth": null,
        "accounts": [], "openRequested": false, "open": null, "close": null, "after": null,
        "executionCompleted": false, "cleanupCompleted": null,
        "exclusiveAccountRequired": true,
        "ownershipCheck": "stopped_preflight_only_no_atomic_session_lease",
    });
    let outcome = match arguments() {
        Ok(args) => run(args, &mut report).await,
        Err(error) => Err(error),
    };
    report["ok"] = json!(outcome.is_ok());
    let exit = match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report["failure"] = json!(error);
            ExitCode::from(if error.stage == "arguments" { 2 } else { 1 })
        }
    };
    let mut output = io::stdout().lock();
    if serde_json::to_writer(&mut output, &report).is_err() || output.write_all(b"\n").is_err() {
        eprintln!("browser_probe could not write its JSON report");
        return ExitCode::FAILURE;
    }
    exit
}
