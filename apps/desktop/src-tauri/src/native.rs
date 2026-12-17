//! Native pieces that follow the daemon: the menus' language, the menu bar extra, the Dock
//! icon, and system notifications. Link events update a small model here; menu changes then
//! run on the main thread, in order.

use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::{Language, LanguagePreference};
use tauri::{AppHandle, Manager, Runtime};

use crate::link::LinkEvent;
use crate::operated::Operated;
use crate::tray::{OperatorRow, TrayModel};
use crate::{dock, menu, system_notice, tray};

pub(crate) struct NativeState {
    inner: Mutex<Inner>,
    /// A self-test leaves the menu bar extra to the app the person uses.
    has_tray: bool,
    /// Only the installed app, never a self-test, posts system notifications.
    can_notify: bool,
}

struct Inner {
    language: Language,
    tray: TrayModel,
}

impl NativeState {
    pub(crate) fn new(is_self_test: bool) -> Self {
        Self {
            inner: Mutex::new(Inner {
                language: system_language(LanguagePreference::System),
                tray: TrayModel::new(),
            }),
            has_tray: !is_self_test,
            can_notify: system_notice::is_available(is_self_test),
        }
    }

    /// For a linked window, which follows no daemon: in `language`, with neither a menu bar
    /// extra nor notifications.
    pub(crate) fn quiet(language: Language) -> Self {
        Self {
            inner: Mutex::new(Inner {
                language,
                tray: TrayModel::new(),
            }),
            has_tray: false,
            can_notify: false,
        }
    }

    pub(crate) fn language(&self) -> Language {
        self.lock().language
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn can_notify(&self) -> bool {
        self.can_notify
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Both fields are replaced whole, so a panic elsewhere can't leave them half-written.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a link event changed on screen; each one includes those before it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Update {
    Nothing,
    Dock,
    Tray,
    Everything,
}

pub(crate) fn on_link_event<R: Runtime>(app: &AppHandle<R>, event: LinkEvent<'_>) {
    let state = app.state::<NativeState>();
    let update = {
        let mut inner = state.lock();
        let previous_language = inner.language;
        let is_tray_changed = match event {
            LinkEvent::Connected(welcome) => {
                inner.language = welcome.language;
                set_connected(&mut inner.tray, true)
            }
            LinkEvent::Disconnected => set_connected(&mut inner.tray, false),
            LinkEvent::Daemon(event) => {
                let is_changed = inner.tray.apply(event);
                if let Some(preference) = inner.tray.language {
                    inner.language = system_language(preference);
                }
                is_changed
            }
        };
        if inner.language != previous_language {
            Update::Everything
        } else if is_tray_changed {
            Update::Tray
        } else {
            Update::Nothing
        }
    };
    // Learned whatever else changed; every refresh ends with the Dock icon.
    let is_dock_changed = dock::follow(app, event);
    let update = match update {
        Update::Nothing if is_dock_changed => Update::Dock,
        update => update,
    };
    if update != Update::Nothing {
        refresh(app, update);
    }
    if let LinkEvent::Daemon(event) = event
        && state.can_notify
        && let Some(note) = system_notice::note_for(event, state.language())
    {
        system_notice::show(note);
    }
}

/// Rebuilds the menu bar extra, as when the app leaves or rejoins the Dock.
#[cfg(target_os = "macos")]
pub(crate) fn refresh_menu_bar_extra<R: Runtime>(app: &AppHandle<R>) {
    refresh(app, Update::Tray);
}

/// How many tasks need the person in 協作, which the menu bar extra shows while the Dock icon is
/// hidden.
pub(crate) fn set_unseen<R: Runtime>(app: &AppHandle<R>, count: u32) {
    let Some(state) = app.try_state::<NativeState>() else {
        return;
    };
    let is_changed = {
        let mut inner = state.lock();
        std::mem::replace(&mut inner.tray.unseen, count) != count
    };
    if is_changed {
        refresh(app, Update::Tray);
    }
}

/// Has the menu bar extra say who else operates this computer, for as long as someone does.
pub(crate) fn follow_operator<R: Runtime>(app: &AppHandle<R>) {
    let Some(mut operator) = app.try_state::<Operated>().map(|operated| operated.watch()) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while operator.changed().await.is_ok() {
            let row = operator.borrow_and_update().as_deref().map(OperatorRow::of);
            set_operator(&app, row);
        }
    });
}

fn set_operator<R: Runtime>(app: &AppHandle<R>, operator: Option<OperatorRow>) {
    let Some(state) = app.try_state::<NativeState>() else {
        return;
    };
    let is_changed = {
        let mut inner = state.lock();
        std::mem::replace(&mut inner.tray.operator, operator.clone()) != operator
    };
    if is_changed {
        refresh(app, Update::Tray);
    }
}

/// Every chat host, as listed after a snapshot, for the extra's row about phones at terminals.
pub(crate) fn take_chat_hosts<R: Runtime>(app: &AppHandle<R>, hosts: &[cm_proto::ChatHost]) {
    let Some(state) = app.try_state::<NativeState>() else {
        return;
    };
    let is_changed = {
        let mut inner = state.lock();
        let before = inner.tray.phone_terminals.clone();
        inner.tray.phone_terminals.take(hosts);
        inner.tray.phone_terminals != before
    };
    if is_changed {
        refresh(app, Update::Tray);
    }
}

/// Rebuilds the menu bar extra, and the menu bar too when the language changed; then the Dock
/// icon follows, since the extra may have come or gone.
fn refresh<R: Runtime>(app: &AppHandle<R>, update: Update) {
    let handle = app.clone();
    let scheduled = app.run_on_main_thread(move || {
        let Some(state) = handle.try_state::<NativeState>() else {
            return;
        };
        let (model, language) = {
            let inner = state.lock();
            (inner.tray.clone(), inner.language)
        };
        if update == Update::Everything
            && let Err(error) = menu::install(&handle, language)
        {
            tracing::warn!(%error, "could not replace the menu bar");
        }
        if matches!(update, Update::Tray | Update::Everything)
            && state.has_tray
            && let Err(error) = tray::sync(&handle, &model, language)
        {
            tracing::warn!(%error, "could not update the menu bar extra");
        }
        dock::refresh(&handle);
    });
    if let Err(error) = scheduled {
        tracing::warn!(%error, "could not schedule a menu update");
    }
}

fn set_connected(model: &mut TrayModel, is_connected: bool) -> bool {
    let is_changed = model.is_connected != is_connected;
    model.is_connected = is_connected;
    is_changed
}

pub(crate) fn system_language(preference: LanguagePreference) -> Language {
    preference.resolve(sys_locale::get_locale().as_deref())
}
