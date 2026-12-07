//! `e2e desktop-scale`: Claude Desktop and its Electron at 125 % as Windows sends it, then the
//! scale changing under them: each frame's size, where a click lands, the scale and size the
//! page sees, and a maximized window whose pixels keep their size while the scale changes
//! (Chromium before 160 goes on drawing at the old scale then), with the display program's
//! hidden resize after it and without (`DESKTOP_DISPLAY_RESCALE_RESIZE`), against the same
//! window freshly resized. PNGs in `$CM_HOME/desktop/scale/`.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, bail};
use cm_desktop_wire::{SCALE_DENOMINATOR, ToGuest, WindowId};
use cm_instance::InstanceRuntime;

use crate::desktop::host::Host;
use crate::desktop::perf::{self, PerfScale, frame_fits};
use crate::desktop::prepare;
use crate::env::Env;
use crate::guest;

const KEY_F2: u32 = 60;
const KEY_F8: u32 = 66;
const BTN_LEFT: u32 = 0x110;
/// The screen's pixels: 1600×1000 logical at 125 %, 1000×625 at 200 %.
const PIXELS: (u32, u32) = (2000, 1250);
const CLICK: (u32, u32) = (333, 222);

pub async fn scale(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let version = prepare::install(env, runtime).await?;
    let secret = prepare::keyring_secret(env)?;
    perf::stage_app(env, runtime).await?;
    let out = env.path("desktop/scale");
    std::fs::create_dir_all(&out)?;
    env.report.note(
        "desktop-scale",
        format!(
            "Claude Desktop {version}; a screen of {}×{} pixels at 1.25, then at 2",
            PIXELS.0, PIXELS.1
        ),
    );
    for is_resize_on in [false, true] {
        run(env, runtime, &secret, &out, is_resize_on).await?;
    }
    Ok(())
}

async fn run(
    env: &mut Env,
    runtime: &InstanceRuntime,
    secret: &str,
    out: &Path,
    is_resize_on: bool,
) -> anyhow::Result<()> {
    let mode = if is_resize_on {
        "hidden resize"
    } else {
        "as drawn"
    };
    let slug = mode.replace(' ', "-");
    let name = |what: &str| format!("desktop-scale ({mode}): {what}");
    let display_env = if is_resize_on {
        Vec::new()
    } else {
        vec![("DESKTOP_DISPLAY_RESCALE_RESIZE".to_owned(), "0".to_owned())]
    };
    let mut host = Host::open_with(runtime, "hidden", secret, &[], display_env).await?;
    let at_125 = PerfScale::parse("1.25").context("1.25")?;
    let at_200 = PerfScale::parse("2.0").context("2.0")?;
    let screen_125 = logical(&at_125);
    host.send(&at_125.hello(screen_125)).await?;
    let has_main = host
        .pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    let Some(claude) = host.toplevel().filter(|_| has_main) else {
        bail!("Claude Desktop's window did not appear at 1.25");
    };
    host.settle(Duration::from_secs(3), Duration::from_secs(60))
        .await;
    let (fits, size) = frame_fits(&host, claude, &at_125);
    env.report
        .check(&name("Claude's frame at 1.25"), fits, size);
    host.save_png(claude, &out.join(format!("claude-1.25-{slug}.png")))?;

    let page = perf::spawn_app(&mut host, runtime).await?;
    host.settle(Duration::from_secs(2), Duration::from_secs(20))
        .await;
    let (fits, size) = frame_fits(&host, page, &at_125);
    env.report
        .check(&name("the page's frame at 1.25"), fits, size);
    let (_, _, width, height) = host.windows[&page].rect;
    let seen = page_sees(&mut host, page).await?;
    env.report.check(
        &name("the page draws at 1.25"),
        seen.starts_with("perf dpr=1.25 "),
        format!("{seen}; the window {width}×{height} logical"),
    );
    check_click(
        env,
        &mut host,
        page,
        height,
        &seen,
        &name("a click lands where it was sent at 1.25"),
    )
    .await?;

    configure(&mut host, page, screen_125, true).await?;
    let (fits, size) = frame_fits(&host, page, &at_125);
    let window = &host.windows[&page];
    env.report.check(
        &name("maximized at 1.25, the page fills the screen's pixels"),
        fits && (window.width, window.height) == PIXELS,
        size,
    );
    host.save_png(page, &out.join(format!("page-1.25-{slug}.png")))?;

    let traces = host.stderr.len();
    let screen_200 = logical(&at_200);
    host.send(&ToGuest::Output {
        scale: at_200.scale,
        width: screen_200.0,
        height: screen_200.1,
        scale_120: at_200.scale_120,
    })
    .await?;
    configure(&mut host, page, screen_200, true).await?;
    host.settle(Duration::from_secs(3), Duration::from_secs(30))
        .await;
    let (fits, size) = frame_fits(&host, page, &at_200);
    let after_change = name("the page's frame after the change to 2");
    if is_resize_on {
        env.report.check(&after_change, fits, size);
    } else {
        let drawn = if fits {
            "drawn at 2"
        } else {
            "still drawn at the old scale"
        };
        env.report.note(&after_change, format!("{drawn}: {size}"));
    }
    let seen = page_sees(&mut host, page).await?;
    env.report.check(
        &name("the page draws at 2 after the change"),
        seen.starts_with("perf dpr=2 "),
        format!(
            "{seen}; the window {}×{} logical",
            screen_200.0, screen_200.1
        ),
    );
    let (fits, size) = frame_fits(&host, claude, &at_200);
    env.report
        .check(&name("Claude's frame after the change to 2"), fits, size);
    host.save_png(claude, &out.join(format!("claude-2-{slug}.png")))?;
    host.save_png(page, &out.join(format!("page-2-in-place-{slug}.png")))?;
    let in_place = {
        let window = &host.windows[&page];
        (window.width, window.height, window.pixels.clone())
    };
    let rescale_traces: Vec<String> = host
        .traces_since(traces)
        .into_iter()
        .filter(|line| line.starts_with("scale: "))
        .collect();
    env.report.note(
        &name("the display program on the change"),
        rescale_traces.join(" / "),
    );

    // A real resize redraws everything at the scale now: the reference.
    configure(&mut host, page, (screen_200.0, screen_200.1 - 1), true).await?;
    configure(&mut host, page, screen_200, true).await?;
    host.save_png(page, &out.join(format!("page-2-resized-{slug}.png")))?;
    let resized = &host.windows[&page];
    let (is_same, note) = if (in_place.0, in_place.1) == (resized.width, resized.height) {
        let differ = Host::changed_pixels(&in_place.2, &resized.pixels);
        let total = in_place.2.len() / 4;
        (
            differ.saturating_mul(1000) <= total,
            format!(
                "{differ} of {total} pixels differ between the page after the change and freshly resized"
            ),
        )
    } else {
        (
            false,
            format!(
                "the page after the change is {}×{} pixels, freshly resized {}×{}",
                in_place.0, in_place.1, resized.width, resized.height
            ),
        )
    };
    if is_resize_on {
        env.report.check(
            &name("after the change, the page matches a fresh resize"),
            is_same,
            note,
        );
    } else {
        env.report.note(&name("Chromium after the change"), note);
    }
    let (_, _, _, height) = host.windows[&page].rect;
    check_click(
        env,
        &mut host,
        page,
        height,
        &seen,
        &name("a click lands where it was sent at 2"),
    )
    .await?;

    let _ = guest::sh(runtime, "pkill -f cm-perf-app/cm-perf || true").await;
    host.eof().await?;
    host.pump_for(Duration::from_secs(5)).await;
    Ok(())
}

/// The screen's logical size at `scale`.
fn logical(scale: &PerfScale) -> (u32, u32) {
    let side = |pixels: u32| pixels * SCALE_DENOMINATOR / scale.exact_120();
    (side(PIXELS.0), side(PIXELS.1))
}

async fn configure(
    host: &mut Host,
    id: WindowId,
    size: (u32, u32),
    maximized: bool,
) -> anyhow::Result<()> {
    host.send(&ToGuest::Configure {
        id,
        width: size.0,
        height: size.1,
        activated: true,
        maximized,
        fullscreen: false,
    })
    .await?;
    host.pump_for(Duration::from_millis(300)).await;
    host.settle(Duration::from_secs(2), Duration::from_secs(20))
        .await;
    Ok(())
}

/// Clicks at `CLICK` in the window, `height` logical pixels tall, and checks where the page
/// saw it: as many pixels higher as the page is shorter than the window (its menu bar), as the
/// page reported in `seen`.
async fn check_click(
    env: &mut Env,
    host: &mut Host,
    id: WindowId,
    height: u32,
    seen: &str,
    name: &str,
) -> anyhow::Result<()> {
    let landed = click(host, id).await?;
    let menu = inner_size(seen).and_then(|(_, inner)| height.checked_sub(inner));
    let expected = menu.and_then(|menu| Some((CLICK.0, CLICK.1.checked_sub(menu)?)));
    env.report.check(
        name,
        expected.is_some_and(|(x, y)| landed == format!("perf click {x},{y}")),
        format!(
            "sent {},{} in the window; the page starts {} lower (its menu bar) and saw {landed:?}",
            CLICK.0,
            CLICK.1,
            menu.map_or_else(|| "?".to_owned(), |menu| menu.to_string()),
        ),
    );
    Ok(())
}

/// The page's size in CSS pixels from what it reports: `perf dpr=<ratio> <width>x<height>`.
fn inner_size(seen: &str) -> Option<(u32, u32)> {
    let (width, height) = seen.split(' ').nth(2)?.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

/// Clicks at `CLICK` and returns the page's title after it.
async fn click(host: &mut Host, id: WindowId) -> anyhow::Result<String> {
    host.send(&ToGuest::PointerMotion {
        id,
        x: f64::from(CLICK.0),
        y: f64::from(CLICK.1),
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
        host.pump_for(Duration::from_millis(80)).await;
    }
    host.pump_until(Duration::from_secs(5), |host| {
        perf::title_of(host, id).starts_with("perf click")
    })
    .await;
    Ok(perf::title_of(host, id))
}

/// The page's `devicePixelRatio` and size, as it reports them in its title.
async fn page_sees(host: &mut Host, id: WindowId) -> anyhow::Result<String> {
    host.send(&ToGuest::KeyboardFocus { id: Some(id) }).await?;
    host.pump_for(Duration::from_millis(150)).await;
    perf::tap(host, KEY_F2).await?;
    host.pump_until(Duration::from_secs(5), |host| {
        perf::title_of(host, id).starts_with("perf dpr=")
    })
    .await;
    let seen = perf::title_of(host, id);
    // The next report waits for a title of its own.
    perf::tap(host, KEY_F8).await?;
    host.pump_for(Duration::from_millis(300)).await;
    Ok(seen)
}
