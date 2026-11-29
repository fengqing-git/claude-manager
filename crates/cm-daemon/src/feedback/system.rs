//! `system.json`: versions, this computer's system, and how each account is doing. Everything
//! here is masked again with the logs, so the sign-in a Linux account uses never leaves.

use cm_model::Instance;
use cm_proto::AuthState;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::views;

/// The language the person uses the app in, such as `zh-TW`.
pub(super) fn language(daemon: &Daemon) -> String {
    let preference = daemon.preferences.borrow().language;
    let language = preference.resolve(cm_platform::system_locale().as_deref());
    serde_json::to_value(language)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(super) fn describe(daemon: &Daemon, instances: &[Instance], os: &str) -> Value {
    let status = views::system_status(daemon);
    let auth = daemon.auth.status();
    let accounts: Vec<Value> = instances
        .iter()
        .map(|instance| {
            let mut state = daemon
                .instances
                .get(instance.id)
                .map(|handle| serde_json::to_value(handle.status()).unwrap_or(Value::Null))
                .unwrap_or(Value::Null);
            if let Some(object) = state.as_object_mut() {
                let signed_in = object
                    .remove("signedInAs")
                    .is_some_and(|value| !value.is_null());
                object.insert("claudeSignedIn".into(), Value::Bool(signed_in));
            }
            json!({
                "id": instance.id,
                "slot": instance.slot.get(),
                "hasProxy": instance.proxy_id.is_some(),
                "status": state,
            })
        })
        .collect();
    json!({
        "app": {
            "version": cm_proto::VERSION,
            "protocol": cm_proto::PROTOCOL_VERSION,
            "profile": status.profile,
            "runtime": status.runtime,
            "platform": crate::auth::device::platform(),
            "os": os,
            "arch": std::env::consts::ARCH,
            "language": language(daemon),
        },
        "daemon": {
            "pid": status.pid,
            "startedAt": status.started_at,
            "recoveredFromCrash": status.recovered_from_crash,
            "sessions": status.sessions,
        },
        "signIn": {
            "state": auth.state,
            "offlineSince": auth.offline_since,
            "isSignedIn": auth.state != AuthState::SignedOut,
        },
        "accounts": accounts,
    })
}

/// How the setup program's last update ended, from `installer\update-status.txt` beside the
/// programs: its attempt, version, result, the stage it stopped at and whether files changed.
pub(super) async fn windows_setup() -> Option<Value> {
    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(read_setup_status)
            .await
            .ok()
            .flatten()
    }
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
fn read_setup_status() -> Option<Value> {
    use std::io::Read;
    let program = cm_platform::without_verbatim_prefix(&std::env::current_exe().ok()?);
    let path = program
        .parent()?
        .join("installer")
        .join("update-status.txt");
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(4096)
        .read_to_string(&mut text)
        .ok()?;
    Some(setup_status(&text))
}

/// The record's known fields; a detail that is a path keeps only its last name.
#[cfg(any(windows, test))]
fn setup_status(text: &str) -> Value {
    let mut status = serde_json::Map::new();
    for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
        if !matches!(
            key,
            "attempt" | "version" | "result" | "stage" | "changed" | "detail"
        ) {
            continue;
        }
        let value = value.trim();
        let value = if key == "detail" {
            value.rsplit(['\\', '/']).next().unwrap_or_default()
        } else {
            value
        };
        status.insert(key.into(), Value::String(value.chars().take(200).collect()));
    }
    Value::Object(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_record_keeps_its_fields_and_no_folders() {
        let status = setup_status(
            "attempt=20261118130347\r\nversion=0.1.33\r\nresult=failed\r\nstage=runtime\r\nchanged=1\r\ndetail=C:\\Users\\someone\\Apps\\Claude Manager\\installer\\runtime-install.log\r\nother=x\r\n",
        );
        assert_eq!(
            status,
            json!({"attempt": "20261118130347", "version": "0.1.33", "result": "failed",
                "stage": "runtime", "changed": "1", "detail": "runtime-install.log"})
        );
    }
}
