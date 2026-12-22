//! Popups, closing a window and bringing the app back.

use std::time::Duration;

use cm_desktop_wire::{Role, ToGuest, ToHost, WindowAction, WindowId};

use crate::desktop::checks::note_messages;
use crate::desktop::host::Host;
use crate::env::Env;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const KEY_ESC: u32 = 1;

/// Opens a menu (the app menu button, else a right click on the text field) and closes it.
pub async fn popup(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    let since = host.messages.len();
    let mut popup = None;
    for (x, y, button) in [(26.0, 22.0, BTN_LEFT), (500.0, 320.0, BTN_RIGHT)] {
        click(host, id, x, y, button).await?;
        host.pump_until(Duration::from_secs(4), |host| {
            find_popup(host, since).is_some()
        })
        .await;
        popup = find_popup(host, since);
        if popup.is_some() {
            break;
        }
    }
    let Some(popup) = popup else {
        env.report.note(
            "desktop: popup",
            "neither the menu button nor a right click opened a popup",
        );
        note_messages(
            env,
            host,
            since,
            "desktop: messages while looking for a popup",
        );
        return Ok(());
    };
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let path = env.path("desktop/05-popup.png");
    let _ = host.save_png(popup, &path);
    let toplevel = host.windows[&id].rect;
    let menu = host
        .windows
        .get(&popup)
        .map(|window| (window.parent, window.rect, window.frames));
    let is_inside = menu.is_some_and(|(parent, rect, frames)| {
        parent == Some(id)
            && frames > 0
            && rect.0 >= 0
            && rect.1 >= 0
            && rect.0 + rect.2 as i32 <= toplevel.2 as i32
            && rect.1 + rect.3 as i32 <= toplevel.3 as i32
    });
    env.report.check(
        "desktop: a popup opens inside its toplevel with frames of its own",
        is_inside,
        format!(
            "popup {popup}: {menu:?} in {toplevel:?}; {}",
            path.display()
        ),
    );

    let since = host.messages.len();
    for pressed in [true, false] {
        host.send(&ToGuest::Key {
            code: KEY_ESC,
            pressed,
            time: None,
        })
        .await?;
    }
    let is_closed = host
        .pump_until(Duration::from_secs(5), |host| {
            host.messages_since(since)
                .iter()
                .any(|message| matches!(message, ToHost::Closed { id } if *id == popup))
        })
        .await;
    env.report.check(
        "desktop: Escape closes the popup",
        is_closed,
        format!("closed: {is_closed}"),
    );
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    Ok(())
}

/// Opening the app again while it runs (`activate`) brings its window forward instead of
/// a second one; closing the window then quits the app.
pub async fn activate_and_close(
    env: &mut Env,
    host: &mut Host,
    id: WindowId,
) -> anyhow::Result<()> {
    let since = host.messages.len();
    host.send(&ToGuest::Activate).await?;
    let is_forwarded = host
        .pump_until(Duration::from_secs(15), |host| {
            host.messages_since(since).iter().any(|message| {
                matches!(
                    message,
                    ToHost::Request {
                        id: asked,
                        action: WindowAction::Activate,
                    } if *asked == id
                )
            })
        })
        .await;
    let toplevels = host
        .windows
        .values()
        .filter(|window| window.role == Role::Toplevel)
        .count();
    env.report.check(
        "desktop: activate hands over to the running app (one window, activation request)",
        is_forwarded && toplevels == 1 && host.exit.is_none(),
        format!("request activate for window {id}: {is_forwarded}; toplevels: {toplevels}"),
    );

    let since = host.messages.len();
    let start = std::time::Instant::now();
    host.send(&ToGuest::CloseRequest { id }).await?;
    // The app quits; the session waits out the restart grace (20 s) before it ends.
    host.pump_until(Duration::from_secs(45), |host| host.exit.is_some())
        .await;
    let exited = host
        .messages_since(since)
        .iter()
        .find_map(|message| match message {
            ToHost::Exited { code } => Some(*code),
            _ => None,
        });
    let is_closed = !host.windows.contains_key(&id);
    env.report.check(
        "desktop: close_request closes the window; the app quits and the session ends",
        is_closed && exited == Some(Some(0)) && host.exit.is_some(),
        format!(
            "window gone: {is_closed}; exited message: {exited:?}; session exit {:?} after {:.1} s",
            host.exit,
            start.elapsed().as_secs_f64()
        ),
    );
    Ok(())
}

async fn click(host: &mut Host, id: WindowId, x: f64, y: f64, button: u32) -> anyhow::Result<()> {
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
            button,
            pressed,
        })
        .await?;
        host.pump_for(Duration::from_millis(80)).await;
    }
    Ok(())
}

fn find_popup(host: &Host, since: usize) -> Option<WindowId> {
    host.messages_since(since)
        .iter()
        .find_map(|message| match message {
            ToHost::Window {
                id,
                role: Role::Popup,
                ..
            } if host.windows.get(id).is_some_and(|window| window.frames > 0) => Some(*id),
            _ => None,
        })
}
