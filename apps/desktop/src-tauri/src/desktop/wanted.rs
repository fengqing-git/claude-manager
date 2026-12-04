//! What the daemon wants this computer to show: an account's Google Chrome, when something in
//! the account asks for its browser (`desktop.wanted`, and the ones still waiting in a snapshot,
//! which an app that only just started would otherwise miss). Only Claude Manager does this: the
//! app is started, in its helper on macOS, or its windows are only raised, so being asked never
//! has it open a blank window.

use cm_model::DesktopApp;
use cm_proto::method::SystemSnapshot;
use cm_proto::{DesktopWanted, Event};
use tauri::{AppHandle, Manager};

use super::DesktopSessions;
use super::status::AppKey;
use crate::link::{DaemonLink, LinkEvent};

/// Add before the link starts, so the first snapshot is heard.
pub(crate) fn follow(app: &AppHandle, link: &DaemonLink) {
    let app = app.clone();
    link.add_listener(move |event| {
        let LinkEvent::Daemon(event) = event else {
            return;
        };
        for key in wanted_by(event) {
            show(&app, key);
        }
    });
}

/// The apps an event asks to be shown.
fn wanted_by(event: &Event) -> Vec<AppKey> {
    let wanted: &[DesktopWanted] = match event {
        Event::DesktopWanted(wanted) => std::slice::from_ref(wanted),
        Event::Snapshot(snapshot) => &snapshot.desktop_wanted,
        _ => &[],
    };
    wanted.iter().filter_map(key_of).collect()
}

/// Claude Desktop is opened by the person alone. What only programs in Linux asked for is not
/// opened here either: the client offers to open it (`DesktopWanted::from_guest`).
fn key_of(wanted: &DesktopWanted) -> Option<AppKey> {
    (wanted.app == DesktopApp::Chrome && !wanted.from_guest)
        .then(|| AppKey::new(wanted.instance, wanted.app))
}

fn show(app: &AppHandle, key: AppKey) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // macOS: the app's own helper; a development build without one runs it here.
        #[cfg(target_os = "macos")]
        if let Some(helpers) = app.try_state::<super::helper::DesktopHelpers>()
            && helpers.is_available(key.app)
        {
            let language = app.state::<crate::native::NativeState>().language();
            if let Err(error) = helpers.show(&app, key, language).await {
                tracing::info!(instance = %key.instance, app = %key.app, code = %error.code, "could not show a wanted app");
            }
            return;
        }
        let (Some(sessions), Some(link)) = (
            app.try_state::<DesktopSessions>(),
            app.try_state::<DaemonLink>(),
        ) else {
            return;
        };
        if let Err(error) = sessions.show(&app, &link, key).await {
            tracing::info!(instance = %key.instance, app = %key.app, code = %error.code, "could not show a wanted app");
        }
    });
}

/// A helper left, or a session in this program ended, right after it was raised: it may have
/// been ending already, and what it was raised for still waits. The daemon says whether it
/// does.
pub(super) fn check_again(app: &AppHandle, key: AppKey) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(link) = app.try_state::<DaemonLink>() else {
            return;
        };
        match link.call_typed::<SystemSnapshot>(()).await {
            Ok(snapshot) => {
                if snapshot
                    .desktop_wanted
                    .iter()
                    .filter_map(key_of)
                    .any(|wanted| wanted == key)
                {
                    show(&app, key);
                }
            }
            Err(error) => {
                tracing::debug!(code = %error.code, "could not tell whether an app is still wanted");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;

    use super::*;

    #[test]
    fn shows_google_chrome_when_the_daemon_wants_it() {
        let instance = InstanceId::generate();
        let chrome = DesktopWanted {
            instance,
            app: DesktopApp::Chrome,
            from_guest: false,
        };
        assert_eq!(
            wanted_by(&Event::DesktopWanted(chrome)),
            [AppKey::new(instance, DesktopApp::Chrome)]
        );
        let claude = DesktopWanted {
            instance,
            app: DesktopApp::Claude,
            from_guest: false,
        };
        assert!(wanted_by(&Event::DesktopWanted(claude)).is_empty());
    }

    #[test]
    fn leaves_what_only_linux_asked_for_to_the_offer() {
        let instance = InstanceId::generate();
        let asked_in_linux = DesktopWanted {
            instance,
            app: DesktopApp::Chrome,
            from_guest: true,
        };
        assert!(wanted_by(&Event::DesktopWanted(asked_in_linux)).is_empty());
    }
}
