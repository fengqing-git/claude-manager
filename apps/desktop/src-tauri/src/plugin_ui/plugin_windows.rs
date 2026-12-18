//! Plugin pages placed in a window of their own. The window shows the app's `plugin.html`, which
//! frames the page; which plugin and page it shows is the shell's, kept from when the main
//! window opened it. Its capability (`plugin-window.json`) grants only the few commands that
//! serve that one page.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::Appearance;
use cm_proto::{ApiError, AuthState, AuthStatus, InstalledPlugins};
use serde::Deserialize;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{
    AppHandle, Manager, Runtime, Theme, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};

use super::address::is_slug;
use crate::linked_window::is_window_id;
use crate::{browser_chrome, window};

/// Labels are this, the slug, `:` and the page; after them, for a floating window, [`FLOATING`]
/// and its id, so that one opened again never meets what is left of the one before. The
/// capability `plugin-window` grants windows named so.
pub(crate) const LABEL_PREFIX: &str = "plugin-";
const FLOATING: &str = ":floating-";
pub(super) const PAGE: &str = "plugin.html";
/// A window's size when it first opens, and the least it can be made.
const SIZE: (f64, f64) = (900.0, 640.0);
const MIN_SIZE: (f64, f64) = (360.0, 280.0);
const MAX_TITLE_CHARS: usize = 120;

/// What a plugin window shows, as the main window asked for it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct WindowPage {
    /// The plugin's store id, as `plugin.uiCall` wants it.
    pub(crate) plugin: String,
    pub(crate) slug: String,
    /// The placement's `id`.
    pub(crate) page: String,
    /// The window's title, in the app's language: other people's words, shown as text.
    pub(crate) title: String,
    /// The id of the small window above all others it shows in (`floating`), which the daemon
    /// asks for and no page does.
    #[serde(skip)]
    pub(crate) floating: Option<String>,
}

impl WindowPage {
    pub(crate) fn label(&self) -> String {
        let page = format!("{LABEL_PREFIX}{}:{}", self.slug, self.page);
        match &self.floating {
            Some(id) => format!("{page}{FLOATING}{id}"),
            None => page,
        }
    }

    pub(super) fn check(&self) -> Result<(), ApiError> {
        let is_valid = is_plugin_id(&self.plugin)
            && is_slug(&self.slug)
            && is_page_id(&self.page)
            && self.floating.as_deref().is_none_or(is_window_id)
            && !self.title.trim().is_empty();
        if is_valid {
            Ok(())
        } else {
            Err(ApiError::invalid_request("not a plugin page"))
        }
    }

    fn title(&self) -> String {
        self.title
            .chars()
            .filter(|character| !character.is_control())
            .take(MAX_TITLE_CHARS)
            .collect()
    }
}

/// The slug and page a plugin window's label names.
pub(crate) fn parse_label(label: &str) -> Option<(&str, &str)> {
    let (slug, page, _) = label_parts(label)?;
    Some((slug, page))
}

/// Whether the window `label` is a plugin's floating one.
pub(crate) fn is_floating(label: &str) -> bool {
    label_parts(label).is_some_and(|(_, _, id)| id.is_some())
}

/// The slug and page, and a floating window's id.
fn label_parts(label: &str) -> Option<(&str, &str, Option<&str>)> {
    let (slug, page) = label.strip_prefix(LABEL_PREFIX)?.split_once(':')?;
    let (page, id) = match page.split_once(FLOATING) {
        Some((page, id)) => (page, Some(id)),
        None => (page, None),
    };
    let is_valid = is_slug(slug) && is_page_id(page) && id.is_none_or(is_window_id);
    is_valid.then_some((slug, page, id))
}

/// Whether the window `label` may show `slug`'s pages: the main window any plugin's, a plugin
/// window its own plugin's alone, other windows none.
pub(crate) fn may_show(label: &str, slug: &str) -> bool {
    label == window::MAIN || parse_label(label).is_some_and(|(own, _)| own == slug)
}

/// A placement's `id`: a lowercase letter, then up to 31 lowercase letters, digits or hyphens.
pub(crate) fn is_page_id(page: &str) -> bool {
    let bytes = page.as_bytes();
    (1..=32).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

/// A store id: a lowercase hyphenated UUID.
pub(crate) fn is_plugin_id(id: &str) -> bool {
    uuid::Uuid::try_parse(id).is_ok_and(|parsed| parsed.hyphenated().to_string() == id)
}

/// The plugin windows open now, by label, with their page's event feed once it subscribes;
/// and the app's appearance, which their title bars follow.
#[derive(Default)]
pub(crate) struct PluginWindows {
    open: Mutex<HashMap<String, Entry>>,
    appearance: Mutex<Option<Appearance>>,
    /// Who was signed in when last heard: nobody, someone not named yet, or someone. Unknown
    /// until the daemon first says.
    member: Mutex<Option<Option<String>>>,
}

struct Entry {
    page: WindowPage,
    feed: Option<Channel<InvokeResponseBody>>,
}

impl PluginWindows {
    pub(crate) fn page(&self, label: &str) -> Option<WindowPage> {
        self.lock().get(label).map(|entry| entry.page.clone())
    }

    /// Makes `channel` the feed of `label`'s page, replacing one from before a reload.
    pub(crate) fn attach(&self, label: &str, channel: Channel<InvokeResponseBody>) -> bool {
        match self.lock().get_mut(label) {
            Some(entry) => {
                entry.feed = Some(channel);
                true
            }
            None => false,
        }
    }

    /// Sends each page's feed what `json` makes for it, if anything; forgets feeds whose page is
    /// gone.
    pub(crate) fn send(&self, json: impl Fn(&WindowPage) -> Option<String>) {
        let mut open = self.lock();
        for entry in open.values_mut() {
            let Some(message) = json(&entry.page) else {
                continue;
            };
            let is_sent = entry
                .feed
                .as_ref()
                .is_some_and(|feed| feed.send(InvokeResponseBody::Json(message)).is_ok());
            if !is_sent {
                entry.feed = None;
            }
        }
    }

    pub(crate) fn send_to(&self, label: &str, message: String) {
        if let Some(feed) = self.lock().get(label).and_then(|entry| entry.feed.clone()) {
            let _ = feed.send(InvokeResponseBody::Json(message));
        }
    }

    pub(crate) fn labels(&self) -> Vec<String> {
        self.lock().keys().cloned().collect()
    }

    /// Follows the app's appearance in every plugin window's own parts: title bar, scroll bars.
    pub(crate) fn follow_appearance<R: Runtime>(&self, app: &AppHandle<R>, appearance: Appearance) {
        let previous = self
            .appearance
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(appearance);
        if previous == Some(appearance) {
            return;
        }
        for label in self.labels() {
            // On macOS a window's theme is the whole app's, and the floating ones are glass that
            // follows the system's (`floating`).
            if cfg!(target_os = "macos") && is_floating(&label) {
                continue;
            }
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.set_theme(theme(Some(appearance)));
            }
        }
    }

    /// Notes who `status` says is signed in; whether plugin windows have to go because of it:
    /// nobody is signed in, or someone other than before.
    pub(crate) fn follow_member(&self, status: &AuthStatus) -> bool {
        let now = match status.state {
            AuthState::SignedOut => None,
            AuthState::SignedIn => Some(status.user.as_ref().map(|user| user.id.clone())),
        };
        let mut member = self.member.lock().unwrap_or_else(PoisonError::into_inner);
        let before = std::mem::replace(&mut *member, now.clone()).flatten();
        match now {
            None => true,
            Some(Some(id)) => before.is_some_and(|before| before != id),
            // Still signed in; the daemon names whom later.
            Some(None) => {
                *member = Some(before);
                false
            }
        }
    }

    /// Notes who is signed in as the daemon answered on connecting, unless it said since.
    pub(crate) fn learn_member(&self, status: &AuthStatus) {
        let is_unknown = self
            .member
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none();
        if is_unknown {
            self.follow_member(status);
        }
    }

    /// Closes every plugin window: nothing of a plugin stays on screen once its person left. The
    /// floating ones go as the daemon stops their plugins (`floating`).
    pub(crate) fn close_all<R: Runtime>(&self, app: &AppHandle<R>) {
        for label in self.labels() {
            if is_floating(&label) {
                continue;
            }
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.destroy();
            }
            self.forget(&label);
        }
    }

    /// Titles each window again from `plugins`, which the app's language may have renamed.
    pub(crate) fn retitle<R: Runtime>(&self, app: &AppHandle<R>, plugins: &InstalledPlugins) {
        let renamed: Vec<(String, String)> = {
            let mut open = self.lock();
            open.iter_mut()
                .filter_map(|(label, entry)| {
                    let title = title_in(plugins, &entry.page)?;
                    (title != entry.page.title).then(|| {
                        entry.page.title = title;
                        (label.clone(), entry.page.title())
                    })
                })
                .collect()
        };
        for (label, title) in renamed {
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.set_title(&title);
            }
        }
    }

    fn appearance(&self) -> Option<Appearance> {
        *self
            .appearance
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Light or dark, as the app shows itself: the main window follows the system for `system`.
    #[cfg(not(target_os = "macos"))]
    pub(super) fn shown_theme<R: Runtime>(&self, app: &AppHandle<R>) -> Theme {
        theme(self.appearance())
            .or_else(|| window::main_window(app).and_then(|main| main.theme().ok()))
            .unwrap_or(Theme::Light)
    }

    /// Keeps `page`'s window, and its feed when it is open already.
    pub(super) fn insert(&self, page: WindowPage) {
        let label = page.label();
        let mut open = self.lock();
        match open.get_mut(&label) {
            Some(entry) => entry.page = page,
            None => {
                open.insert(label, Entry { page, feed: None });
            }
        }
    }

    pub(super) fn forget(&self, label: &str) {
        self.lock().remove(label);
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        // Entries are replaced whole; a panic elsewhere leaves the map sound.
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The title of `page`'s window from its plugin's entry in `plugins`, put together as the main
/// window does (`windowTitle` in `features/plugins/frame/windows.ts`): the page's title, then the
/// plugin's name.
fn title_in(plugins: &InstalledPlugins, page: &WindowPage) -> Option<String> {
    let plugin = plugins
        .plugins
        .iter()
        .find(|plugin| plugin.id == page.plugin)?;
    let placement = plugin
        .placements
        .iter()
        .find(|placement| placement.id == page.page)?;
    let shown = |text: &str| {
        let visible: String = text
            .chars()
            .filter(|character| {
                !character.is_control()
                    && !matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            .collect();
        visible.trim().to_owned()
    };
    let (title, name) = (shown(&placement.title), shown(&plugin.name));
    let whole = if title.is_empty() || title == name {
        name
    } else if name.is_empty() {
        title
    } else {
        format!("{title} – {name}")
    };
    Some(if whole.is_empty() {
        plugin.slug.clone()
    } else {
        whole
    })
}

/// A window's own theme for the app's appearance; none follows the system's.
pub(crate) fn theme(appearance: Option<Appearance>) -> Option<Theme> {
    match appearance? {
        Appearance::Light => Some(Theme::Light),
        Appearance::Dark => Some(Theme::Dark),
        Appearance::System => None,
    }
}

/// Shows `page` in its window: brought forward when open, opened otherwise.
pub(crate) fn open(app: &AppHandle<Wry>, page: WindowPage) -> Result<(), ApiError> {
    page.check()?;
    let label = page.label();
    let windows = app.state::<PluginWindows>();
    if let Some(existing) = app.get_webview_window(&label) {
        // The same page again: only the title may have changed, with the app's language.
        let _ = existing.set_title(&page.title());
        windows.insert(page);
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }
    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(PAGE.into()))
        .title(page.title())
        .inner_size(SIZE.0, SIZE.1)
        .min_inner_size(MIN_SIZE.0, MIN_SIZE.1)
        .resizable(true)
        .theme(theme(windows.appearance()))
        .focused(true);
    #[cfg(target_os = "macos")]
    let builder = builder.allow_link_preview(false);
    windows.insert(page);
    let window = builder.build().map_err(|error| {
        windows.forget(&label);
        tracing::warn!(%error, window = %label, "could not open a plugin window");
        ApiError::internal("could not open the plugin's window")
    })?;
    browser_chrome::tame(&window);
    let handle = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            handle.state::<PluginWindows>().forget(&label);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const FLOATING_LABEL: &str =
        "plugin-weather:forecast:floating-c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60";
    /// What the window's own page reads from its label too, whose tests run this list as well.
    const LABELS: &str = include_str!("../../../src/features/plugins/frame/window/labels.json");

    fn page() -> WindowPage {
        WindowPage {
            plugin: ID.to_owned(),
            slug: "weather".to_owned(),
            page: "forecast".to_owned(),
            title: "Forecast".to_owned(),
            floating: None,
        }
    }

    #[test]
    fn labels_name_the_plugin_and_the_page_as_the_windows_own_page_reads_them() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Read {
            slug: String,
            page: String,
            is_floating: bool,
        }
        #[derive(Deserialize)]
        struct Labels {
            windows: HashMap<String, Read>,
            others: Vec<String>,
        }
        let labels: Labels = serde_json::from_str(LABELS).unwrap();
        for (label, expected) in &labels.windows {
            let (slug, page) = parse_label(label).unwrap_or_else(|| panic!("{label}"));
            let read = Read {
                slug: slug.to_owned(),
                page: page.to_owned(),
                is_floating: is_floating(label),
            };
            assert_eq!(read, *expected, "{label}");
        }
        for label in &labels.others {
            assert_eq!(parse_label(label), None, "{label}");
            assert!(!is_floating(label), "{label}");
        }

        let floating = WindowPage {
            floating: Some("c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60".into()),
            ..page()
        };
        assert_eq!(floating.label(), FLOATING_LABEL);
        for given in [page().label(), floating.label()] {
            assert!(labels.windows.contains_key(&given), "{given}");
        }
    }

    #[test]
    fn a_plugin_window_shows_its_own_plugin_alone() {
        assert!(may_show("main", "weather"));
        assert!(may_show("main", "notes"));
        assert!(may_show("plugin-weather:forecast", "weather"));
        assert!(may_show(FLOATING_LABEL, "weather"));
        assert!(!may_show("plugin-weather:forecast", "notes"));
        assert!(!may_show("desktop-1", "weather"));
        assert!(!may_show("settings", "weather"));
    }

    #[test]
    fn refuses_pages_that_name_nothing_real() {
        assert!(page().check().is_ok());
        for broken in [
            WindowPage {
                plugin: "not-an-id".into(),
                ..page()
            },
            WindowPage {
                plugin: ID.to_uppercase(),
                ..page()
            },
            WindowPage {
                slug: "We".into(),
                ..page()
            },
            WindowPage {
                page: "-x".into(),
                ..page()
            },
            WindowPage {
                page: "a".repeat(33),
                ..page()
            },
            WindowPage {
                title: "  ".into(),
                ..page()
            },
            WindowPage {
                floating: Some("7 or so".into()),
                ..page()
            },
        ] {
            assert!(broken.check().is_err(), "{broken:?}");
        }
    }

    #[test]
    fn titles_are_one_line_of_bounded_length() {
        let long = WindowPage {
            title: format!("A\nB\u{7}{}", "z".repeat(500)),
            ..page()
        };
        let title = long.title();
        assert!(title.starts_with("AB"), "{title}");
        assert_eq!(title.chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn title_bars_follow_the_apps_appearance() {
        assert_eq!(theme(None), None);
        assert_eq!(theme(Some(Appearance::System)), None);
        assert_eq!(theme(Some(Appearance::Light)), Some(Theme::Light));
        assert_eq!(theme(Some(Appearance::Dark)), Some(Theme::Dark));
    }

    #[test]
    fn reopening_a_page_keeps_its_feed() {
        let windows = PluginWindows::default();
        windows.insert(page());
        assert!(windows.attach("plugin-weather:forecast", Channel::new(|_| Ok(()))));
        windows.insert(WindowPage {
            title: "Prévisions".into(),
            ..page()
        });
        let open = windows.lock();
        let entry = &open["plugin-weather:forecast"];
        assert!(entry.feed.is_some());
        assert_eq!(entry.page.title, "Prévisions");
    }

    fn status(state: AuthState, user: Option<&str>) -> AuthStatus {
        AuthStatus {
            state,
            user: user.map(|id| cm_proto::AuthUser {
                id: id.to_owned(),
                email: format!("{id}@example.com"),
                username: id.to_owned(),
                avatar: None,
            }),
            offline_since: None,
            server: cm_proto::ServerInfo {
                url: "https://example.com".to_owned(),
                turnstile_url: "https://example.com/turnstile".to_owned(),
            },
            announcements: Vec::new(),
            web_sign_in: None,
            ended: None,
        }
    }

    #[test]
    fn windows_go_when_their_person_signs_out_or_someone_else_signs_in() {
        let windows = PluginWindows::default();
        assert!(!windows.follow_member(&status(AuthState::SignedIn, Some("ada"))));
        // The server out of reach, or anything else in the status changing: they stay.
        let mut offline = status(AuthState::SignedIn, Some("ada"));
        offline.offline_since = Some(jiff::Timestamp::UNIX_EPOCH);
        assert!(!windows.follow_member(&offline));
        assert!(!windows.follow_member(&status(AuthState::SignedIn, None)));
        assert!(windows.follow_member(&status(AuthState::SignedIn, Some("bob"))));
        assert!(windows.follow_member(&status(AuthState::SignedOut, None)));
        assert!(!windows.follow_member(&status(AuthState::SignedIn, Some("ada"))));

        // What the daemon answered on connecting counts only until it says otherwise.
        let windows = PluginWindows::default();
        windows.learn_member(&status(AuthState::SignedIn, Some("ada")));
        windows.learn_member(&status(AuthState::SignedIn, Some("bob")));
        assert!(windows.follow_member(&status(AuthState::SignedIn, Some("bob"))));
    }

    fn plugins(name: &str, page_title: &str) -> InstalledPlugins {
        serde_json::from_value(serde_json::json!({
            "plugins": [{
                "id": ID, "slug": "weather", "name": name, "version": "1.2.0", "build": 1,
                "kind": "app", "native": false, "tier": "partner", "enabled": true,
                "state": "running", "accounts": [], "abilities": {"sees": [], "does": [], "connects": []},
                "placements": [{
                    "id": "forecast", "place": "window", "entry": "ui/index.html",
                    "title": page_title
                }],
                "maintenance": false,
                "installedAt": "2026-12-12T08:00:00Z", "updatedAt": "2026-12-12T08:00:00Z"
            }],
            "removed": [],
            "autoUpdate": true
        }))
        .unwrap()
    }

    #[test]
    fn titles_follow_the_names_the_app_shows() {
        assert_eq!(
            title_in(&plugins("天气小帮手", "预报"), &page()).as_deref(),
            Some("预报 – 天气小帮手")
        );
        assert_eq!(
            title_in(&plugins("Weather", "\u{202e}Weather "), &page()).as_deref(),
            Some("Weather")
        );
        assert_eq!(
            title_in(&plugins(" ", "\u{7}"), &page()).as_deref(),
            Some("weather")
        );
        let other = WindowPage {
            page: "radar".into(),
            ..page()
        };
        assert_eq!(title_in(&plugins("Weather", "Forecast"), &other), None);
    }

    #[test]
    fn reads_what_the_main_window_sends() {
        let page: WindowPage = serde_json::from_value(serde_json::json!({
            "plugin": ID,
            "slug": "weather",
            "page": "forecast",
            "title": "Forecast",
        }))
        .unwrap();
        assert_eq!(page.floating, None);
        for field in ["label", "floating"] {
            let mut picky = serde_json::json!({
                "plugin": ID, "slug": "weather", "page": "forecast", "title": "x",
            });
            picky[field] = "c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60".into();
            assert!(
                serde_json::from_value::<WindowPage>(picky).is_err(),
                "no field picks the label"
            );
        }
    }
}
