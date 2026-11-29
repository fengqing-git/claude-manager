//! First boot: wait for cloud-init while streaming its output as events.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::{GuestClient, RunOpts};
use serde::Deserialize;

use crate::error::{chain, excerpt};
use crate::runtime::Inner;
use crate::state::{Failure, FailureKind, InstanceEvent, LogSource};

/// Follows the log until `cloud-init status --wait` returns.
const FOLLOW_SCRIPT: &str = r#"log=/var/log/cloud-init-output.log
tail -n +1 -F "$log" 2>/dev/null &
follower=$!
cloud-init status --wait >/dev/null 2>&1
sleep 0.3
kill "$follower" 2>/dev/null
wait "$follower" 2>/dev/null
exit 0
"#;
const STATUS_SCRIPT: &str = "cloud-init status --format=json\n";
/// The boot deadline is the real limit; this only bounds the channel.
const WAIT_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_LINE_CHARS: usize = 2000;

pub(crate) async fn wait(inner: &Arc<Inner>, client: &GuestClient) -> Result<(), Failure> {
    let events = inner.events.clone();
    let options = RunOpts {
        sudo: true,
        timeout: WAIT_TIMEOUT,
        max_output: 64 * 1024,
        on_line: Some(Box::new(move |_, line| {
            let line = line.chars().take(MAX_LINE_CHARS).collect();
            let _ = events.send(InstanceEvent::Log {
                source: LogSource::CloudInit,
                line,
            });
        })),
    };
    client
        .run(FOLLOW_SCRIPT, options)
        .await
        .map_err(|error| Failure::new(FailureKind::Guest, chain(&error)))?;
    let output = client
        .run(STATUS_SCRIPT, RunOpts::sudo())
        .await
        .map_err(|error| Failure::new(FailureKind::Guest, chain(&error)))?;
    // Linux is usable even when cloud-init complains; provisioning re-checks
    // what matters, so problems here are warnings. Nothing is expected to fail
    // (see `cm_vm::seed` for the locale, which used to).
    match parse_status(&output.stdout) {
        Some(status) if status.state == "done" => {}
        Some(status) => inner.warn(format!(
            "cloud-init finished with status \"{}\"{}",
            excerpt(&status.state),
            status
                .errors
                .first()
                .map(|error| format!(": {}", excerpt(error)))
                .unwrap_or_default()
        )),
        None => inner.warn("cannot read cloud-init's status".into()),
    }
    Ok(())
}

#[derive(Deserialize)]
struct StatusJson {
    status: String,
    #[serde(default)]
    extended_status: Option<String>,
    /// One entry per failed module, e.g. `('locale', ProcessExecutionError(...))`.
    #[serde(default)]
    errors: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Status {
    /// `done`, `error - done`, `degraded done`…
    state: String,
    errors: Vec<String>,
}

fn parse_status(json: &[u8]) -> Option<Status> {
    let parsed: StatusJson = serde_json::from_slice(json).ok()?;
    Some(Status {
        state: parsed.extended_status.unwrap_or(parsed.status),
        errors: parsed.errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_extended_status_when_present() {
        let json = br#"{"boot_status_code": "enabled-by-generator", "status": "done", "extended_status": "degraded done", "errors": []}"#;
        assert_eq!(parse_status(json).unwrap().state, "degraded done");
        assert_eq!(
            parse_status(br#"{"status": "done"}"#).unwrap().state,
            "done"
        );
        assert_eq!(parse_status(b"not json"), None);
    }

    /// What the first boot reported before the seed stopped asking for a locale.
    #[test]
    fn keeps_the_failing_module_for_the_warning() {
        let json = br#"{"status": "error", "extended_status": "error - done", "errors": ["('locale', ProcessExecutionError(\"Unexpected error while running command.\\nCommand: ['update-locale', '--locale-file=/etc/default/locale', 'LANG=en_US.UTF-8']\\nExit code: 255\"))"]}"#;
        let status = parse_status(json).unwrap();
        assert_eq!(status.state, "error - done");
        assert!(status.errors[0].starts_with("('locale', "));
        assert!(!excerpt(&status.errors[0]).contains('\n'));
    }
}
