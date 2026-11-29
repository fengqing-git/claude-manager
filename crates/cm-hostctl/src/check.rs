//! `cm-hostctl check`: one JSON line for the daemon's `host.status`.
//!
//! `{"guiSession":"lost"}` when this process outlived the login at the screen it started in
//! (nothing it starts can see or control the screen until the daemon restarts), otherwise
//! `{"guiSession":"active","screenRecording":…,"accessibility":…}` with `null` where the
//! platform has no such permission. No desktop is started: on macOS AppKit aborts a process
//! the window server turns away.

use serde_json::{Value, json};

use crate::platform::{self, CheckAnswer};

pub(crate) fn run() {
    println!("{}", render(platform::check()));
}

fn render(answer: CheckAnswer) -> Value {
    match answer {
        CheckAnswer::GuiSessionLost => json!({ "guiSession": "lost" }),
        CheckAnswer::Active(permissions) => json!({
            "guiSession": "active",
            "screenRecording": permissions.screen_recording,
            "accessibility": permissions.accessibility,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Permissions;

    #[test]
    fn says_the_session_is_lost_without_permissions() {
        assert_eq!(
            render(CheckAnswer::GuiSessionLost).to_string(),
            r#"{"guiSession":"lost"}"#
        );
    }

    #[test]
    fn reports_both_permissions_with_null_where_there_is_none() {
        let mac = Permissions {
            screen_recording: Some(true),
            accessibility: Some(false),
        };
        assert_eq!(
            render(CheckAnswer::Active(mac)),
            json!({"guiSession": "active", "screenRecording": true, "accessibility": false})
        );
        assert_eq!(
            render(CheckAnswer::Active(Permissions::default())),
            json!({"guiSession": "active", "screenRecording": null, "accessibility": null})
        );
    }
}
