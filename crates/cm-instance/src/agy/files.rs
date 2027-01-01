//! Puts our files into Linux (`files.sh`), and tells which release of agy is there.

use std::time::Duration;

use cm_guest::{GuestClient, Output, RunOpts};

use super::{LAUNCHER, VERSION, script};
use crate::builds::agy::{AGY_GUARD, AGY_GUARD_PROGRAM, AGY_GUARD_TEXT, agy_guard_program};
use crate::codex::{FILE_FUNCTIONS, FILE_NOTE};
use crate::error::{InstanceError, Result, excerpt};

const TIMEOUT: Duration = Duration::from_secs(60);
/// `agy` in a terminal, unless somebody has one of their own there.
const IN_A_TERMINAL: &str = "/usr/local/bin/agy";
pub(super) const SETTINGS: &str = "/usr/local/libexec/cm/agy-settings";
/// Writes the folder of the app's own plugin (`plugin.py`).
pub(super) const PLUGIN: &str = "/usr/local/libexec/cm/agy-plugin";
/// What the servers in it are started with: our bridge, told the server's id alone.
pub const MCP: &str = "/usr/local/libexec/cm/agy-mcp";
/// What a shell of agy's reads before it runs a command.
const SHELL: &str = "/usr/local/libexec/cm/agy-shell";

/// Puts the files in place where they differ; the release that starts, if there is one.
pub(super) async fn write(client: &GuestClient) -> Result<Option<String>> {
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: 16 * 1024,
        ..RunOpts::sudo()
    };
    let output = client.run(&write_script("", VERSION), options).await?;
    let installed = release(&output)?;
    let remark = excerpt(&output.stderr_text());
    if !remark.is_empty() {
        tracing::info!(%remark, "agy's files are in place");
    }
    Ok(installed)
}

/// `root` is empty but for the tests.
pub(super) fn write_script(root: &str, version: &str) -> String {
    let launcher = launcher(root);
    let python = |text: &str| format!("#!/usr/bin/python3 -IS\n{FILE_NOTE}{text}");
    let told = super::assignments(&[("root", root)]);
    let mcp = format!("#!/bin/sh\n{FILE_NOTE}{told}{}", include_str!("agy-mcp"));
    let guard = format!("#!/bin/sh\n{FILE_NOTE}{AGY_GUARD_TEXT}");
    let shell = format!("{FILE_NOTE}{}", include_str!("agy-shell"));
    let line = |word, path, content: &str| {
        let (path, content) = (cm_guest::quote(path), cm_guest::quote(content));
        format!("{word} {path} 0755 {content}\n")
    };
    let functions = include_str!("files.sh");
    let body = [
        format!("{FILE_FUNCTIONS}{functions}{{\n"),
        line("put", SETTINGS, &python(include_str!("settings.py"))),
        line("put", PLUGIN, &python(include_str!("plugin.py"))),
        line("put", MCP, &mcp),
        line("put", AGY_GUARD_PROGRAM, &python(&agy_guard_program())),
        line("put", AGY_GUARD, &guard),
        line("put", SHELL, &shell),
        line("put", LAUNCHER, &launcher),
        line("offer", IN_A_TERMINAL, &launcher),
        "finish_agy\n}\n".to_owned(),
    ]
    .concat();
    script("files", &[("root", root), ("version", version)], &body)
}

fn launcher(root: &str) -> String {
    let told = super::assignments(&[("root", root)]);
    let text = include_str!("agy-launcher");
    format!("#!/bin/sh\n{FILE_NOTE}{told}{text}")
}

/// What the script's last line says.
fn release(output: &Output) -> Result<Option<String>> {
    let text = output.stdout_text();
    let last = text.lines().next_back().unwrap_or_default();
    match (output.status.is_success(), last.split_once(' ')) {
        (true, Some(("installed", version))) => Ok(Some(version.to_owned())),
        (true, None) if last == "missing" => Ok(None),
        _ => Err(InstanceError::GuestCommand {
            action: "putting agy's files in place",
            detail: format!(
                "{:?}: {}",
                output.status,
                excerpt(&format!("{last}\n{}", output.stderr_text()))
            ),
        }),
    }
}
