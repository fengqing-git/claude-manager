//! Pointer, keyboard, composed text and the clipboard, as the app's windows send them.

use std::time::Duration;

use cm_desktop_wire::{ToGuest, ToHost, WindowId};

use crate::desktop::checks::{SCALE, note_messages};
use crate::desktop::host::Host;
use crate::env::Env;

const BTN_LEFT: u32 = 0x110;
const KEY_2: u32 = 3;
const KEY_E: u32 = 18;
const KEY_TAB: u32 = 15;
pub const KEY_LEFTCTRL: u32 = 29;
pub const KEY_A: u32 = 30;
const KEY_C: u32 = 46;
pub const KEY_V: u32 = 47;

/// Clicks the dark "Get started" button of the welcome page, if there is one.
pub async fn sign_in_page(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    host.send(&ToGuest::KeyboardFocus { id: Some(id) }).await?;
    let Some((x, y)) = host.windows.get(&id).and_then(dark_button) else {
        env.report.note(
            "desktop: welcome page",
            "no dark button found; not clicking",
        );
        return Ok(());
    };
    let since = host.messages.len();
    let before = host.windows[&id].pixels.clone();
    host.send(&ToGuest::PointerMotion {
        id,
        x,
        y,
        time: None,
        trail: Vec::new(),
    })
    .await?;
    host.pump_for(Duration::from_millis(300)).await;
    let cursor = host
        .messages_since(since)
        .iter()
        .find_map(|message| match message {
            ToHost::Cursor { shape } => Some(*shape),
            _ => None,
        });
    for pressed in [true, false] {
        host.send(&ToGuest::PointerButton {
            id,
            button: BTN_LEFT,
            pressed,
        })
        .await?;
        host.pump_for(Duration::from_millis(80)).await;
    }
    host.pump_for(Duration::from_secs(2)).await;
    host.settle(Duration::from_secs(3), Duration::from_secs(40))
        .await;
    let path = env.path("desktop/03-after-click.png");
    host.save_png(id, &path)?;
    let changed = host
        .windows
        .get(&id)
        .map_or(0, |window| Host::changed_pixels(&before, &window.pixels));
    env.report.check(
        "desktop: a click reaches the app",
        changed > 10_000,
        format!(
            "clicked {x:.0},{y:.0}; cursor over it {cursor:?}; {changed} pixels changed; {}",
            path.display()
        ),
    );
    note_messages(env, host, since, "desktop: messages after the click");
    Ok(())
}

/// Finds a text field with Tab, then types into it with keys, composed text and a paste.
pub async fn typing(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    host.send(&ToGuest::KeyboardFocus { id: Some(id) }).await?;
    host.pump_for(Duration::from_millis(500)).await;
    let mut field = active_field(host, 0);
    for _ in 0..12 {
        if field.is_some() {
            break;
        }
        let since = host.messages.len();
        tap(host, KEY_TAB, &[]).await?;
        host.pump_for(Duration::from_millis(500)).await;
        field = active_field(host, since).or(field);
    }
    let Some(rect) = field else {
        env.report.check(
            "desktop: Tab reaches a text field (text_input active)",
            false,
            "no active text_input after 12 tabs",
        );
        return Ok(());
    };
    env.report.check(
        "desktop: Tab reaches a text field (text_input active)",
        true,
        format!("caret rectangle {rect:?}"),
    );
    // When does the app tell where its caret is: on focus, or only once text changes?
    let focused_at = host.messages.len();
    host.pump_for(Duration::from_millis(1500)).await;
    let early: Vec<String> = host
        .messages_since(focused_at.saturating_sub(4))
        .iter()
        .filter_map(|message| match message {
            ToHost::TextInput {
                active,
                x,
                y,
                width,
                height,
                ..
            } => Some(format!("{active}@{x},{y} {width}×{height}")),
            _ => None,
        })
        .collect();
    env.report.note(
        "desktop: text_input around focus, before any typing",
        early.join(" "),
    );

    let before = pixels(host, id);
    for key in [KEY_E, KEY_2, KEY_E] {
        tap(host, key, &[]).await?;
    }
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let typed = Host::changed_pixels(&before, &pixels(host, id));
    env.report.check(
        "desktop: keys type into the field",
        typed > 50,
        format!("\"e2e\" changed {typed} pixels"),
    );

    let before = pixels(host, id);
    host.send(&ToGuest::Preedit {
        text: "你".to_owned(),
        cursor_begin: 3,
        cursor_end: 3,
        time: None,
    })
    .await?;
    host.pump_for(Duration::from_millis(300)).await;
    host.send(&ToGuest::Commit {
        text: "你好".to_owned(),
        time: None,
    })
    .await?;
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let composed = Host::changed_pixels(&before, &pixels(host, id));
    env.report.check(
        "desktop: composed text (commit) types into the field",
        composed > 50,
        format!("\"你好\" changed {composed} pixels"),
    );

    let before = pixels(host, id);
    host.send(&ToGuest::ClipboardSet {
        text: "-pasted".to_owned(),
    })
    .await?;
    tap(host, KEY_V, &[KEY_LEFTCTRL]).await?;
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let pasted = Host::changed_pixels(&before, &pixels(host, id));
    env.report.check(
        "desktop: clipboard_set and Ctrl+V paste into the field",
        pasted > 50,
        format!("\"-pasted\" changed {pasted} pixels"),
    );
    let path = env.path("desktop/04-typed.png");
    host.save_png(id, &path)?;
    let carets: Vec<String> = host
        .messages
        .iter()
        .filter_map(|message| match message {
            ToHost::TextInput {
                active,
                x,
                y,
                width,
                height,
                ..
            } => Some(format!("{active}@{x},{y} {width}×{height}")),
            _ => None,
        })
        .collect();
    env.report
        .note("desktop: text_input messages so far", carets.join(" "));

    let since = host.messages.len();
    tap(host, KEY_A, &[KEY_LEFTCTRL]).await?;
    tap(host, KEY_C, &[KEY_LEFTCTRL]).await?;
    host.pump_until(Duration::from_secs(5), |host| {
        host.messages_since(since)
            .iter()
            .any(|message| matches!(message, ToHost::Clipboard { .. }))
    })
    .await;
    let copied = host
        .messages_since(since)
        .iter()
        .find_map(|message| match message {
            ToHost::Clipboard { text } => Some(text.clone()),
            _ => None,
        });
    env.report.check(
        "desktop: Ctrl+A, Ctrl+C sends the field's text to this computer",
        copied.as_deref() == Some("e2e你好-pasted"),
        format!("copied {copied:?}; {}", path.display()),
    );
    Ok(())
}

/// Presses and releases `key` with `modifiers` held.
pub async fn tap(host: &mut Host, key: u32, modifiers: &[u32]) -> anyhow::Result<()> {
    for modifier in modifiers {
        host.send(&ToGuest::Key {
            code: *modifier,
            pressed: true,
            time: None,
        })
        .await?;
    }
    for pressed in [true, false] {
        host.send(&ToGuest::Key {
            code: key,
            pressed,
            time: None,
        })
        .await?;
        host.pump_for(Duration::from_millis(60)).await;
    }
    for modifier in modifiers.iter().rev() {
        host.send(&ToGuest::Key {
            code: *modifier,
            pressed: false,
            time: None,
        })
        .await?;
    }
    host.pump_for(Duration::from_millis(60)).await;
    Ok(())
}

fn pixels(host: &Host, id: WindowId) -> Vec<u8> {
    host.windows
        .get(&id)
        .map(|window| window.pixels.clone())
        .unwrap_or_default()
}

/// The caret rectangle of the last `text_input` since `since`, if it is active.
fn active_field(host: &Host, since: usize) -> Option<(i32, i32, u32, u32)> {
    let last = host
        .messages_since(since)
        .iter()
        .rev()
        .find_map(|message| match message {
            ToHost::TextInput {
                active,
                x,
                y,
                width,
                height,
                ..
            } => Some((*active, (*x, *y, *width, *height))),
            _ => None,
        })?;
    last.0.then_some(last.1)
}

/// The centre, in logical pixels, of the widest run of near-black pixels in the lower half.
fn dark_button(window: &crate::desktop::host::HostWindow) -> Option<(f64, f64)> {
    let (width, height) = (window.width as usize, window.height as usize);
    let mut rows = Vec::new();
    for y in height / 2..height {
        let row = &window.pixels[y * width * 4..(y + 1) * width * 4];
        let dark: Vec<usize> = row
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[3] == 255 && pixel[0] < 60 && pixel[1] < 60 && pixel[2] < 60)
            .map(|(x, _)| x)
            .collect();
        if dark.len() > width / 5 {
            rows.push((y, dark[0], dark[dark.len() - 1]));
        }
    }
    let (first, last) = (rows.first()?, rows.last()?);
    let centre_x = (first.1 + first.2) as f64 / 2.0;
    let centre_y = (first.0 + last.0) as f64 / 2.0;
    Some((centre_x / f64::from(SCALE), centre_y / f64::from(SCALE)))
}
