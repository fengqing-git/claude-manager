//! The app menu over and over (Chromium reuses menu surfaces), and the app restarting
//! itself while the session goes on.

use std::time::Duration;

use cm_desktop_wire::{Role, ToGuest, ToHost, WindowId};
use cm_instance::InstanceRuntime;

use crate::desktop::host::Host;
use crate::env::Env;
use crate::guest;

const BTN_LEFT: u32 = 0x110;
const KEY_ESC: u32 = 1;
const KEY_ENTER: u32 = 28;
/// The app menu button, and the rows of its menu (File, Edit, View, Go, Help) in the
/// popup's logical pixels.
pub const MENU_BUTTON: (f64, f64) = (26.0, 22.0);
const MENU_ROWS: [(&str, f64); 5] = [
    ("file", 27.0),
    ("edit", 58.0),
    ("view", 89.0),
    ("go", 120.0),
    ("help", 151.0),
];

/// Rows of the Help submenu, in its logical pixels.
pub const HELP_ROW: f64 = 151.0;
pub const TROUBLESHOOTING_ROW: f64 = 137.0;
const ABOUT_ROW: f64 = 312.0;
/// "Clear Cache and Restart" in Help → Troubleshooting: Electron restarts itself.
const CLEAR_CACHE_ROW: f64 = 512.0;

/// Opens the menu and each submenu, three times over; the app must still run.
pub async fn menus_again(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    let since = host.messages.len();
    let mut opened = 0;
    for round in 0..3 {
        for (name, row) in MENU_ROWS {
            let Some(menu) = open(host, id, MENU_BUTTON.0, MENU_BUTTON.1, &[]).await? else {
                continue;
            };
            opened += 1;
            if let Some(submenu) = open(host, menu, 50.0, row, &[menu]).await? {
                opened += 1;
                if round == 0 {
                    host.settle(Duration::from_millis(500), Duration::from_secs(5))
                        .await;
                    let _ =
                        host.save_png(submenu, &env.path(&format!("desktop/07-menu-{name}.png")));
                }
            }
            close_popups(host).await?;
        }
    }
    let exited = host
        .messages_since(since)
        .iter()
        .any(|message| matches!(message, ToHost::Exited { .. }));
    let is_running = host.exit.is_none() && host.error.is_none() && !exited;
    env.report.check(
        "desktop: the menu and its submenus open again and again, the app keeps running",
        is_running && opened >= 20,
        format!(
            "{opened} popups opened; session exit {:?}, error {:?}, exited message {exited}",
            host.exit, host.error
        ),
    );
    Ok(())
}

/// ☰ → Help → Troubleshooting (a third menu level, the owner's path), then ☰ → Help →
/// About Claude, which opens a second toplevel; closing it leaves the app running.
pub async fn second_toplevel(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    if let Some(menu) = open(host, id, MENU_BUTTON.0, MENU_BUTTON.1, &[]).await?
        && let Some(help) = open(host, menu, 50.0, HELP_ROW, &[menu]).await?
        && let Some(troubleshooting) =
            open(host, help, 70.0, TROUBLESHOOTING_ROW, &[menu, help]).await?
    {
        host.settle(Duration::from_millis(500), Duration::from_secs(5))
            .await;
        let _ = host.save_png(
            troubleshooting,
            &env.path("desktop/07-menu-troubleshooting.png"),
        );
    }
    close_popups(host).await?;

    let since = host.messages.len();
    if let Some(menu) = open(host, id, MENU_BUTTON.0, MENU_BUTTON.1, &[]).await?
        && let Some(help) = open(host, menu, 50.0, HELP_ROW, &[menu]).await?
    {
        open(host, help, 70.0, ABOUT_ROW, &[menu, help]).await?;
    }
    let toplevel = |host: &Host| {
        host.messages_since(since)
            .iter()
            .find_map(|message| match message {
                ToHost::Window {
                    id: other,
                    role: Role::Toplevel,
                    ..
                } if *other != id
                    && host
                        .windows
                        .get(other)
                        .is_some_and(|window| window.frames > 0) =>
                {
                    Some(*other)
                }
                _ => None,
            })
    };
    host.pump_until(Duration::from_secs(15), |host| toplevel(host).is_some())
        .await;
    let Some(about) = toplevel(host) else {
        close_popups(host).await?;
        env.report.note(
            "desktop: second toplevel",
            "About Claude opened no window of its own",
        );
        return Ok(());
    };
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let path = env.path("desktop/09-about.png");
    let _ = host.save_png(about, &path);
    let title = host
        .windows
        .get(&about)
        .and_then(|window| window.title.clone());
    host.send(&ToGuest::CloseRequest { id: about }).await?;
    host.pump_until(Duration::from_secs(10), |host| {
        !host.windows.contains_key(&about)
    })
    .await;
    host.pump_for(Duration::from_secs(2)).await;
    let is_closed = !host.windows.contains_key(&about);
    let is_running = host.exit.is_none() && host.windows.contains_key(&id);
    env.report.check(
        "desktop: a second toplevel (About) opens and closes, the main window stays",
        is_closed && is_running,
        format!(
            "window {about} {title:?} closed: {is_closed}; app running: {is_running}; {}",
            path.display()
        ),
    );
    Ok(())
}

/// The app restarts itself (Help → Troubleshooting → Clear Cache and Restart): the session
/// must go on with the new instance's window.
pub async fn app_restart(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<WindowId> {
    let since = host.messages.len();
    let start = std::time::Instant::now();
    let mut path = Vec::new();
    if let Some(menu) = open(host, id, MENU_BUTTON.0, MENU_BUTTON.1, &[]).await? {
        path.push(menu);
        if let Some(help) = open(host, menu, 50.0, HELP_ROW, &[menu]).await? {
            path.push(help);
            if let Some(troubleshooting) =
                open(host, help, 70.0, TROUBLESHOOTING_ROW, &[menu, help]).await?
            {
                path.push(troubleshooting);
                host.settle(Duration::from_millis(500), Duration::from_secs(5))
                    .await;
                open(host, troubleshooting, 100.0, CLEAR_CACHE_ROW, &path.clone()).await?;
            }
        }
    }
    let new_window = |host: &Host| {
        host.windows
            .iter()
            .filter(|(other, window)| {
                **other > id
                    && window.role == Role::Toplevel
                    && window.frames > 0
                    && window.title.as_deref() == Some("Claude")
            })
            .map(|(other, _)| *other)
            .max()
    };
    // The app asks first, in a dialog of its own: confirm it with Return.
    let dialog = |host: &Host| {
        host.windows
            .iter()
            .find(|(other, window)| {
                **other > id
                    && window.role == Role::Toplevel
                    && window.title.as_deref() != Some("Claude")
                    && window.frames > 0
            })
            .map(|(other, _)| *other)
    };
    host.pump_until(Duration::from_secs(10), |host| dialog(host).is_some())
        .await;
    if let Some(dialog) = dialog(host) {
        host.settle(Duration::from_millis(500), Duration::from_secs(5))
            .await;
        let _ = host.save_png(dialog, &env.path("desktop/10-restart-dialog.png"));
        host.send(&ToGuest::KeyboardFocus { id: Some(dialog) })
            .await?;
        host.pump_for(Duration::from_millis(300)).await;
        for pressed in [true, false] {
            host.send(&ToGuest::Key {
                code: KEY_ENTER,
                pressed,
                time: None,
            })
            .await?;
        }
    }
    host.pump_until(Duration::from_secs(60), |host| {
        !host.windows.contains_key(&id) && new_window(host).is_some()
    })
    .await;
    let restarted = new_window(host).filter(|_| !host.windows.contains_key(&id));
    if restarted.is_none() {
        crate::desktop::checks::note_messages(
            env,
            host,
            since,
            "desktop: messages after Clear Cache and Restart",
        );
        env.report
            .note("desktop: menus opened on the way", format!("{path:?}"));
        let _ = host.save_png(id, &env.path("desktop/10-after-restart-click.png"));
    }
    let exited = host
        .messages_since(since)
        .iter()
        .any(|message| matches!(message, ToHost::Exited { .. }));
    env.report.check(
        "desktop: the app restarting itself (Clear Cache and Restart) keeps the session",
        restarted.is_some() && !exited && host.exit.is_none(),
        format!(
            "old window {id} gone: {}; new window {restarted:?} after {:.1} s; exited message {exited}; session exit {:?}",
            !host.windows.contains_key(&id),
            start.elapsed().as_secs_f64(),
            host.exit
        ),
    );
    Ok(restarted.unwrap_or(id))
}

/// Electron restarting itself, simulated: the first main process dies and the app is opened
/// again (`activate`); the session must go on with the new instance's window.
pub async fn restart(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    id: WindowId,
) -> anyhow::Result<Option<WindowId>> {
    let since = host.messages.len();
    let killed = guest::sh(
        runtime,
        // The browser process is the one without a --type= (renderers, zygote, relauncher).
        "mains=$(for p in $(pgrep -x claude-desktop); do tr '\\0' ' ' < /proc/$p/cmdline | grep -q -- --type= || grep -q '^State:.*Z' /proc/$p/status || echo $p; done)
for p in $mains; do printf '%s/%s/%ss ' $p $(ps -o ppid= -p $p | tr -d ' ') $(ps -o etimes= -p $p | tr -d ' '); done
main=$(for p in $mains; do echo \"$(ps -o etimes= -p $p | tr -d ' ') $p\"; done | sort -n | head -1 | cut -d' ' -f2)
kill -KILL $main && echo \"killed $main\"",
    )
    .await?;
    // Asked for at once: without a restart of its own, an app that is gone for half a second
    // counts as quit.
    host.send(&ToGuest::Activate).await?;
    let is_back = host
        .pump_until(Duration::from_secs(60), |host| {
            host.windows.iter().any(|(other, window)| {
                *other > id
                    && window.role == Role::Toplevel
                    && window.frames > 0
                    && window.title.as_deref() == Some("Claude")
            })
        })
        .await;
    let new_id = host
        .windows
        .iter()
        .filter(|(other, window)| **other > id && window.role == Role::Toplevel)
        .map(|(other, _)| *other)
        .max();
    let exited = host
        .messages_since(since)
        .iter()
        .any(|message| matches!(message, ToHost::Exited { .. }));
    env.report.check(
        "desktop: the session survives the app's main process exiting and starting again",
        is_back && !exited && host.exit.is_none(),
        format!(
            "killed main process {:?}; new window {new_id:?}; exited message {exited}; session exit {:?}",
            killed.stdout.trim(),
            host.exit
        ),
    );
    if let Some(new_id) = new_id {
        host.settle(Duration::from_secs(2), Duration::from_secs(30))
            .await;
        let _ = host.save_png(new_id, &env.path("desktop/08-restarted.png"));
    }
    Ok(new_id.filter(|_| is_back))
}

/// Clicks a point of window `id` and returns the popup that opens, if one does.
pub async fn open(
    host: &mut Host,
    id: WindowId,
    x: f64,
    y: f64,
    known: &[WindowId],
) -> anyhow::Result<Option<WindowId>> {
    let since = host.messages.len();
    host.send(&ToGuest::PointerMotion {
        id,
        x,
        y,
        time: None,
        trail: Vec::new(),
    })
    .await?;
    host.pump_for(Duration::from_millis(150)).await;
    for pressed in [true, false] {
        host.send(&ToGuest::PointerButton {
            id,
            button: BTN_LEFT,
            pressed,
        })
        .await?;
        host.pump_for(Duration::from_millis(60)).await;
    }
    let popup = |host: &Host| {
        host.messages_since(since)
            .iter()
            .find_map(|message| match message {
                ToHost::Window {
                    id: popup,
                    role: Role::Popup,
                    ..
                } if !known.contains(popup)
                    && host
                        .windows
                        .get(popup)
                        .is_some_and(|window| window.frames > 0) =>
                {
                    Some(*popup)
                }
                _ => None,
            })
    };
    host.pump_until(Duration::from_secs(4), |host| popup(host).is_some())
        .await;
    Ok(popup(host))
}

/// Escape until no popup is left.
pub async fn close_popups(host: &mut Host) -> anyhow::Result<()> {
    for _ in 0..4 {
        let has_popups = host
            .windows
            .values()
            .any(|window| window.role == Role::Popup);
        if !has_popups {
            break;
        }
        for pressed in [true, false] {
            host.send(&ToGuest::Key {
                code: KEY_ESC,
                pressed,
                time: None,
            })
            .await?;
        }
        host.pump_for(Duration::from_millis(400)).await;
    }
    Ok(())
}
