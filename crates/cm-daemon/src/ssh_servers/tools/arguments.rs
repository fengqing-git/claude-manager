//! The tools' arguments, from Linux: unknown fields refused, every size capped.

use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub(super) const MAX_COMMAND: usize = 64 * 1024;
pub(super) const MAX_STDIN: usize = 1024 * 1024;
pub(super) const MAX_PATH: usize = 4096;
pub(super) const MAX_EXCLUDES: usize = 64;
pub(super) const DEFAULT_TIMEOUT_MS: u64 = 120_000;
pub(super) const MAX_TIMEOUT_MS: u64 = 600_000;
pub(super) const MAX_WAIT_MS: u64 = 50_000;
const MAX_NAME: usize = 64;
const MAX_ID: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Run {
    pub(super) server: String,
    pub(super) command: String,
    pub(super) cwd: Option<String>,
    pub(super) stdin: Option<String>,
    pub(super) timeout_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JobStart {
    pub(super) server: String,
    pub(super) command: String,
    pub(super) cwd: Option<String>,
    #[serde(default)]
    pub(super) pty: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JobRead {
    pub(super) job: String,
    pub(super) offset: Option<u64>,
    pub(super) wait_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JobWrite {
    pub(super) job: String,
    #[serde(default)]
    pub(super) data: String,
    #[serde(default)]
    pub(super) close_stdin: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
pub(super) enum SignalName {
    #[serde(rename = "INT")]
    Int,
    #[serde(rename = "TERM")]
    Term,
    #[serde(rename = "KILL")]
    Kill,
    #[serde(rename = "HUP")]
    Hup,
}

impl SignalName {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Int => "INT",
            Self::Term => "TERM",
            Self::Kill => "KILL",
            Self::Hup => "HUP",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JobSignal {
    pub(super) job: String,
    pub(super) signal: SignalName,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Copy {
    pub(super) server: String,
    pub(super) source: String,
    pub(super) destination: String,
    #[serde(default)]
    pub(super) verify: bool,
    #[serde(default)]
    pub(super) compress: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Direction {
    Up,
    Down,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sync {
    pub(super) server: String,
    pub(super) direction: Direction,
    pub(super) source: String,
    pub(super) destination: String,
    #[serde(default)]
    pub(super) delete: bool,
    #[serde(default)]
    pub(super) exclude: Vec<String>,
    #[serde(default)]
    pub(super) checksum: bool,
    #[serde(default)]
    pub(super) dry_run: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TransferWait {
    pub(super) transfer: String,
    pub(super) wait_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TransferTarget {
    pub(super) transfer: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ForwardOpen {
    pub(super) server: String,
    pub(super) remote_port: u16,
    pub(super) remote_host: Option<String>,
    pub(super) local_port: Option<u16>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ForwardTarget {
    pub(super) forward: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Nothing {}

pub(super) fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, String> {
    let arguments = if arguments.is_null() {
        json!({})
    } else {
        arguments
    };
    serde_json::from_value(arguments).map_err(|error| {
        format!(
            "the arguments are not valid: {}",
            super::super::errors::clean(&error.to_string())
        )
    })
}

pub(super) fn server(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_NAME {
        return Err("give a server name from the servers tool".into());
    }
    Ok(())
}

pub(super) fn id(id: &str, what: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_ID || id.chars().any(char::is_control) {
        return Err(format!("there is no {what} {}", short(id)));
    }
    Ok(())
}

pub(super) fn command(command: &str) -> Result<(), String> {
    if command.trim().is_empty() {
        return Err("the command is empty".into());
    }
    if command.len() > MAX_COMMAND {
        return Err("the command is longer than 64 KiB; put a long script in a file with upload and run that".into());
    }
    if command.contains('\0') {
        return Err("the command contains a NUL character".into());
    }
    Ok(())
}

pub(super) fn stdin(stdin: &str) -> Result<(), String> {
    if stdin.len() > MAX_STDIN {
        return Err("stdin is larger than 1 MiB; upload a file instead".into());
    }
    Ok(())
}

/// A path on either side: not empty, at most 4 KiB, without NUL or line breaks.
pub(super) fn path(path: &str, what: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err(format!("the {what} is empty"));
    }
    if path.len() > MAX_PATH {
        return Err(format!("the {what} is longer than 4 KiB"));
    }
    if path
        .chars()
        .any(|character| matches!(character, '\0' | '\n' | '\r'))
    {
        return Err(format!("the {what} contains a NUL or line break"));
    }
    Ok(())
}

pub(super) fn excludes(patterns: &[String]) -> Result<(), String> {
    if patterns.len() > MAX_EXCLUDES {
        return Err(format!("give at most {MAX_EXCLUDES} exclude patterns"));
    }
    for pattern in patterns {
        path(pattern, "exclude pattern")?;
    }
    Ok(())
}

pub(super) fn timeout(timeout_ms: Option<u64>) -> Result<Duration, String> {
    let timeout_ms = timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
    if timeout_ms == 0 || timeout_ms > MAX_TIMEOUT_MS {
        return Err(format!(
            "timeout_ms must be between 1 and {MAX_TIMEOUT_MS} (10 minutes); use job_start for longer commands"
        ));
    }
    Ok(Duration::from_millis(timeout_ms))
}

pub(super) fn wait(wait_ms: Option<u64>, default: u64) -> Duration {
    Duration::from_millis(wait_ms.unwrap_or(default).min(MAX_WAIT_MS))
}

/// The host a forward reaches from the server: an address or a name.
pub(super) fn remote_host(host: Option<&str>) -> Result<String, String> {
    match host {
        None => Ok("127.0.0.1".to_owned()),
        Some(host) => cm_model::Host::parse(host)
            .map(|host| host.to_string())
            .map_err(|_| format!("{} is not a host name or address", short(host))),
    }
}

/// `text` cut short and on one line, for echoing what Linux sent.
pub(super) fn short(text: &str) -> String {
    super::super::errors::clean(&text.chars().take(64).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_fields_and_wrong_types_are_refused() {
        let run: Run = parse(json!({"server": "a", "command": "ls"})).unwrap();
        assert_eq!(run.command, "ls");
        let error =
            parse::<Run>(json!({"server": "a", "command": "ls", "shell": "bash"})).unwrap_err();
        assert!(error.contains("unknown field"), "{error}");
        assert!(parse::<Run>(json!({"server": 1, "command": "ls"})).is_err());
        assert!(parse::<Nothing>(Value::Null).is_ok());
        assert!(parse::<Nothing>(json!({"x": 1})).is_err());
        let signal: JobSignal = parse(json!({"job": "j1", "signal": "TERM"})).unwrap();
        assert_eq!(signal.signal, SignalName::Term);
        assert!(parse::<JobSignal>(json!({"job": "j1", "signal": "STOP"})).is_err());
        let sync: Sync =
            parse(json!({"server": "a", "direction": "down", "source": "x", "destination": "y"}))
                .unwrap();
        assert_eq!(sync.direction, Direction::Down);
        assert!(parse::<ForwardOpen>(json!({"server": "a", "remote_port": 70000})).is_err());
    }

    #[test]
    fn sizes_and_times_are_capped() {
        assert!(command(&"x".repeat(MAX_COMMAND)).is_ok());
        assert!(command(&"x".repeat(MAX_COMMAND + 1)).is_err());
        assert!(command("  ").is_err());
        assert!(command("a\0b").is_err());
        assert!(stdin(&"x".repeat(MAX_STDIN + 1)).is_err());
        assert!(path(&"p".repeat(MAX_PATH + 1), "source").is_err());
        assert!(path("a\nb", "source").is_err());
        assert!(path("/srv/a b", "source").is_ok());
        assert!(excludes(&vec!["*.o".to_owned(); MAX_EXCLUDES + 1]).is_err());
        assert_eq!(
            timeout(None).unwrap(),
            Duration::from_millis(DEFAULT_TIMEOUT_MS)
        );
        assert!(timeout(Some(MAX_TIMEOUT_MS + 1)).is_err());
        assert!(timeout(Some(0)).is_err());
        assert_eq!(wait(Some(999_999), 0), Duration::from_millis(MAX_WAIT_MS));
        assert_eq!(remote_host(None).unwrap(), "127.0.0.1");
        assert_eq!(remote_host(Some("DB.internal")).unwrap(), "db.internal");
        assert!(remote_host(Some("a b")).is_err());
        assert!(id("j1", "job").is_ok());
        assert!(id(&"j".repeat(65), "job").is_err());
    }
}
