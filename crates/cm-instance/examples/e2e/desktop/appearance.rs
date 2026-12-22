//! `e2e desktop-appearance`: Claude Desktop follows this computer's light or dark appearance,
//! from `hello` as it starts and from `appearance` while it runs. After a live switch the ends
//! of the top row (which the Mac's title strip repeats) are in the new colours too, and the
//! hidden resize that repaints them never reaches this computer.

use std::time::Duration;

use anyhow::bail;
use cm_desktop_wire::{ToGuest, ToHost, VERSION, WindowId};
use cm_instance::InstanceRuntime;

use crate::desktop::checks::{SCALE, SCREEN, finish_failed};
use crate::desktop::host::Host;
use crate::desktop::prepare;
use crate::env::Env;
use crate::guest;

/// Mean brightness (0–255) below this is a dark window, above [`LIGHT`] a light one: Claude's
/// own backgrounds are about 38 and 249.
const DARK: f64 = 90.0;
const LIGHT: f64 = 170.0;
/// How long the running app may take to repaint in the other appearance.
const SWITCH_LIMIT: Duration = Duration::from_secs(20);
/// How long the display program's hidden resize may take after that repaint.
const REFRESH_LIMIT: Duration = Duration::from_secs(15);
/// The Code tab in Claude's top bar, logical pixels.
const CODE_TAB: (f64, f64) = (262.0, 17.0);
/// Buffer columns at each end of the top row that Chromium left in the old colours (Claude's
/// rounded corners, scale 2), and how far in the colour they should match is.
const ENDS: [usize; 5] = [0, 2, 4, 6, 8];
const INSIDE: usize = 24;
/// The ends sit outside the rounded corner, on the window's background: a few levels off
/// the sidebar's colour, never the other appearance's.
const END_TOLERANCE: f64 = 40.0;

const READ_SCHEME: &str =
    "dbus-run-session -- gsettings get org.gnome.desktop.interface color-scheme";

pub async fn appearance(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    prepare::install(env, runtime).await?;
    let secret = prepare::keyring_secret(env)?;
    // As a fresh account has it: no preference, which Claude Desktop shows light.
    guest::sh(
        runtime,
        "dbus-run-session -- gsettings set org.gnome.desktop.interface color-scheme default",
    )
    .await?;
    let out = env.path("desktop");
    let mut host = Host::open(runtime, "hidden", &secret, &[]).await?;
    host.send(&ToGuest::Hello {
        version: VERSION,
        scale: SCALE,
        output_width: SCREEN.0,
        output_height: SCREEN.1,
        dark: true,
        frames_in_flight: cm_desktop_wire::MAX_FRAMES_IN_FLIGHT,
        scale_120: None,
        work_area: None,
        sound: false,
    })
    .await?;
    host.pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    let Some(id) = host.toplevel() else {
        finish_failed(env, &host, "desktop appearance: the main window shows");
        return Ok(());
    };
    host.settle(Duration::from_secs(3), Duration::from_secs(60))
        .await;
    let started = brightness(&host, id);
    host.save_png(id, &out.join("30-dark-at-start.png"))?;
    env.report.check(
        "desktop appearance: dark from hello, before the app starts",
        started < DARK,
        format!("mean brightness {started:.0} (dark below {DARK})"),
    );

    // The app's windows configure every toplevel to their size; then the Code tab, whose
    // sidebar has the rounded corner.
    let (width, height) = {
        let window = &host.windows[&id];
        (window.rect.2, window.rect.3)
    };
    host.send(&ToGuest::Configure {
        id,
        width,
        height,
        activated: true,
        maximized: false,
        fullscreen: false,
    })
    .await?;
    click(&mut host, id, CODE_TAB).await?;
    host.settle(Duration::from_secs(3), Duration::from_secs(30))
        .await;
    env.report.note(
        "desktop appearance: top row's ends in the Code tab",
        describe_ends(&host, id),
    );

    for (dark, step) in [(false, "light"), (true, "dark")] {
        switch(env, runtime, &mut host, id, dark, step).await?;
    }

    // Light and dark back to back: Linux must end on the newest.
    host.send(&ToGuest::Appearance { dark: false }).await?;
    host.send(&ToGuest::Appearance { dark: true }).await?;
    host.pump_for(Duration::from_secs(5)).await;
    host.settle(Duration::from_secs(2), Duration::from_secs(20))
        .await;
    let quick = guest::sh(runtime, READ_SCHEME).await?;
    let quick_brightness = brightness(&host, id);
    env.report.check(
        "desktop appearance: a quick light-then-dark ends dark",
        quick.stdout.trim() == "'prefer-dark'" && quick_brightness < DARK,
        format!(
            "color-scheme {}; mean brightness {quick_brightness:.0}",
            quick.stdout.trim()
        ),
    );
    switch_while_resized(env, &mut host, id).await?;

    host.eof().await?;
    host.pump_until(Duration::from_secs(20), |host| host.exit.is_some())
        .await;
    let _ = std::fs::write(
        env.path("desktop/display-stderr-appearance.txt"),
        &host.stderr,
    );
    Ok(())
}

/// One live switch: the window repaints in the new appearance, the top row's ends follow, and
/// this computer saw neither another size nor a frame of one.
async fn switch(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    id: WindowId,
    dark: bool,
    step: &str,
) -> anyhow::Result<()> {
    let Some(window) = host.windows.get_mut(&id) else {
        bail!("the main window closed");
    };
    window.frame_sizes.clear();
    let (rect, size) = (window.rect, (window.width, window.height));
    let before = describe_ends(host, id);
    let messages = host.messages.len();
    let traces = host.stderr.len();
    host.send(&ToGuest::Appearance { dark }).await?;
    let is_switched = host
        .pump_until(SWITCH_LIMIT, |host| is_in(brightness(host, id), dark))
        .await;
    let is_refreshed = host
        .pump_until(REFRESH_LIMIT, |host| {
            host.traces_since(traces)
                .iter()
                .any(|line| line.starts_with("appearance: hidden resize done"))
        })
        .await;
    host.settle(Duration::from_secs(2), Duration::from_secs(20))
        .await;
    let level = brightness(host, id);
    let name = if dark { "32-dark" } else { "31-light" };
    host.save_png(id, &env.path(&format!("desktop/{name}-while-running.png")))?;
    let mut detail = format!("mean brightness {level:.0}");
    if !dark {
        let scheme = guest::sh(runtime, READ_SCHEME).await?;
        detail.push_str(&format!("; color-scheme {}", scheme.stdout.trim()));
    }
    env.report.check(
        &format!("desktop appearance: {step} again while the app runs"),
        is_switched,
        detail,
    );

    env.report.check(
        &format!("desktop appearance: the top row's ends are {step} too"),
        are_ends_in(host, id, dark),
        format!("{}; before the switch {before}", describe_ends(host, id)),
    );

    let resized = host
        .messages_since(messages)
        .iter()
        .filter(|message| {
            matches!(message, ToHost::Window { id: window, width, height, .. }
                if *window == id && (*width, *height) != (rect.2, rect.3))
        })
        .count();
    let window = &host.windows[&id];
    let sizes = &window.frame_sizes;
    let refresh: Vec<String> = host
        .traces_since(traces)
        .into_iter()
        .filter(|line| line.starts_with("appearance: "))
        .collect();
    env.report.check(
        &format!("desktop appearance: the hidden resize never reached this computer ({step})"),
        is_refreshed
            && resized == 0
            && window.rect == rect
            && !sizes.is_empty()
            && sizes.iter().all(|seen| *seen == size),
        format!(
            "{resized} other sizes announced; frame sizes {sizes:?} (window {}×{}); {refresh:?}",
            size.0, size.1
        ),
    );
    Ok(())
}

/// A switch to light whose hidden resize meets this computer's own: the person resizes the
/// window as it starts, then back. Only this computer's sizes may come back from Linux.
async fn switch_while_resized(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    let Some(window) = host.windows.get_mut(&id) else {
        bail!("the main window closed");
    };
    window.frame_sizes.clear();
    let rect = window.rect;
    let messages = host.messages.len();
    let traces = host.stderr.len();
    let has_traced = |host: &Host, start: &str| {
        host.traces_since(traces)
            .iter()
            .any(|line| line.starts_with(start))
    };
    host.send(&ToGuest::Appearance { dark: false }).await?;
    let is_started = host
        .pump_until(SWITCH_LIMIT + REFRESH_LIMIT, |host| {
            has_traced(host, "appearance: a hidden resize to")
        })
        .await;
    for width in [rect.2 - 40, rect.2] {
        host.send(&ToGuest::Configure {
            id,
            width,
            height: rect.3,
            activated: true,
            maximized: false,
            fullscreen: false,
        })
        .await?;
        host.pump_until(REFRESH_LIMIT, |host| {
            has_traced(host, "appearance: hidden resize done")
                && host
                    .windows
                    .get(&id)
                    .is_some_and(|window| window.rect.2 == width)
        })
        .await;
        host.settle(Duration::from_secs(2), Duration::from_secs(20))
            .await;
    }
    let is_done = has_traced(host, "appearance: hidden resize done");
    let heights: Vec<u32> = host
        .messages_since(messages)
        .iter()
        .filter_map(|message| match message {
            ToHost::Window {
                id: window, height, ..
            } if *window == id => Some(*height),
            _ => None,
        })
        .collect();
    let window = &host.windows[&id];
    let sizes = window.frame_sizes.clone();
    let refresh: Vec<String> = host
        .traces_since(traces)
        .into_iter()
        .filter(|line| line.starts_with("appearance: "))
        .collect();
    env.report.check(
        "desktop appearance: a resize during the hidden one shows only this computer's sizes",
        is_started
            && is_done
            && window.rect == rect
            && heights.iter().all(|height| *height == rect.3)
            && sizes.iter().all(|(_, height)| *height == rect.3 * SCALE)
            && are_ends_in(host, id, false),
        format!(
            "heights announced {heights:?}; frame sizes {sizes:?}; {}; {refresh:?}",
            describe_ends(host, id)
        ),
    );
    Ok(())
}

async fn click(host: &mut Host, id: WindowId, (x, y): (f64, f64)) -> anyhow::Result<()> {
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
            button: 0x110,
            pressed,
        })
        .await?;
        host.pump_for(Duration::from_millis(80)).await;
    }
    Ok(())
}

fn is_in(level: f64, dark: bool) -> bool {
    if dark { level < DARK } else { level > LIGHT }
}

/// The mean of the window's pixels (premultiplied BGRA, opaque where Claude draws).
fn brightness(host: &Host, id: WindowId) -> f64 {
    let Some(window) = host.windows.get(&id) else {
        return 0.0;
    };
    let (pixels, _) = window.pixels.as_chunks::<4>();
    let (sum, count) = pixels.iter().fold((0u64, 0u64), |(sum, count), pixel| {
        let level = (u64::from(pixel[0]) + u64::from(pixel[1]) + u64::from(pixel[2])) / 3;
        (sum + level, count + 1)
    });
    if count == 0 {
        0.0
    } else {
        sum as f64 / count as f64
    }
}

/// The top row's levels at each end (from the edge in) and a little further in.
struct Ends {
    left: Vec<f64>,
    left_inside: f64,
    right: Vec<f64>,
    right_inside: f64,
}

fn top_row_ends(host: &Host, id: WindowId) -> Option<Ends> {
    let window = host.windows.get(&id)?;
    let width = window.width as usize;
    if width <= INSIDE * 2 {
        return None;
    }
    let level = |x: usize| {
        let pixel = window.pixels.get(x * 4..x * 4 + 3)?;
        Some(pixel.iter().map(|&channel| f64::from(channel)).sum::<f64>() / 3.0)
    };
    Some(Ends {
        left: ENDS.iter().map(|&x| level(x)).collect::<Option<_>>()?,
        left_inside: level(INSIDE)?,
        right: ENDS
            .iter()
            .map(|&x| level(width - 1 - x))
            .collect::<Option<_>>()?,
        right_inside: level(width - 1 - INSIDE)?,
    })
}

/// Stale ends keep the other appearance's colours, far from what is next to them.
fn are_ends_in(host: &Host, id: WindowId, dark: bool) -> bool {
    top_row_ends(host, id).is_some_and(|ends| {
        let side = |levels: &[f64], inside: f64| {
            levels
                .iter()
                .all(|&level| is_in(level, dark) && (level - inside).abs() <= END_TOLERANCE)
        };
        side(&ends.left, ends.left_inside) && side(&ends.right, ends.right_inside)
    })
}

fn describe_ends(host: &Host, id: WindowId) -> String {
    let Some(ends) = top_row_ends(host, id) else {
        return "no frame".to_owned();
    };
    let levels = |levels: &[f64]| {
        levels
            .iter()
            .map(|level| format!("{level:.0}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    format!(
        "row 0 left x={ENDS:?}: {} (x={INSIDE}: {:.0}); right from the edge: {} ({INSIDE} in: {:.0})",
        levels(&ends.left),
        ends.left_inside,
        levels(&ends.right),
        ends.right_inside
    )
}
