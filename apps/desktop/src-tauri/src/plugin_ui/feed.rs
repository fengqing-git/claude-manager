//! What a plugin window's page hears: its own plugin's entry and messages, the colours and
//! language, and whether the daemon is there. Nothing else of the daemon's reaches it.

use cm_model::{Appearance, LanguagePreference, Preferences};
use cm_proto::method::{self, Method};
use cm_proto::{Event, InstalledPlugin, InstalledPlugins};
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use super::plugin_windows::{PluginWindows, WindowPage};
use crate::link::{DaemonLink, LinkEvent, remote_refusal};

/// One message of the feed, as JSON.
#[derive(Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Update<'a> {
    /// Everything at once: first, and after each new connection.
    State {
        plugin: Option<&'a InstalledPlugin>,
        preferences: Shown,
        connected: bool,
    },
    Plugin {
        plugin: Option<&'a InstalledPlugin>,
    },
    Preferences {
        preferences: Shown,
    },
    Message {
        json: &'a str,
    },
    Connection {
        connected: bool,
    },
}

/// The preferences a page follows.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    appearance: Appearance,
    language: LanguagePreference,
}

impl From<&Preferences> for Shown {
    fn from(preferences: &Preferences) -> Self {
        Self {
            appearance: preferences.appearance,
            language: preferences.language,
        }
    }
}

fn json(message: &Update<'_>) -> Option<String> {
    serde_json::to_string(message).ok()
}

fn own<'a>(plugins: &'a InstalledPlugins, page: &WindowPage) -> Option<&'a InstalledPlugin> {
    plugins
        .plugins
        .iter()
        .find(|plugin| plugin.id == page.plugin)
}

/// Forwards the link's events to the plugin windows' pages.
pub(crate) fn follow<R: Runtime>(app: &AppHandle<R>, link: &DaemonLink) {
    let app = app.clone();
    let primer = link.clone();
    link.add_listener(move |event| {
        let Some(windows) = app.try_state::<PluginWindows>() else {
            return;
        };
        match event {
            LinkEvent::Daemon(Event::Snapshot(snapshot)) => {
                windows.follow_appearance(&app, snapshot.preferences.appearance);
            }
            LinkEvent::Daemon(Event::PrefsChanged(preferences)) => {
                windows.follow_appearance(&app, preferences.appearance);
                let preferences = Shown::from(&**preferences);
                windows.send(|_| json(&Update::Preferences { preferences }));
            }
            LinkEvent::Daemon(Event::PluginUiMessage(message)) => windows.send(|page| {
                (page.plugin == message.plugin && page.page == message.page)
                    .then(|| {
                        json(&Update::Message {
                            json: &message.json,
                        })
                    })
                    .flatten()
            }),
            LinkEvent::Daemon(Event::PluginsChanged(plugins)) => {
                windows.retitle(&app, plugins);
                windows.send(|page| {
                    json(&Update::Plugin {
                        plugin: own(plugins, page),
                    })
                });
            }
            // Signing out, or someone else signing in, stops every plugin; their windows go too.
            LinkEvent::Daemon(Event::AuthChanged(status)) => {
                if windows.follow_member(status) {
                    windows.close_all(&app);
                }
            }
            LinkEvent::Connected(_) => {
                for label in windows.labels() {
                    prime(app.clone(), primer.clone(), label);
                }
                learn_member(app.clone(), primer.clone());
            }
            LinkEvent::Disconnected => {
                windows.send(|_| json(&Update::Connection { connected: false }));
            }
            LinkEvent::Daemon(_) => {}
        }
    });
}

/// Asks who is signed in, to tell later when someone else signs in.
fn learn_member<R: Runtime>(app: AppHandle<R>, link: DaemonLink) {
    if link.is_remote() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let Ok(status) = link.call_typed::<method::AuthStatusGet>(()).await else {
            return;
        };
        if let Some(windows) = app.try_state::<PluginWindows>() {
            windows.learn_member(&status);
        }
    });
}

/// Fetches and sends the first message of `label`'s feed.
pub(crate) fn prime<R: Runtime>(app: AppHandle<R>, link: DaemonLink, label: String) {
    tauri::async_runtime::spawn(async move {
        let Some(windows) = app.try_state::<PluginWindows>() else {
            return;
        };
        let Some(page) = windows.page(&label) else {
            return;
        };
        // Another computer's plugins aren't shown here (`link::forward`).
        let plugins = if link.is_remote() {
            Err(remote_refusal(method::PluginList::NAME))
        } else {
            link.call_typed::<method::PluginList>(()).await
        };
        let preferences = link.call_typed::<method::PrefsGet>(()).await;
        let message = match (&plugins, &preferences) {
            (Ok(plugins), Ok(preferences)) => json(&Update::State {
                plugin: own(plugins, &page),
                preferences: Shown::from(preferences),
                connected: true,
            }),
            _ => json(&Update::Connection { connected: false }),
        };
        if let Some(message) = message {
            windows.send_to(&label, message);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_tagged_by_kind() {
        let preferences = Shown {
            appearance: Appearance::Dark,
            language: LanguagePreference::System,
        };
        let state = json(&Update::State {
            plugin: None,
            preferences,
            connected: true,
        })
        .unwrap();
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        assert_eq!(state["kind"], "state");
        assert_eq!(state["plugin"], serde_json::Value::Null);
        assert_eq!(state["preferences"]["appearance"], "dark");
        assert_eq!(state["preferences"]["language"], "system");
        assert_eq!(state["connected"], true);
        let message = json(&Update::Message { json: "{\"a\":1}" }).unwrap();
        assert_eq!(message, r#"{"kind":"message","json":"{\"a\":1}"}"#);
    }
}
