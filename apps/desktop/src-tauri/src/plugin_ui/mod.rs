//! Plugins' own pages, shown in frames that reach nothing but the bridge to their own plugin
//! (`docs/desktop.md`, 插件畫面). The shell serves their files from the daemon under the
//! `cmplugin` scheme, with headers that close everything else; lets a frame load a page only
//! with the ticket the app made for it; takes WebRTC and nested frames from the page before its
//! scripts run (`jail.js`); and gives a plugin's own windows the few commands they need.
//!
//! Tauri counts a custom scheme's pages as the app's own, so a plugin page that became a
//! window's page would hold that window's commands. Nothing lets one: frames can't navigate the
//! window, drops are the shell's, and the guards let a plugin page load only into the frame the
//! app made a ticket for. If one ever did, the window leaves it at once.

mod address;
pub(crate) mod commands;
mod content;
mod feed;
pub(crate) mod floating;
#[cfg(windows)]
mod frames;
mod plugin_windows;
mod serve;
mod tickets;
mod wanted;

use tauri::plugin::{Builder, TauriPlugin};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, Runtime, Url, Webview, Wry};

use self::address::{Form, PluginAddress};
use self::floating::FloatingWindows;
use self::plugin_windows::PluginWindows;
pub(crate) use self::plugin_windows::{is_floating, theme};
use self::tickets::FrameTickets;
use crate::link::DaemonLink;
use crate::window;

pub(crate) const SCHEME: &str = "cmplugin";
/// Every frame runs it first; it acts in plugin pages alone.
const JAIL: &str = include_str!("jail.js");

pub(crate) fn plugin() -> TauriPlugin<Wry> {
    Builder::new("plugin-ui")
        .setup(|app, _| {
            app.manage(FrameTickets::default());
            app.manage(PluginWindows::default());
            app.manage(FloatingWindows::default());
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol(SCHEME, serve::handle)
        .js_init_script_on_all_frames(JAIL)
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Started {
                leave_plugin_page(webview, payload.url());
            }
        })
        .on_webview_ready(|webview| {
            #[cfg(windows)]
            if holds_plugin_frames(webview.label()) {
                frames::guard(&webview);
            }
            #[cfg(not(windows))]
            let _ = webview;
        })
        .build()
}

/// Follows the daemon for the plugins' windows here. Add before the link starts.
pub(crate) fn follow(app: &AppHandle<Wry>, link: &DaemonLink) {
    feed::follow(app, link);
    wanted::follow(app, link);
}

/// Follows who else operates this computer, for the bar every plugin window has then.
pub(crate) fn follow_operator(app: &AppHandle<Wry>) {
    feed::follow_operator(app);
    floating::follow_operated(app);
}

/// Whether the window `label` may show `slug`'s pages.
pub(crate) fn may_show(label: &str, slug: &str) -> bool {
    plugin_windows::may_show(label, slug)
}

/// The windows whose pages frame plugin pages: the main window and plugin windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn holds_plugin_frames(label: &str) -> bool {
    label == window::MAIN || plugin_windows::parse_label(label).is_some()
}

/// For the navigation guards: whether `url`, a plugin page, may load in a frame of `window`.
/// Only the load the app made a ticket for may, once.
pub(crate) fn redeem_ticket<R: Runtime>(app: &AppHandle<R>, window: &str, url: &Url) -> bool {
    let Some(address) = PluginAddress::parse(url, Form::CURRENT) else {
        return false;
    };
    let Some(token) = address::ticket(url) else {
        return false;
    };
    app.try_state::<FrameTickets>()
        .is_some_and(|tickets| tickets.redeem(window, &address, token))
}

/// Whether a frame of `window` may load `uri`, as far as plugin pages go: other pages are for
/// the page's CSP to judge.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn may_load_frame<R: Runtime>(app: &AppHandle<R>, window: &str, uri: &str) -> bool {
    match Url::parse(uri) {
        Ok(url) if address::is_plugin_url(&url) => redeem_ticket(app, window, &url),
        _ => true,
    }
}

/// Whether `url` is on the plugin pages' origin, which no window may show as its own page.
pub(crate) fn is_plugin_url(url: &Url) -> bool {
    address::is_plugin_url(url)
}

/// A plugin page that became a window's own page is left at once: the main window goes back to
/// the app, any other window closes.
fn leave_plugin_page(webview: &Webview<Wry>, url: &Url) {
    if !address::is_plugin_url(url) {
        return;
    }
    tracing::error!(
        window = webview.label(),
        "a plugin page became a window's page; leaving it"
    );
    let home = (webview.label() == window::MAIN)
        .then(|| app_home(webview))
        .flatten();
    let left = match home {
        Some(home) => webview.navigate(home),
        None => webview.window().destroy(),
    };
    if let Err(error) = left {
        tracing::error!(%error, "could not leave the plugin page");
    }
}

/// The app's first page, from the dev server in development.
fn app_home(webview: &Webview<Wry>) -> Option<Url> {
    if tauri::is_dev() {
        return webview.config().build.dev_url.clone();
    }
    let bundled = if cfg!(windows) {
        "http://tauri.localhost/"
    } else {
        "tauri://localhost/"
    };
    Url::parse(bundled).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_frames_live_in_the_main_and_plugin_windows() {
        assert!(holds_plugin_frames("main"));
        assert!(holds_plugin_frames("plugin-weather:forecast"));
        assert!(!holds_plugin_frames("desktop-1"));
        assert!(!holds_plugin_frames("plugin-weather"));
    }

    #[test]
    fn the_jail_acts_in_plugin_pages_alone() {
        assert!(JAIL.contains("place.protocol === 'cmplugin:'"));
        assert!(JAIL.contains("place.hostname === 'cmplugin.localhost'"));
        assert!(JAIL.contains(&format!("'{SCHEME}:'")));
    }

    #[test]
    fn the_app_frames_plugin_pages_and_nothing_else_of_theirs() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let frame_src = config["app"]["security"]["csp"]["frame-src"]
            .as_str()
            .unwrap();
        let sources: Vec<&str> = frame_src.split_whitespace().collect();
        assert!(sources.contains(&"cmplugin:"), "{frame_src}");
        assert!(
            sources.contains(&"http://cmplugin.localhost"),
            "{frame_src}"
        );
        assert!(!sources.contains(&"'none'"), "{frame_src}");
        // The plugin origin on Windows is plain http, as the frames' CSP sources are written.
        assert!(config["app"]["windows"][0].get("useHttpsScheme").is_none());
    }
}
