//! Each account's Dock or taskbar icon: the app's own icon (Claude Desktop's, or Google
//! Chrome's) from its Linux with the account's badge (`icon`). Linux's icon is kept in the cache
//! folder (`desktop-icons/<account>.png`, or `<account>-chrome.png`, decoded and checked before
//! it is written) so the next launch shows it at once; until Linux first sends it, a fallback
//! drawn here stands in. The account's name, colour and picture come
//! from the daemon, and again whenever the account changes; whether the badge shows is a matter
//! of preferences, for all accounts (`desktopIconAvatar`) and for each
//! (`desktopIconAvatarHidden`).
//!
//! macOS: the desktop helper's Dock icon (a composed PNG kept as `<account>-dock.png`, or
//! `<account>-chrome-dock.png`).
//! Windows: each of the account's windows (`native::taskbar`), and an `.ico` for a pinned
//! taskbar icon.

mod look;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::{DesktopApp, InstanceId, Preferences};
use image::RgbaImage;
use tauri::{AppHandle, Manager};

use self::look::fetch_look;
use super::icon::{self, AccountLook};
use super::status::AppKey;
use cm_proto::Event;

use crate::link::{DaemonLink, LinkEvent};

/// The Dock draws icons up to 256 points; at twice that the badge stays sharp on Retina.
#[cfg(target_os = "macos")]
const DOCK_SIDE: u32 = 512;

/// What is known of each app's icon in this process.
#[derive(Default)]
pub(crate) struct DesktopIcons {
    known: Mutex<HashMap<AppKey, Known>>,
    /// Which icons show the avatar, as last heard.
    badges: Mutex<Option<Badges>>,
}

/// What the preferences say of the avatar on icons.
#[derive(Clone)]
struct Badges {
    /// `desktopIconAvatar`: off, no icon has one.
    is_on: bool,
    /// `desktopIconAvatarHidden`.
    hidden: BTreeSet<InstanceId>,
}

impl Badges {
    fn of(preferences: &Preferences) -> Self {
        Self {
            is_on: preferences.desktop_icon_avatar,
            hidden: preferences.desktop_icon_avatar_hidden.clone(),
        }
    }

    fn shows(&self, instance: InstanceId) -> bool {
        self.is_on && !self.hidden.contains(&instance)
    }
}

/// Whose icons came to show the avatar differently.
#[derive(Debug, PartialEq, Eq)]
enum BadgeChange {
    Nobody,
    Everyone,
    Accounts(BTreeSet<InstanceId>),
}

impl BadgeChange {
    fn includes(&self, instance: InstanceId) -> bool {
        match self {
            Self::Nobody => false,
            Self::Everyone => true,
            Self::Accounts(accounts) => accounts.contains(&instance),
        }
    }
}

#[derive(Clone)]
struct Known {
    look: Arc<AccountLook>,
    base: Option<Arc<RgbaImage>>,
    /// Windows: the composed `.ico` on disk, for a pinned taskbar icon.
    #[cfg_attr(not(windows), allow(dead_code))]
    ico: Option<PathBuf>,
}

impl DesktopIcons {
    fn get(&self, key: AppKey) -> Option<Known> {
        self.lock().get(&key).cloned()
    }

    fn set(&self, key: AppKey, known: Known) {
        self.lock().insert(key, known);
    }

    /// The account's icons known here.
    fn of(&self, instance: InstanceId) -> Vec<AppKey> {
        self.lock()
            .keys()
            .filter(|key| key.instance == instance)
            .copied()
            .collect()
    }

    /// Takes in what was heard of the preferences; says whose icons it changes. The first
    /// heard changes nobody's: icons are drawn from what the daemon says then.
    fn hear(&self, badges: Badges) -> BadgeChange {
        let mut heard = self.badges();
        let Some(before) = heard.replace(badges.clone()) else {
            return BadgeChange::Nobody;
        };
        if before.is_on != badges.is_on {
            return BadgeChange::Everyone;
        }
        // With every avatar off, an account's own switch changes no icon.
        let accounts: BTreeSet<InstanceId> = before
            .hidden
            .symmetric_difference(&badges.hidden)
            .copied()
            .collect();
        if !badges.is_on || accounts.is_empty() {
            return BadgeChange::Nobody;
        }
        BadgeChange::Accounts(accounts)
    }

    /// Whether the account's icons show the avatar, as last heard; they do until told.
    fn shows_badge(&self, instance: InstanceId) -> bool {
        self.badges()
            .as_ref()
            .is_none_or(|badges| badges.shows(instance))
    }

    fn badges(&self) -> MutexGuard<'_, Option<Badges>> {
        // Replaced whole.
        self.badges.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<AppKey, Known>> {
        // Entries are replaced whole.
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shows the Dock icon kept from the last run at once, before anything is asked of the daemon.
#[cfg(target_os = "macos")]
pub(crate) fn show_cached(_app: &AppHandle, key: AppKey) {
    let Some(path) = file(key, "-dock.png") else {
        return;
    };
    if let Ok(png) = std::fs::read(path)
        && icon::decode_guest_icon(&png).is_ok()
    {
        super::helper::show_dock_icon(&png);
    }
}

/// Draws the app's icon again from the account's current name, colour and picture.
pub(crate) fn refresh(app: &AppHandle, key: AppKey) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let base = match cached_base(key).await {
            Some(base) => Some(Arc::new(base)),
            None => known(&app, key).and_then(|known| known.base),
        };
        update(&app, key, base).await;
    });
}

/// Linux sent the app's icon (untrusted): checked, kept for the next launch, shown.
pub(crate) fn received(app: &AppHandle, key: AppKey, png: Vec<u8>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let checked = tokio::task::spawn_blocking(move || {
            let base = icon::decode_guest_icon(&png)?;
            // Kept as it came, now that it decodes within the limits.
            if let Some(path) = file(key, ".png") {
                write_private(&path, &png);
            }
            Ok::<_, icon::IconError>(base)
        })
        .await;
        match checked {
            Ok(Ok(base)) => update(&app, key, Some(Arc::new(base))).await,
            Ok(Err(error)) => {
                tracing::info!(%error, "the desktop app's icon from Linux was refused");
            }
            Err(_) => {}
        }
    });
}

/// Windows, on the main thread, before the window shows: its taskbar group and icon, so it
/// never appears under Claude Manager's. Not known yet: a group of its own named Claude, and
/// the rest follows when it is drawn.
#[cfg(windows)]
pub(crate) fn dress_window_now(
    app: &AppHandle,
    instance: InstanceId,
    window: &tauri::WebviewWindow,
) {
    let key = AppKey::claude(instance);
    let known = known(app, key);
    windows::dress_now(instance, known.as_ref(), window);
    if known.is_none() {
        refresh(app, key);
    }
}

/// Windows: an account's desktop app opens; its icon is drawn while Linux starts, ready for
/// the first window.
#[cfg(windows)]
pub(crate) fn prepare(app: &AppHandle, instance: InstanceId) {
    let key = AppKey::claude(instance);
    if known(app, key).is_none() {
        refresh(app, key);
    }
}

/// Follows the daemon: icons drawn while it was away, accounts renamed, recoloured or given
/// another picture, and those whose avatar goes off or on, are drawn again. Add before the link
/// starts.
pub(crate) fn follow(app: &AppHandle, link: &DaemonLink) {
    let app = app.clone();
    link.add_listener(move |event| {
        let changed: Vec<AppKey> = match event {
            LinkEvent::Connected(_) => app
                .try_state::<DesktopIcons>()
                .map(|icons| icons.lock().keys().copied().collect())
                .unwrap_or_default(),
            LinkEvent::Daemon(Event::InstanceChanged(view)) => app
                .try_state::<DesktopIcons>()
                .map(|icons| icons.of(view.instance.id))
                .unwrap_or_default(),
            LinkEvent::Daemon(Event::Snapshot(snapshot)) => {
                badges_heard(&app, &snapshot.preferences)
            }
            LinkEvent::Daemon(Event::PrefsChanged(preferences)) => badges_heard(&app, preferences),
            _ => Vec::new(),
        };
        for key in changed {
            refresh(&app, key);
        }
    });
}

/// The icons to draw again as `preferences` came from the daemon: those known here of the
/// accounts whose avatar went off or on. The Dock icons kept for their next launch show what it
/// was, so they go.
fn badges_heard(app: &AppHandle, preferences: &Preferences) -> Vec<AppKey> {
    let Some(icons) = app.try_state::<DesktopIcons>() else {
        return Vec::new();
    };
    let change = icons.hear(Badges::of(preferences));
    if change == BadgeChange::Nobody {
        return Vec::new();
    }
    #[cfg(target_os = "macos")]
    if let Some(folder) = folder() {
        forget_dock_icons(&folder, &change);
    }
    icons
        .lock()
        .keys()
        .filter(|key| change.includes(key.instance))
        .copied()
        .collect()
}

/// Removes the kept Dock icons `change` made stale: those of its accounts, for either app.
#[cfg(target_os = "macos")]
fn forget_dock_icons(folder: &std::path::Path, change: &BadgeChange) {
    match change {
        BadgeChange::Nobody => {}
        BadgeChange::Everyone => {
            let Ok(entries) = std::fs::read_dir(folder) else {
                return;
            };
            for entry in entries.flatten() {
                if entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.ends_with("-dock.png"))
                {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        BadgeChange::Accounts(accounts) => {
            for &instance in accounts {
                for app in [DesktopApp::Claude, DesktopApp::Chrome] {
                    let name = file_name(AppKey::new(instance, app), "-dock.png");
                    let _ = std::fs::remove_file(folder.join(name));
                }
            }
        }
    }
}

fn known(app: &AppHandle, key: AppKey) -> Option<Known> {
    app.try_state::<DesktopIcons>()?.get(key)
}

/// Composes the app's icon over `base` (or the fallback) and puts it where it shows.
async fn update(app: &AppHandle, key: AppKey, base: Option<Arc<RgbaImage>>) {
    let Some(link) = app
        .try_state::<DaemonLink>()
        .map(|link| link.inner().clone())
    else {
        return;
    };
    let look = match fetch_look(&link, key.instance).await {
        Some(look) => Arc::new(look),
        // The daemon is away: the last look known, or a plain badge until it answers.
        None => match known(app, key) {
            Some(known) => known.look,
            None => Arc::new(AccountLook {
                name: String::new(),
                color: cm_model::Color::Graphite,
                picture: None,
                has_badge: app
                    .try_state::<DesktopIcons>()
                    .is_none_or(|icons| icons.shows_badge(key.instance)),
            }),
        },
    };
    let composing = (Arc::clone(&look), base.clone());
    let composed =
        tokio::task::spawn_blocking(move || compose(key, &composing.0, composing.1.as_deref()))
            .await;
    let Ok(composed) = composed else {
        return;
    };
    let known = Known {
        look,
        base,
        ico: composed.ico,
    };
    if let Some(icons) = app.try_state::<DesktopIcons>() {
        icons.set(key, known.clone());
    }
    // Only a desktop helper's Dock icon is the account's; Claude Manager keeps its own.
    #[cfg(target_os = "macos")]
    if let Some(png) = composed.dock
        && app.try_state::<Arc<super::helper::HelperHost>>().is_some()
    {
        let _ = app.run_on_main_thread(move || {
            super::helper::show_dock_icon(&png);
        });
    }
    // Only Claude Desktop's windows are dressed: Google Chrome is macOS only.
    #[cfg(windows)]
    {
        if key.app.is_claude() {
            let instance = key.instance;
            let windows: Vec<tauri::WebviewWindow> = app
                .try_state::<super::DesktopSessions>()
                .map(|sessions| sessions.labels_of(key))
                .unwrap_or_default()
                .iter()
                .filter_map(|label| app.get_webview_window(label))
                .collect();
            let _ = app.run_on_main_thread(move || {
                for window in &windows {
                    windows::dress_now(instance, Some(&known), window);
                }
            });
        }
    }
}

struct Composed {
    /// macOS: the Dock icon, also kept for the next launch.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    dock: Option<Vec<u8>>,
    ico: Option<PathBuf>,
}

/// The platform's files for the app's icon, written to the cache folder.
fn compose(key: AppKey, look: &AccountLook, base: Option<&RgbaImage>) -> Composed {
    #[cfg(target_os = "macos")]
    {
        let dock = icon::encode_png(&icon::compose(key.app, base, look, DOCK_SIDE)).ok();
        if let (Some(png), Some(path)) = (&dock, file(key, "-dock.png")) {
            write_private(&path, png);
        }
        Composed { dock, ico: None }
    }
    #[cfg(windows)]
    {
        let ico = icon::encode_ico(base, look).ok().and_then(|bytes| {
            let path = file(key, ".ico")?;
            write_private(&path, &bytes).then_some(path)
        });
        Composed { dock: None, ico }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (key, look, base);
        Composed {
            dock: None,
            ico: None,
        }
    }
}

/// Linux's icon kept from an earlier session, checked again (the cache is only a cache).
async fn cached_base(key: AppKey) -> Option<RgbaImage> {
    let path = file(key, ".png")?;
    tokio::task::spawn_blocking(move || {
        let png = std::fs::read(path).ok()?;
        icon::decode_guest_icon(&png).ok()
    })
    .await
    .ok()
    .flatten()
}

/// `<cache>/desktop-icons/<name>`.
fn file(key: AppKey, suffix: &str) -> Option<PathBuf> {
    Some(folder()?.join(file_name(key, suffix)))
}

/// `<account><suffix>`; Google Chrome's files say so.
fn file_name(key: AppKey, suffix: &str) -> String {
    let app = match key.app {
        DesktopApp::Claude => "",
        DesktopApp::Chrome => "-chrome",
    };
    format!("{}{app}{suffix}", key.instance.as_uuid().simple())
}

/// `<cache>/desktop-icons`, made private first.
fn folder() -> Option<PathBuf> {
    let folder = cm_client::Paths::from_env()
        .ok()?
        .cache_dir()
        .join("desktop-icons");
    if let Err(error) = cm_platform::create_private_dir(&folder) {
        tracing::debug!(%error, "no folder for desktop icons");
        return None;
    }
    Some(folder)
}

/// Replaces `path` whole through a temporary file beside it.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> bool {
    let temporary = path.with_extension("partial");
    let written =
        std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        tracing::debug!(%error, "could not keep a desktop icon");
        return false;
    }
    true
}

#[cfg(windows)]
mod windows {
    use cm_model::InstanceId;
    use tauri::WebviewWindow;

    use super::Known;
    use crate::desktop::icon;
    use crate::desktop::native::taskbar::{self, TaskbarIdentity};

    /// The account's taskbar group, and its icon once known, on `window`. On the main thread.
    pub(super) fn dress_now(instance: InstanceId, known: Option<&Known>, window: &WebviewWindow) {
        let profile = cm_client::Paths::from_env()
            .map(|paths| paths.profile())
            .unwrap_or(cm_model::Profile::Prod);
        let name = known.map_or("", |known| known.look.name.as_str());
        let ico = known.and_then(|known| known.ico.as_deref());
        match TaskbarIdentity::new(profile, instance, name, ico) {
            Ok(identity) => {
                if let Err(error) = taskbar::apply(window, &identity) {
                    tracing::debug!(%error, "could not give a desktop window its taskbar group");
                }
            }
            Err(error) => tracing::debug!(%error, "no taskbar group for the desktop app"),
        }
        let Some(known) = known else {
            return;
        };
        let draw = |side: u32| {
            icon::compose(
                cm_model::DesktopApp::Claude,
                known.base.as_deref(),
                &known.look,
                side,
            )
        };
        if let Err(error) = taskbar::set_window_icon(window, &draw) {
            tracing::debug!(%error, "could not give a desktop window its icon");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_app_keeps_icons_of_its_own() {
        let instance = InstanceId::generate();
        let id = instance.as_uuid().simple().to_string();
        let claude = AppKey::claude(instance);
        let chrome = AppKey::new(instance, DesktopApp::Chrome);
        assert_eq!(file_name(claude, ".png"), format!("{id}.png"), "as before");
        assert_eq!(file_name(chrome, ".png"), format!("{id}-chrome.png"));
        // Both go when the badge preference changes (`forget_dock_icons`).
        assert!(file_name(chrome, "-dock.png").ends_with("-dock.png"));
    }

    fn badges(is_on: bool, hidden: &[InstanceId]) -> Badges {
        Badges {
            is_on,
            hidden: hidden.iter().copied().collect(),
        }
    }

    #[test]
    fn only_icons_whose_avatar_went_off_or_on_are_drawn_again() {
        let (one, other) = (InstanceId::generate(), InstanceId::generate());
        let icons = DesktopIcons::default();
        assert!(icons.shows_badge(one), "until told");
        assert_eq!(icons.hear(badges(true, &[])), BadgeChange::Nobody);
        assert_eq!(
            icons.hear(badges(true, &[one])),
            BadgeChange::Accounts([one].into())
        );
        assert!(!icons.shows_badge(one) && icons.shows_badge(other));
        assert_eq!(icons.hear(badges(true, &[one])), BadgeChange::Nobody);
        assert_eq!(
            icons.hear(badges(true, &[other])),
            BadgeChange::Accounts([one, other].into())
        );
        assert_eq!(icons.hear(badges(false, &[other])), BadgeChange::Everyone);
        // With every avatar off, an account's own switch changes no icon.
        assert_eq!(icons.hear(badges(false, &[])), BadgeChange::Nobody);
        assert_eq!(icons.hear(badges(true, &[])), BadgeChange::Everyone);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn drops_the_kept_dock_icons_of_both_apps_of_the_accounts_that_changed() {
        let folder = tempfile::tempdir().unwrap();
        let (one, other) = (InstanceId::generate(), InstanceId::generate());
        let keep = |instance, app, suffix| {
            let path = folder
                .path()
                .join(file_name(AppKey::new(instance, app), suffix));
            std::fs::write(&path, b"icon").unwrap();
            path
        };
        let claude = keep(one, DesktopApp::Claude, "-dock.png");
        let chrome = keep(one, DesktopApp::Chrome, "-dock.png");
        let base = keep(one, DesktopApp::Claude, ".png");
        let others = keep(other, DesktopApp::Chrome, "-dock.png");

        forget_dock_icons(folder.path(), &BadgeChange::Accounts([one].into()));
        assert!(!claude.exists() && !chrome.exists());
        assert!(base.exists() && others.exists());
        forget_dock_icons(folder.path(), &BadgeChange::Everyone);
        assert!(!others.exists() && base.exists());
    }
}
