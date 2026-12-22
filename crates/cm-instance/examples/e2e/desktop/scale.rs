//! `e2e desktop-scale`: Claude Desktop and its Electron at 125 % as Windows sends it, then the
//! scale changing under them: each frame's size, where a click lands, the scale and size the
//! page sees, and a maximized window whose pixels keep their size while the scale changes
//! (Chromium before 160 goes on drawing at the old scale then). A control round without the
//! display program's hidden resize (`DESKTOP_DISPLAY_RESCALE_RESIZE=0`) must show that, and the
//! round with it must match the same window freshly resized to the pixel; the two side by side
//! tell whether the hidden resize is what brings the new scale. PNGs in
//! `$CM_HOME/desktop/scale/`, with the differing pixels in red when a comparison fails.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, bail};
use cm_desktop_wire::{SCALE_DENOMINATOR, ToGuest, WindowId};
use cm_instance::InstanceRuntime;

use crate::desktop::host::{Host, HostWindow, save_png};
use crate::desktop::perf::{self, PerfScale, frame_fits};
use crate::desktop::prepare;
use crate::env::Env;
use crate::guest;

const KEY_F2: u32 = 60;
const KEY_F8: u32 = 66;
const BTN_LEFT: u32 = 0x110;
/// The screen's pixels: 1600×1000 logical at 125 %, 1000×625 at 200 %.
const PIXELS: (u32, u32) = (2000, 1250);
/// Where the clicks at 1.25 and at 2 go in the window: apart, so neither can pass for the
/// other.
const CLICK_AT_125: (u32, u32) = (333, 222);
const CLICK_AT_2: (u32, u32) = (401, 263);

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
    let control = run(env, runtime, &secret, &out, false).await?;
    let fixed = run(env, runtime, &secret, &out, true).await?;
    side_by_side(env, &control, &fixed);
    Ok(())
}

/// What a round saw of the page right after the change to 2, before the reference resize.
struct Round {
    mode: &'static str,
    /// Its frame then, as `frame_fits` gives it, and whether it is drawn at 2.
    frame: String,
    is_at_2: bool,
    /// Against the same page freshly resized.
    against_resize: String,
    matches_resize: bool,
    /// Whether the display program resized the page out of sight.
    has_hidden_resize: bool,
}

/// The hidden resize brings the new scale when the control round stays at the old one and the
/// round with it draws exactly what a fresh resize draws.
fn side_by_side(env: &mut Env, control: &Round, fixed: &Round) {
    let is_needed = !control.is_at_2;
    let is_fixed = fixed.is_at_2 && fixed.has_hidden_resize && fixed.matches_resize;
    let verdict = match (is_needed, is_fixed) {
        (true, true) => "Chromium keeps the old scale and the hidden resize brings the new one",
        (true, false) => "Chromium keeps the old scale and the hidden resize does not fix it",
        (false, _) => {
            "Chromium draws the new scale by itself: nothing here shows the hidden resize at work"
        }
    };
    let round = |round: &Round| {
        let resized = if round.has_hidden_resize {
            "resized out of sight"
        } else {
            "no hidden resize"
        };
        format!(
            "{}: {}; {}; {resized}",
            round.mode, round.frame, round.against_resize
        )
    };
    env.report.check(
        "desktop-scale: side by side, the hidden resize is what brings the new scale",
        is_needed && is_fixed,
        format!("{verdict} — {} | {}", round(control), round(fixed)),
    );
}

async fn run(
    env: &mut Env,
    runtime: &InstanceRuntime,
    secret: &str,
    out: &Path,
    is_resize_on: bool,
) -> anyhow::Result<Round> {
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
        (page, CLICK_AT_125),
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
        work_area: None,
    })
    .await?;
    configure(&mut host, page, screen_200, true).await?;
    host.settle(Duration::from_secs(3), Duration::from_secs(30))
        .await;
    let (is_at_2, frame) = frame_fits(&host, page, &at_200);
    if is_resize_on {
        env.report.check(
            &name("the page's frame after the change to 2"),
            is_at_2,
            &frame,
        );
    } else {
        // The control: unless Chromium stays at the old scale here, the other round cannot
        // show the hidden resize at work.
        let detail = if is_at_2 {
            format!(
                "drawn at 2 all the same, so Chromium no longer needs the hidden resize: {frame}"
            )
        } else {
            format!("still drawn at the old scale: {frame}")
        };
        env.report.check(
            &name("without the hidden resize, Chromium keeps the old scale"),
            !is_at_2,
            detail,
        );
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
    let has_hidden_resize = rescale_traces
        .iter()
        .any(|line| line.starts_with("scale: hidden resize done"));
    env.report.note(
        &name("the display program on the change"),
        rescale_traces.join(" / "),
    );

    // A real resize redraws everything at the scale now: the reference.
    configure(&mut host, page, (screen_200.0, screen_200.1 - 1), true).await?;
    configure(&mut host, page, screen_200, true).await?;
    host.save_png(page, &out.join(format!("page-2-resized-{slug}.png")))?;
    let resized = &host.windows[&page];
    let diff = out.join(format!("page-2-diff-{slug}.png"));
    let (matches_resize, against_resize) = compare(&in_place, resized, &diff)?;
    if is_resize_on {
        env.report.check(
            &name("after the change, the page matches a fresh resize to the pixel"),
            matches_resize,
            &against_resize,
        );
    } else {
        env.report
            .note(&name("Chromium after the change"), &against_resize);
    }
    let (_, _, _, height) = host.windows[&page].rect;
    check_click(
        env,
        &mut host,
        (page, CLICK_AT_2),
        height,
        &seen,
        &name("a click lands where it was sent at 2"),
    )
    .await?;

    let _ = guest::sh(runtime, "pkill -f cm-perf-app/cm-perf || true").await;
    host.eof().await?;
    host.pump_for(Duration::from_secs(5)).await;
    Ok(Round {
        mode,
        frame,
        is_at_2,
        against_resize,
        matches_resize,
        has_hidden_resize,
    })
}

/// The page after the change (size and pixels) against `resized`, to the pixel; where they
/// differ goes to `diff` in red.
fn compare(
    (width, height, pixels): &(u32, u32, Vec<u8>),
    resized: &HostWindow,
    diff: &Path,
) -> anyhow::Result<(bool, String)> {
    if (*width, *height) != (resized.width, resized.height) {
        return Ok((
            false,
            format!(
                "the page after the change is {width}×{height} pixels, freshly resized {}×{}",
                resized.width, resized.height
            ),
        ));
    }
    let differ = Host::changed_pixels(pixels, &resized.pixels);
    let total = pixels.len() / 4;
    let note = format!(
        "{differ} of {total} pixels differ between the page after the change and freshly resized"
    );
    if differ == 0 {
        return Ok((true, note));
    }
    let pixels = differences(pixels, &resized.pixels);
    save_png(&pixels, *width, *height, diff)?;
    Ok((false, format!("{note}, in red in {}", diff.display())))
}

/// `after` (BGRA, premultiplied) dimmed, with the pixels where it differs from `before` in red.
fn differences(before: &[u8], after: &[u8]) -> Vec<u8> {
    before
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.as_chunks::<4>().0)
        .flat_map(|(before, after)| {
            if before == after {
                [after[0] / 3, after[1] / 3, after[2] / 3, after[3]]
            } else {
                [0, 0, 255, 255]
            }
        })
        .collect()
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

/// Clicks at `at` in window `id`, `height` logical pixels tall, and checks where the page saw
/// it: as many pixels higher as the page is shorter than the window (its menu bar), as the
/// page reported in `seen`.
async fn check_click(
    env: &mut Env,
    host: &mut Host,
    (id, at): (WindowId, (u32, u32)),
    height: u32,
    seen: &str,
    name: &str,
) -> anyhow::Result<()> {
    let menu = inner_size(seen).and_then(|(_, inner)| height.checked_sub(inner));
    let expected = menu.and_then(|menu| Some((at.0, at.1.checked_sub(menu)?)));
    let (is_pass, saw) = match click(host, id, at).await? {
        Some(landed) => (
            expected.is_some_and(|(x, y)| landed == format!("perf click {x},{y}")),
            format!("saw {landed:?}"),
        ),
        None => (
            false,
            format!(
                "its title stayed {:?} instead of clearing before the click",
                perf::title_of(host, id)
            ),
        ),
    };
    env.report.check(
        name,
        is_pass,
        format!(
            "sent {},{} in the window; the page starts {} lower (its menu bar) and {saw}",
            at.0,
            at.1,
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

/// Clicks at `at` and returns the page's title after it, cleared first so that what an earlier
/// click left cannot pass for this one: `None` when it would not clear.
async fn click(host: &mut Host, id: WindowId, at: (u32, u32)) -> anyhow::Result<Option<String>> {
    host.send(&ToGuest::KeyboardFocus { id: Some(id) }).await?;
    host.pump_for(Duration::from_millis(150)).await;
    perf::tap(host, KEY_F8).await?;
    host.pump_for(Duration::from_millis(300)).await;
    if perf::title_of(host, id) != "perf top" {
        return Ok(None);
    }
    host.send(&ToGuest::PointerMotion {
        id,
        x: f64::from(at.0),
        y: f64::from(at.1),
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
        host.pump_for(Duration::from_millis(80)).await;
    }
    host.pump_until(Duration::from_secs(5), |host| {
        perf::title_of(host, id).starts_with("perf click")
    })
    .await;
    Ok(Some(perf::title_of(host, id)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_differing_pixels_in_red_over_the_rest_dimmed() {
        let before = [30, 60, 90, 255, 9, 9, 9, 255, 0, 0, 0, 0];
        let after = [30, 60, 90, 255, 9, 9, 10, 255, 0, 0, 0, 0];
        assert_eq!(
            differences(&before, &after),
            [10, 20, 30, 255, 0, 0, 255, 255, 0, 0, 0, 0]
        );
    }

    #[test]
    fn reads_the_size_the_page_reports() {
        assert_eq!(inner_size("perf dpr=1.25 1200x772"), Some((1200, 772)));
        assert_eq!(inner_size("perf click 1,2"), None);
    }
}
