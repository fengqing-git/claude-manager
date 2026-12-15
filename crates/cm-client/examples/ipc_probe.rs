//! A read-only look at a daemon behind a socket, such as an SSH forward of `ipc_relay`: shakes
//! hands and lists the accounts with their state. It never starts, replaces or stops a daemon
//! and asks for nothing that changes anything.
//!
//! ```text
//! cargo run -p cm-client --example ipc_probe -- --socket <socket> [--parallel <n>]
//! ```
//!
//! Prints `DAEMON <version> protocol=<n> busy=<bool>`, `ACCOUNTS <count>` and one indented
//! `<name>\t<state>` line per account. With `--parallel <n>` it then lists them again over
//! `n` connections at once and prints `PARALLEL <n> ok=<connections that agreed>`.

use std::path::PathBuf;
use std::process::ExitCode;

use cm_client::{Client, ConnectOptions};
use cm_proto::ClientKind;
use cm_proto::method::{InstanceList, Method, Unary};
use serde_json::Value;
use tokio::task::JoinSet;

const USAGE: &str = "usage: ipc_probe --socket <socket> [--parallel <n>]";

/// `instance.list`, read loosely so that a daemon of another version still answers.
enum ListAccounts {}

impl Method for ListAccounts {
    const NAME: &'static str = InstanceList::NAME;
    type Params = ();
    type Output = Vec<Value>;
}

impl Unary for ListAccounts {}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let (socket, parallel) = match parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    // Never a daemon of its own, nor a replacement for the one that answers.
    let options = ConnectOptions::existing(ClientKind::Cli, socket);
    match probe(&options, parallel).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ipc_probe: {message}");
            ExitCode::FAILURE
        }
    }
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<(PathBuf, usize), String> {
    let mut socket = None;
    let mut parallel = 1;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--socket" => socket = Some(PathBuf::from(value()?)),
            "--parallel" => {
                let text = value()?;
                parallel = text
                    .parse::<usize>()
                    .ok()
                    .filter(|count| (1..=64).contains(count))
                    .ok_or_else(|| format!("--parallel takes 1 to 64, not {text:?}"))?;
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    let socket = socket.ok_or("--socket is required")?;
    Ok((socket, parallel))
}

async fn probe(options: &ConnectOptions, parallel: usize) -> Result<(), String> {
    let client = Client::connect(options)
        .await
        .map_err(|error| format!("no daemon: {error}"))?;
    let welcome = client.welcome();
    println!(
        "DAEMON {} protocol={} busy={}",
        welcome.daemon_version, welcome.protocol, welcome.busy
    );
    let accounts = client
        .call::<ListAccounts>(())
        .await
        .map_err(|error| format!("listing the accounts failed: {error}"))?;
    println!("ACCOUNTS {}", accounts.len());
    for account in &accounts {
        println!("  {}\t{}", name(account), state(account));
    }
    if parallel > 1 {
        let ok = list_at_once(options, parallel, accounts.len()).await;
        println!("PARALLEL {parallel} ok={ok}");
        if ok != parallel {
            return Err(format!(
                "{} of {parallel} connections failed",
                parallel - ok
            ));
        }
    }
    Ok(())
}

/// Lists the accounts over `count` connections opened at the same time; how many saw `expected`.
async fn list_at_once(options: &ConnectOptions, count: usize, expected: usize) -> usize {
    let mut lists = JoinSet::new();
    for _ in 0..count {
        let options = options.clone();
        lists.spawn(async move {
            let client = Client::connect(&options).await?;
            client.call::<ListAccounts>(()).await
        });
    }
    let mut ok = 0;
    while let Some(joined) = lists.join_next().await {
        match joined {
            Ok(Ok(accounts)) if accounts.len() == expected => ok += 1,
            Ok(Ok(accounts)) => eprintln!("ipc_probe: one connection saw {}", accounts.len()),
            Ok(Err(error)) => eprintln!("ipc_probe: one connection failed: {error}"),
            Err(error) => eprintln!("ipc_probe: one connection failed: {error}"),
        }
    }
    ok
}

fn name(account: &Value) -> &str {
    account["instance"]["name"].as_str().unwrap_or("?")
}

fn state(account: &Value) -> String {
    let state = &account["status"]["state"];
    let kind = state["kind"].as_str().unwrap_or("?");
    match state["phase"].as_str() {
        Some(phase) => format!("{kind}({phase})"),
        None => kind.to_owned(),
    }
}
