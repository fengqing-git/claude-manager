//! The system's verification dialog that the daemon asks for before a QR code to add a phone
//! shows, phone remote control goes on, a phone's switch goes on, or developer mode does. On
//! Windows it comes up in front only if the daemon may take the foreground, which a background
//! program may not; the app, in front while the person presses its button, lets the daemon do so
//! once (`AllowSetForegroundWindow`), just for those requests. The verification itself stays the
//! daemon's: this only decides where it shows.

use serde_json::Value;

/// Whether `method` with `params` has the daemon ask the system to verify the person.
pub(crate) fn asks_for_presence(method: &str, params: &Value) -> bool {
    let is_on = |field: &str| params.get(field) == Some(&Value::Bool(true));
    match method {
        "remote.pairBegin" => true,
        "remote.setEnabled" | "plugin.devSetEnabled" => is_on("enabled"),
        "remote.pairAnswer" => is_on("allow") && is_on("canUseFullAccess"),
        // Whatever is true or false in it is one of the phone's switches.
        "remote.phoneSet" => params
            .as_object()
            .is_some_and(|set| set.values().any(|value| *value == Value::Bool(true))),
        _ => false,
    }
}

/// Lets the daemon `pid` take the foreground for the dialog `method` asks for.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn lend_to_daemon(pid: u32, method: &str, params: &Value) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    if !asks_for_presence(method, params) {
        return;
    }
    // SAFETY: takes a process id and nothing else; it fails, harmlessly, when this app may not
    // set the foreground itself at the moment.
    if unsafe { AllowSetForegroundWindow(pid) } == 0 {
        tracing::debug!("could not let the background service come to the front");
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_qr_code_turning_on_and_switches_going_on_ask() {
        for (method, params) in [
            ("remote.pairBegin", Value::Null),
            ("remote.setEnabled", json!({"enabled": true})),
            ("plugin.devSetEnabled", json!({"enabled": true})),
            (
                "remote.pairAnswer",
                json!({"allow": true, "canUseFullAccess": true}),
            ),
            ("remote.phoneSet", json!({"phone": "p1", "canSend": true})),
            ("remote.phoneSet", json!({"phone": "p1", "canAnswer": true})),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canUseFullAccess": true}),
            ),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canStartStop": true}),
            ),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canUseTerminal": true}),
            ),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canSend": false, "canUseTerminal": true}),
            ),
        ] {
            assert!(asks_for_presence(method, &params), "{method} {params}");
        }
        for (method, params) in [
            ("remote.pairAnswer", json!({"allow": true})),
            ("remote.pairAnswer", json!({"allow": false})),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canUseFullAccess": false, "canSend": false}),
            ),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canStartStop": false}),
            ),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canUseTerminal": false}),
            ),
            (
                "remote.phoneSet",
                json!({
                    "phone": "p1",
                    "canSend": false,
                    "canAnswer": false,
                    "canUseFullAccess": false,
                    "canStartStop": false,
                    "canUseTerminal": false,
                }),
            ),
            ("remote.phoneSet", json!({"phone": "p1", "name": "Work"})),
            ("remote.phoneRemove", json!({"phone": "p1"})),
            ("remote.setEnabled", json!({"enabled": false})),
            ("plugin.devSetEnabled", json!({"enabled": false})),
            ("remote.pairCancel", Value::Null),
        ] {
            assert!(!asks_for_presence(method, &params), "{method} {params}");
        }
    }
}
