//! What a plugin window's page hears: its own plugin's entry and messages, the colours and
//! language, whether the daemon is there, who else operates this computer, for the app's bar
//! above the plugin's page, and in a floating window the plugin's picture. Nothing else of the
//! daemon's reaches it.

use cm_model::{Appearance, LanguagePreference, Preferences};
use cm_proto::method::{self, Method};
use cm_proto::{Event, InstalledPlugin, InstalledPlugins, PluginGrant, PluginImage, PluginTarget};
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use super::plugin_windows::{PluginWindows, WindowPage};
use crate::link::{DaemonLink, LinkEvent, remote_refusal};
use crate::operated::{Operated, Operator};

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
        grant: Option<&'a PluginGrant>,
    },
    Grant {
        grant: Option<&'a PluginGrant>,
    },
    Plugin {
        plugin: Option<&'a InstalledPlugin>,
    },
    Preferences {
        preferences: Shown,
    },
    Icon {
        icon: &'a PluginImage,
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

/// Tells the pages who else operates this computer, whichever plugin they came through.
pub(crate) fn follow_operator<R: Runtime>(app: &AppHandle<R>) {
    let Some(mut operator) = app.try_state::<Operated>().map(|operated| operated.watch()) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while operator.changed().await.is_ok() {
            let grant = operator.borrow_and_update().clone();
            if let Some(windows) = app.try_state::<PluginWindows>() {
                let grant = grant.as_deref();
                windows.send(|_| json(&Update::Grant { grant }));
            }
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
        let grant = operator(&app);
        let (message, told) = match (&plugins, &preferences) {
            (Ok(plugins), Ok(preferences)) => {
                let state = Update::State {
                    plugin: own(plugins, &page),
                    preferences: Shown::from(preferences),
                    connected: true,
                    grant: grant.as_deref(),
                };
                (json(&state), grant)
            }
            _ => (json(&Update::Connection { connected: false }), None),
        };
        if let Some(message) = message {
            windows.send_to(&label, message);
        }
        // Left out just now, or changed meanwhile and told before the older state was.
        let now = operator(&app);
        if now != told
            && let Some(message) = json(&Update::Grant {
                grant: now.as_deref(),
            })
        {
            windows.send_to(&label, message);
        }
        if page.floating.is_some()
            && let Ok(icon) = link
                .call_typed::<method::PluginIcon>(PluginTarget {
                    plugin: page.plugin,
                })
                .await
            && let Some(message) = json(&Update::Icon { icon: &icon })
        {
            windows.send_to(&label, message);
        }
    });
}

fn operator<R: Runtime>(app: &AppHandle<R>) -> Operator {
    app.try_state::<Operated>()
        .and_then(|operated| operated.operator())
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
        let grant = crate::operated::tests::grant("a", cm_proto::PluginGrantState::Active);
        let state = json(&Update::State {
            plugin: None,
            preferences,
            connected: true,
            grant: Some(&grant),
        })
        .unwrap();
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        assert_eq!(state["kind"], "state");
        assert_eq!(state["plugin"], serde_json::Value::Null);
        assert_eq!(state["preferences"]["appearance"], "dark");
        assert_eq!(state["preferences"]["language"], "system");
        assert_eq!(state["connected"], true);
        assert_eq!(state["grant"]["peerLabel"], "Mia Chen");
        let over = json(&Update::Grant { grant: None }).unwrap();
        assert_eq!(over, r#"{"kind":"grant","grant":null}"#);
        let message = json(&Update::Message { json: "{\"a\":1}" }).unwrap();
        assert_eq!(message, r#"{"kind":"message","json":"{\"a\":1}"}"#);
    }
}
