//! `run`: one command on a pooled connection, waited for. A command that runs out of time,
//! or whose call is cancelled, is ended with its whole process group (on Windows, process
//! tree) on the server.

use std::time::{Duration, Instant};

use bytes::Bytes;
use serde_json::{Value, json};

use super::arguments::{self, Run};
use super::launch::{self, Leader};
use super::marker::{Marker, Seen};
use super::output::HeadTail;
use super::{Authorized, Session};
use crate::ssh_servers::{SshServers, errors};

/// How long a group gets between `TERM` and `KILL` when the daemon ends it.
const KILL_GRACE: Duration = Duration::from_secs(2);
const SIGNAL_LIMIT: Duration = Duration::from_secs(10);

pub(super) async fn run(
    session: &Session,
    arguments: Run,
    server: &mut String,
) -> Result<Value, String> {
    arguments::command(&arguments.command)?;
    if let Some(stdin) = &arguments.stdin {
        arguments::stdin(stdin)?;
    }
    if let Some(cwd) = &arguments.cwd {
        arguments::path(cwd, "cwd")?;
    }
    let timeout = arguments::timeout(arguments.timeout_ms)?;
    let authorized = session.authorize(&arguments.server).await?;
    authorized.name().clone_into(server);
    let connection = session
        .servers
        .connection(&authorized.record, &authorized.servers)
        .await
        .map_err(|failure| failure.text(authorized.name()))?;
    let started = Instant::now();
    let platform = connection.platform();
    let launch = launch::launch(
        platform,
        &arguments.command,
        arguments.cwd.as_deref(),
        false,
    )?;
    let process = connection
        .spawn(&launch.line, None)
        .await
        .map_err(|error| errors::text(&error, authorized.name()))?;
    let cm_ssh::Process { input, mut output } = process;
    let mut group = Group::new(session.servers.clone(), authorized);
    let mut collected = Collected::default();
    let writing = async {
        if !launch.stdin.is_empty() {
            let _ = input.write(launch.stdin).await;
        }
        if let Some(stdin) = arguments.stdin {
            // A command that does not read its input may end first: that is not an error.
            let _ = input.write(Bytes::from(stdin)).await;
        }
        let _ = input.eof().await;
    };
    let reading = collect(&mut collected, &mut output, &mut group, platform);
    let finished = tokio::time::timeout(timeout, async {
        tokio::join!(writing, reading);
    })
    .await
    .is_ok();
    drop(output);
    let mut answer = json!({
        "stdout": collected.stdout.text(),
        "stderr": collected.stderr.text(),
        "elapsed_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    });
    if let Some(shell) = launch::shell_note(platform) {
        answer["shell"] = json!(shell);
    }
    match &collected.exit {
        Some(cm_ssh::Exit::Code(code)) => answer["exit_code"] = json!(code),
        Some(cm_ssh::Exit::Signal(signal)) => answer["signal"] = json!(signal),
        Some(cm_ssh::Exit::Unknown) => answer["exit_code"] = Value::Null,
        None => {}
    }
    if !finished {
        answer["timed_out"] = json!(true);
        let ended = match platform {
            cm_ssh::Platform::Unix => "process group",
            cm_ssh::Platform::Windows => "process tree",
        };
        answer["note"] = json!(format!(
            "stopped after {} ms with its {ended}; use job_start for long commands",
            timeout.as_millis()
        ));
    }
    // A finished command needs nothing more; anything else ends with its group (on drop).
    if collected.exit.is_some() {
        group.disarm();
    }
    Ok(answer)
}

#[derive(Default)]
struct Collected {
    stdout: HeadTail,
    stderr: HeadTail,
    exit: Option<cm_ssh::Exit>,
}

async fn collect(
    collected: &mut Collected,
    output: &mut tokio::sync::mpsc::Receiver<cm_ssh::ProcessEvent>,
    group: &mut Group,
    platform: cm_ssh::Platform,
) {
    let mut marker = Marker::new(platform);
    loop {
        match output.recv().await {
            Some(cm_ssh::ProcessEvent::Stdout(bytes)) => match marker.feed(&bytes) {
                Seen::Waiting => {}
                Seen::Done { leader, output } => {
                    group.leader = leader;
                    collected.stdout.push(&output);
                }
                Seen::Passed => collected.stdout.push(&bytes),
            },
            Some(cm_ssh::ProcessEvent::Stderr(bytes)) => collected.stderr.push(&bytes),
            Some(cm_ssh::ProcessEvent::Exit(exit)) => {
                if let Seen::Done { output, .. } = marker.give_up() {
                    collected.stdout.push(&output);
                }
                collected.exit = Some(exit);
                return;
            }
            None => {
                if let Seen::Done { output, .. } = marker.give_up() {
                    collected.stdout.push(&output);
                }
                collected.exit = Some(cm_ssh::Exit::Unknown);
                return;
            }
        }
    }
}

/// A remote process group to end when it is dropped while armed: `TERM`, then `KILL`.
pub(super) struct Group {
    servers: std::sync::Arc<SshServers>,
    authorized: Option<Authorized>,
    pub(super) leader: Option<Leader>,
}

impl Group {
    pub(super) fn new(servers: std::sync::Arc<SshServers>, authorized: Authorized) -> Self {
        Self {
            servers,
            authorized: Some(authorized),
            leader: None,
        }
    }

    pub(super) fn disarm(&mut self) {
        self.authorized = None;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let (Some(authorized), Some(leader)) = (self.authorized.take(), self.leader) else {
            return;
        };
        let servers = std::sync::Arc::clone(&self.servers);
        tokio::spawn(async move { end_group(&servers, &authorized, leader).await });
    }
}

/// Sends `signal` to the process group of `leader` on the server. An error when the server
/// says it could not.
pub(super) async fn signal_group(
    servers: &SshServers,
    authorized: &Authorized,
    leader: Leader,
    signal: &str,
) -> Result<(), String> {
    let connection = servers
        .connection(&authorized.record, &authorized.servers)
        .await
        .map_err(|failure| failure.text(authorized.name()))?;
    let request = cm_ssh::ExecRequest {
        command: launch::signal(leader, signal),
        stdin: None,
        timeout: SIGNAL_LIMIT,
        max_output: 4096,
    };
    let output = connection
        .exec(request)
        .await
        .map_err(|error| errors::text(&error, authorized.name()))?;
    sent(&output)
        .map_err(|detail| format!("{}: could not send {signal}: {detail}", authorized.name()))
}

/// Whether a stop command reported success; a server that tells no exit status counts as
/// success.
fn sent(output: &cm_ssh::ExecOutput) -> Result<(), String> {
    let failed = match &output.exit {
        cm_ssh::Exit::Code(0) | cm_ssh::Exit::Unknown => return Ok(()),
        cm_ssh::Exit::Code(code) => format!("exit code {code}"),
        cm_ssh::Exit::Signal(signal) => format!("signal {signal}"),
    };
    let said = errors::clean(&String::from_utf8_lossy(&output.stderr));
    Err(if said.is_empty() { failed } else { said })
}

/// Ends the group of `leader`: `TERM`, and `KILL` for what is left a moment later (on
/// Windows, its process tree at once).
pub(super) async fn end_group(servers: &SshServers, authorized: &Authorized, leader: Leader) {
    let Ok(connection) = servers
        .connection(&authorized.record, &authorized.servers)
        .await
    else {
        tracing::debug!(server = %authorized.record.id, "could not reach a server to end a process group");
        return;
    };
    let request = cm_ssh::ExecRequest {
        command: launch::end(leader, KILL_GRACE.as_secs()),
        stdin: None,
        timeout: SIGNAL_LIMIT + KILL_GRACE,
        max_output: 4096,
    };
    if let Err(error) = connection.exec(request).await {
        tracing::debug!(server = %authorized.record.id, error = %errors::detail(&error), "could not end a process group");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(exit: cm_ssh::Exit, stderr: &[u8]) -> cm_ssh::ExecOutput {
        cm_ssh::ExecOutput {
            exit,
            stdout: Vec::new(),
            stderr: stderr.to_vec(),
            stdout_omitted: 0,
            stderr_omitted: 0,
            elapsed: Duration::ZERO,
        }
    }

    #[test]
    fn a_stop_the_server_refused_says_why() {
        assert!(sent(&output(cm_ssh::Exit::Code(0), b"")).is_ok());
        assert!(sent(&output(cm_ssh::Exit::Unknown, b"")).is_ok());
        assert_eq!(
            sent(&output(
                cm_ssh::Exit::Code(2),
                b"/bin/sh: 1: kill: Illegal number: -\n"
            )),
            Err("/bin/sh: 1: kill: Illegal number: -".to_owned())
        );
        assert_eq!(
            sent(&output(cm_ssh::Exit::Code(1), b"")),
            Err("exit code 1".to_owned())
        );
    }
}
