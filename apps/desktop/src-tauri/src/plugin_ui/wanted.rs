//! The windows the daemon wants open for plugins (`plugin.windows`): linked windows, whose
//! program starts here, and floating ones. The daemon's list is whole each time, and asked for
//! after every snapshot: those come with a new connection, and where events were missed.

use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::method::PluginWindowsGet;
use cm_proto::{Event, PluginWindows};
use tauri::{AppHandle, Wry};

use super::floating;
use crate::link::{DaemonLink, LinkEvent};
use crate::linked_window::parent;

/// Add before the link starts. Another computer's plugins open nothing here.
pub(crate) fn follow(app: &AppHandle<Wry>, link: &DaemonLink) {
    if link.is_remote() {
        return;
    }
    let app = app.clone();
    let asking = link.clone();
    // How many lists came as events: an answer asked for before one is older than it.
    let heard = Arc::new(Mutex::new(0_u64));
    link.add_listener(move |event| match event {
        LinkEvent::Daemon(Event::Snapshot(_)) => {
            let (app, link, heard) = (app.clone(), asking.clone(), Arc::clone(&heard));
            let before = *heard.lock().unwrap_or_else(PoisonError::into_inner);
            tauri::async_runtime::spawn(async move {
                let Ok(windows) = link.call_typed::<PluginWindowsGet>(()).await else {
                    return;
                };
                let now = heard.lock().unwrap_or_else(PoisonError::into_inner);
                if *now == before {
                    show(&app, windows);
                }
            });
        }
        LinkEvent::Daemon(Event::PluginWindowsChanged(windows)) => {
            let mut now = heard.lock().unwrap_or_else(PoisonError::into_inner);
            *now += 1;
            show(&app, (**windows).clone());
        }
        _ => {}
    });
}

fn show(app: &AppHandle<Wry>, windows: PluginWindows) {
    parent::sync(app, &windows.linked);
    floating::sync(app, windows.floating);
}
