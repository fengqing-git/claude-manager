//! The person's machine status command: how it is run, and what it may print.

use std::path::PathBuf;
use std::time::Duration;

use cm_proto::{CrewMachine, CrewMachineEntry, MAX_CREW_MACHINES};
use jiff::Timestamp;
use serde::Deserialize;

use crate::team::Computer;

/// Most builds of one machine's list.
const MAX_ENTRIES: usize = 64;
const MAX_TEXT_CHARS: usize = 200;
const EXPECTED: &str = "its output is not JSON like {\"machines\":[{\"name\":\"…\",\"slots\":2,\
    \"running\":[{\"label\":\"…\"}],\"queued\":[]}]}, or is longer than 16 KiB";

#[derive(Deserialize)]
struct Report {
    machines: Vec<Machine>,
}

#[derive(Deserialize)]
struct Machine {
    name: String,
    #[serde(default)]
    slots: Option<u32>,
    #[serde(default)]
    running: Vec<Entry>,
    #[serde(default)]
    queued: Vec<Entry>,
    #[serde(default)]
    disks: super::disks::Said,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default)]
    label: String,
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    since: Option<String>,
}

/// Runs `command` with the user's login shell, in `folder` when there is one, and reads what it
/// says; the words of a failure are for the person, and for the agents' `machines` tool.
pub(super) async fn run(
    computer: &Computer,
    command: &str,
    folder: Option<&str>,
    limit: Duration,
) -> Result<Vec<CrewMachine>, String> {
    let (program, args) = shell(command, folder);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = computer
        .check(&program, &args, limit)
        .await
        .map_err(|why| shown(&format!("the command did not run: {why}")))?;
    match ran.code {
        Some(0) => parse(&ran.stdout),
        code => {
            let code = code.map_or_else(|| "a signal".to_owned(), |code| format!("code {code}"));
            Err(shown(&format!(
                "the command ended with {code}: {}",
                last_said(&ran.stderr).unwrap_or("it printed no error")
            )))
        }
    }
}

/// The last line a command printed on stderr. Leads and members read it too: a line that looks
/// like a secret is not said, read with the lines before it, as a line of a private key's body
/// looks like one only among them.
pub(in crate::crew) fn last_said(stderr: &str) -> Option<&str> {
    crate::teams::secrets::marked(stderr.lines())
        .into_iter()
        .rev()
        .find(|(line, _)| !line.trim().is_empty())
        .map(|(line, is_secret)| {
            if is_secret {
                "(its last line looks like it holds a secret and is left out)"
            } else {
                line
            }
        })
}

/// The command and folder are arguments of their own, never written into a script.
#[cfg(unix)]
pub(in crate::crew) fn shell(command: &str, folder: Option<&str>) -> (PathBuf, Vec<String>) {
    let shell = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    };
    let script = "[ -z \"$1\" ] || cd -- \"$1\" || exit; exec \"$0\" -c \"$2\"";
    let args = ["-lc", script, shell, folder.unwrap_or_default(), command];
    (PathBuf::from(shell), args.map(str::to_owned).to_vec())
}

#[cfg(windows)]
pub(in crate::crew) fn shell(command: &str, _folder: Option<&str>) -> (PathBuf, Vec<String>) {
    let args = ["-NoProfile", "-NonInteractive", "-Command", command];
    (
        PathBuf::from("powershell.exe"),
        args.map(str::to_owned).to_vec(),
    )
}

pub(super) fn parse(stdout: &str) -> Result<Vec<CrewMachine>, String> {
    let report: Report = serde_json::from_str(stdout.trim()).map_err(|_| EXPECTED.to_owned())?;
    Ok(report
        .machines
        .into_iter()
        .take(MAX_CREW_MACHINES)
        .map(|machine| CrewMachine {
            name: shown(&machine.name),
            slots: machine.slots,
            running: entries(machine.running),
            queued: entries(machine.queued),
            disks: machine.disks.disks(),
        })
        .collect())
}

fn entries(entries: Vec<Entry>) -> Vec<CrewMachineEntry> {
    entries
        .into_iter()
        .take(MAX_ENTRIES)
        .map(|entry| CrewMachineEntry {
            label: shown(&entry.label),
            task: entry.task.as_deref().map(shown),
            since: entry
                .since
                .and_then(|since| since.parse::<Timestamp>().ok()),
        })
        .collect()
}

fn shown(text: &str) -> String {
    crate::team::stream::clean(text, MAX_TEXT_CHARS)
}
