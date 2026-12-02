//! Each account's Dock or taskbar icon: Claude Desktop's icon from its Linux with the account's
//! badge (`icon`). Linux's icon is kept in the cache folder (`desktop-icons/<account>.png`,
//! decoded and checked before it is written) so the next launch shows it at once; until Linux
//! first sends it, a fallback drawn here stands in. The account's name, colour and picture come
//! from the daemon, and again whenever the account changes; whether the badge shows at all is a
//! preference (`desktopIconAvatar`).
//!
//! macOS: the desktop helper's Dock icon (a composed PNG kept as `<account>-dock.png`).
//! Windows: each of the account's windows (`native::taskbar`), and an `.ico` for a pinned
//! taskbar icon.

mod look;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::InstanceId;
use image::RgbaImage;
use tauri::{AppHandle, Manager};

use self::look::fetch_look;
use super::icon::{self, AccountLook};
use cm_proto::Event;

use crate::link::{DaemonLink, LinkEvent};

/// The Dock draws icons up to 256 points; at twice that the badge stays sharp on Retina.
#[cfg(target_os = "macos")]
const DOCK_SIDE: u32 = 512;

/// What is known of each account's icon in this process.
#[derive(Default)]
pub(crate) struct DesktopIcons {
    known: Mutex<HashMap<InstanceId, Known>>,
    /// Whether icons show the avatar, as last heard.
    has_badge: Mutex<Option<bool>>,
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
    fn get(&self, instance: InstanceId) -> Option<Known> {
        self.lock().get(&instance).cloned()
    }

    fn set(&self, instance: InstanceId, known: Known) {
        self.lock().insert(instance, known);
    }

    /// Whether what was last heard of the preference changed with `has_badge`.
    fn badge_changed(&self, has_badge: bool) -> bool {
        let mut heard = self
            .has_badge
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        heard
            .replace(has_badge)
            .is_some_and(|before| before != has_badge)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<InstanceId, Known>> {
        // Entries are replaced whole.
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shows the Dock icon kept from the last run at once, before anything is asked of the daemon.
#[cfg(target_os = "macos")]
pub(crate) fn show_cached(_app: &AppHandle, instance: InstanceId) {
    let Some(path) = file(instance, "-dock.png") else {
        return;
    };
    if let Ok(png) = std::fs::read(path)
        && icon::decode_guest_icon(&png).is_ok()
    {
        super::helper::show_dock_icon(&png);
    }
}

/// Draws the account's icon again from its current name, colour and picture.
pub(crate) fn refresh(app: &AppHandle, instance: InstanceId) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let base = match cached_base(instance).await {
            Some(base) => Some(Arc::new(base)),
            None => known(&app, instance).and_then(|known| known.base),
        };
        update(&app, instance, base).await;
    });
}

/// Linux sent Claude Desktop's icon (untrusted): checked, kept for the next launch, shown.
pub(crate) fn received(app: &AppHandle, instance: InstanceId, png: Vec<u8>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let checked = tokio::task::spawn_blocking(move || {
            let base = icon::decode_guest_icon(&png)?;
            // Kept as it came, now that it decodes within the limits.
            if let Some(path) = file(instance, ".png") {
                write_private(&path, &png);
            }
            Ok::<_, icon::IconError>(base)
        })
        .await;
        match checked {
            Ok(Ok(base)) => update(&app, instance, Some(Arc::new(base))).await,
            Ok(Err(error)) => {
                tracing::info!(%error, "Claude Desktop's icon from Linux was refused");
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
    let known = known(app, instance);
    windows::dress_now(instance, known.as_ref(), window);
    if known.is_none() {
        refresh(app, instance);
    }
}

/// Windows: an account's desktop app opens; its icon is drawn while Linux starts, ready for
/// the first window.
#[cfg(windows)]
pub(crate) fn prepare(app: &AppHandle, instance: InstanceId) {
    if known(app, instance).is_none() {
        refresh(app, instance);
    }
}

/// Follows the daemon: icons drawn while it was away, accounts renamed, recoloured or given
/// another picture, and all of them once the avatar goes off or on, are drawn again. Add before
/// the link starts.
pub(crate) fn follow(app: &AppHandle, link: &DaemonLink) {
    let app = app.clone();
    link.add_listener(move |event| {
        let changed: Vec<InstanceId> = match event {
            LinkEvent::Connected(_) => app
                .try_state::<DesktopIcons>()
                .map(|icons| icons.lock().keys().copied().collect())
                .unwrap_or_default(),
            LinkEvent::Daemon(Event::InstanceChanged(view)) => app
                .try_state::<DesktopIcons>()
                .filter(|icons| icons.get(view.instance.id).is_some())
                .map(|_| vec![view.instance.id])
                .unwrap_or_default(),
            LinkEvent::Daemon(Event::Snapshot(snapshot)) => {
                badge_heard(&app, snapshot.preferences.desktop_icon_avatar)
            }
            LinkEvent::Daemon(Event::PrefsChanged(preferences)) => {
                badge_heard(&app, preferences.desktop_icon_avatar)
            }
            _ => Vec::new(),
        };
        for instance in changed {
            refresh(&app, instance);
        }
    });
}

/// The icons to draw again as `has_badge` came from the daemon: every one known here once it
/// differs. The Dock icons kept for the next launch show what it was, so they go.
fn badge_heard(app: &AppHandle, has_badge: bool) -> Vec<InstanceId> {
    let Some(icons) = app.try_state::<DesktopIcons>() else {
        return Vec::new();
    };
    if !icons.badge_changed(has_badge) {
        return Vec::new();
    }
    #[cfg(target_os = "macos")]
    forget_dock_icons();
    icons.lock().keys().copied().collect()
}

/// Removes every account's kept Dock icon.
#[cfg(target_os = "macos")]
fn forget_dock_icons() {
    let Some(entries) = folder().and_then(|folder| std::fs::read_dir(folder).ok()) else {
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

fn known(app: &AppHandle, instance: InstanceId) -> Option<Known> {
    app.try_state::<DesktopIcons>()?.get(instance)
}

/// Composes the account's icon over `base` (or the fallback) and puts it where it shows.
async fn update(app: &AppHandle, instance: InstanceId, base: Option<Arc<RgbaImage>>) {
    let Some(link) = app
        .try_state::<DaemonLink>()
        .map(|link| link.inner().clone())
    else {
        return;
    };
    let look = match fetch_look(&link, instance).await {
        Some(look) => Arc::new(look),
        // The daemon is away: the last look known, or a plain badge until it answers.
        None => match known(app, instance) {
            Some(known) => known.look,
            None => Arc::new(AccountLook {
                name: String::new(),
                color: cm_model::Color::Graphite,
                picture: None,
                has_badge: true,
            }),
        },
    };
    let composing = (Arc::clone(&look), base.clone());
    let composed = tokio::task::spawn_blocking(move || {
        compose(instance, &composing.0, composing.1.as_deref())
    })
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
        icons.set(instance, known.clone());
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
    #[cfg(windows)]
    {
        let windows: Vec<tauri::WebviewWindow> = app
            .try_state::<super::DesktopSessions>()
            .map(|sessions| sessions.labels_of(instance))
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

struct Composed {
    /// macOS: the Dock icon, also kept for the next launch.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    dock: Option<Vec<u8>>,
    ico: Option<PathBuf>,
}

/// The platform's files for the account's icon, written to the cache folder.
fn compose(instance: InstanceId, look: &AccountLook, base: Option<&RgbaImage>) -> Composed {
    #[cfg(target_os = "macos")]
    {
        let dock = icon::encode_png(&icon::compose(base, look, DOCK_SIDE)).ok();
        if let (Some(png), Some(path)) = (&dock, file(instance, "-dock.png")) {
            write_private(&path, png);
        }
        Composed { dock, ico: None }
    }
    #[cfg(windows)]
    {
        let ico = icon::encode_ico(base, look).ok().and_then(|bytes| {
            let path = file(instance, ".ico")?;
            write_private(&path, &bytes).then_some(path)
        });
        Composed { dock: None, ico }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (instance, look, base);
        Composed {
            dock: None,
            ico: None,
        }
    }
}

/// Linux's icon kept from an earlier session, checked again (the cache is only a cache).
async fn cached_base(instance: InstanceId) -> Option<RgbaImage> {
    let path = file(instance, ".png")?;
    tokio::task::spawn_blocking(move || {
        let png = std::fs::read(path).ok()?;
        icon::decode_guest_icon(&png).ok()
    })
    .await
    .ok()
    .flatten()
}

/// `<cache>/desktop-icons/<account><suffix>`.
fn file(instance: InstanceId, suffix: &str) -> Option<PathBuf> {
    Some(folder()?.join(format!("{}{suffix}", instance.as_uuid().simple())))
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
        let draw = |side: u32| icon::compose(known.base.as_deref(), &known.look, side);
        if let Err(error) = taskbar::set_window_icon(window, &draw) {
            tracing::debug!(%error, "could not give a desktop window its icon");
        }
    }
}
