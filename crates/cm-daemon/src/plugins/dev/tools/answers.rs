//! What the local tools answer: a plugin with what it may do, a build's problems, the plugins
//! in development and a plugin's log. Paths are written as the caller writes them; what the
//! plugin logged is wrapped as someone else's words.

use cm_model::InstanceId;
use cm_proto::{
    DevBuild, DevBuildState, DevLogs, DevProblem, DevSeverity, InstalledPlugin, PluginUsage,
};
use serde_json::{Value, json};

use super::folders::Origin;
use super::{Failure, Workbench};
use crate::developer::fence::{Untrusted, Writers};

/// The most of a failed build's log answered, from its end.
const MAX_LOG_CHARS: usize = 8 * 1024;

/// A plugin in development as it is now, with what it may do; `None` once it is gone.
pub(super) fn loaded(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    id: &str,
    accounts: &[(InstanceId, String)],
) -> Option<Value> {
    let installed = bench.installed();
    let plugin = plugin(bench, origin, id, &installed, accounts)?;
    let abilities = installed
        .iter()
        .find(|plugin| plugin.id == id)
        .map(|plugin| json!(plugin.abilities));
    Some(json!({ "plugin": plugin, "abilities": abilities }))
}

fn plugin(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    id: &str,
    installed: &[InstalledPlugin],
    accounts: &[(InstanceId, String)],
) -> Option<Value> {
    let dev = bench
        .status()
        .plugins
        .into_iter()
        .find(|plugin| plugin.id == id)?;
    let mut shown = json!({
        "id": dev.id,
        "slug": dev.slug,
        "name": dev.name,
        "version": dev.version,
        "build": dev.build,
        "folder": origin.show(&dev.folder),
        "autoReload": dev.auto_reload,
    });
    if let Some(installed) = installed.iter().find(|plugin| plugin.id == id) {
        shown["kind"] = json!(installed.kind);
        shown["enabled"] = json!(installed.enabled);
        shown["state"] = json!(installed.state);
        let names: Vec<&str> = installed
            .accounts
            .iter()
            .map(|account| {
                accounts
                    .iter()
                    .find(|(known, _)| known == account)
                    .map_or("an account that is gone", |(_, name)| name.as_str())
            })
            .collect();
        if !names.is_empty() {
            shown["accounts"] = json!(names);
        }
    }
    if let Some(waiting) = &dev.waiting {
        shown["waiting"] = json!({
            "version": waiting.plugin.version,
            "added": waiting.added,
            "note": "A newer build may do more than the version that runs: dev_plugin_reload installs it, or the person allows it in Claude Manager › Settings › Developer.",
        });
    }
    Some(shown)
}

/// The plugins in development and developer mode's state.
pub(super) fn overview(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    accounts: &[(InstanceId, String)],
) -> Value {
    let installed = bench.installed();
    let plugins: Vec<Value> = bench
        .status()
        .plugins
        .iter()
        .filter_map(|dev| plugin(bench, origin, &dev.id, &installed, accounts))
        .collect();
    json!({
        "developerMode": {"on": bench.is_on()},
        "plugins": plugins,
    })
}

/// A plugin's log after a line, and what it used.
pub(super) fn log(id: &str, logs: DevLogs, usage: Option<PluginUsage>) -> Value {
    let mut untrusted = Untrusted::new(Writers::Plugin);
    let lines: Vec<Value> = logs
        .lines
        .into_iter()
        .map(|line| {
            let mut item = json!({
                "seq": line.seq,
                "at": line.at,
                "level": line.level,
                "message": line.message,
            });
            untrusted.text(&mut item, "message", Some(line.seq.to_string()));
            item
        })
        .collect();
    json!({
        "plugin": id,
        "lines": lines,
        "last": logs.last,
        "skipped": logs.skipped,
        "usage": usage,
        "untrusted": untrusted.describe(),
    })
}

/// A build that did not end in a plugin, with every problem it found.
pub(super) fn build_failure(origin: &Origin<'_>, build: &DevBuild) -> Failure {
    if build.state == DevBuildState::Cancelled {
        return Failure::new("cancelled", "The build was cancelled.");
    }
    let (code, message) = match &build.error {
        Some(main) => (
            main.code.as_str(),
            format!("The plugin did not build: {}", main.message.trim()),
        ),
        None => ("build_failed", "The plugin did not build.".to_owned()),
    };
    let mut failure = Failure::new(code, message)
        .with("step", json!(build.step))
        .with("problems", Value::Array(problems(origin, &build.problems)));
    if let Some(log) = &build.log {
        failure = failure.with("log", json!(tail(log)));
    }
    failure
}

/// The problems of a build that worked: warnings and settings cm-plugin did not use.
pub(super) fn warnings(origin: &Origin<'_>, all: &[DevProblem]) -> Vec<Value> {
    let kept: Vec<DevProblem> = all
        .iter()
        .filter(|problem| problem.severity != DevSeverity::Error)
        .cloned()
        .collect();
    problems(origin, &kept)
}

fn problems(origin: &Origin<'_>, all: &[DevProblem]) -> Vec<Value> {
    all.iter()
        .map(|problem| {
            json!({
                "code": problem.code,
                "severity": problem.severity,
                "message": problem.message,
                "file": problem.file.as_deref().map(|file| origin.show(file)),
                "line": problem.line,
                "column": problem.column,
            })
        })
        .collect()
}

/// The end of `log`, from a line's start.
fn tail(log: &str) -> &str {
    if log.len() <= MAX_LOG_CHARS {
        return log;
    }
    let mut start = log.len() - MAX_LOG_CHARS;
    while !log.is_char_boundary(start) {
        start += 1;
    }
    match log[start..].find('\n') {
        Some(line) => &log[start + line + 1..],
        None => &log[start..],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_log_keeps_its_last_lines() {
        let log = format!("{}\nlast line", "x".repeat(MAX_LOG_CHARS + 10));
        assert_eq!(tail(&log), "last line");
        assert_eq!(tail("short"), "short");
    }
}
