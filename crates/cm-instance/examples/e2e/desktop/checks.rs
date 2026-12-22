//! `e2e desktop`: Claude Desktop shown through `cm-desktop-display`, with this test as the
//! app's windows. Never signs in.

use std::time::{Duration, Instant};

use cm_desktop_wire::{ToGuest, ToHost, VERSION, WindowId};
use cm_instance::InstanceRuntime;

use crate::desktop::host::{Host, SESSION, kind};
use crate::desktop::{input, lifecycle, measure, menus, prepare, reveal, transfer, windows};
use crate::env::Env;
use crate::guest;

pub const SCALE: u32 = 2;
pub const SCREEN: (u32, u32) = (1440, 900);

pub async fn desktop(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let app_version = prepare::install(env, runtime).await?;
    let secret = prepare::keyring_secret(env)?;
    if std::env::var_os("E2E_DESKTOP_RESET_KEYRING").is_some() {
        crate::guest::sh(runtime, "rm -f ~/.local/share/keyrings/login.keyring").await?;
    }
    reveal::point_downloads(env, runtime).await?;
    let out = env.path("desktop");
    let started = Instant::now();
    let mut host = Host::open(runtime, "hidden", &secret, &[]).await?;
    host.send(&ToGuest::Hello {
        version: VERSION,
        scale: SCALE,
        output_width: SCREEN.0,
        output_height: SCREEN.1,
        dark: false,
        frames_in_flight: cm_desktop_wire::MAX_FRAMES_IN_FLIGHT,
        scale_120: None,
        work_area: None,
        sound: false,
    })
    .await?;

    let has_hello = host
        .pump_until(Duration::from_secs(30), |host| {
            host.messages
                .iter()
                .any(|message| matches!(message, ToHost::Hello { .. }))
        })
        .await;
    let hello = host.messages.iter().find_map(|message| match message {
        ToHost::Hello {
            version,
            app_version,
            ..
        } => Some((*version, app_version.clone())),
        _ => None,
    });
    env.report.check(
        "desktop: hello from Linux",
        has_hello
            && hello.as_ref().is_some_and(|(version, app)| {
                *version == VERSION && app.as_deref() == Some(app_version.as_str())
            }),
        format!("{hello:?}; dpkg says {app_version}"),
    );

    let has_icon = host
        .pump_until(Duration::from_secs(10), |host| host.app_icon.is_some())
        .await;
    let icon = host
        .app_icon
        .as_deref()
        .filter(|_| has_icon)
        .and_then(|png| image::load_from_memory_with_format(png, image::ImageFormat::Png).ok());
    env.report.check(
        "desktop: Claude Desktop's icon after hello",
        icon.as_ref()
            .is_some_and(|icon| icon.width() >= 128 && icon.width() == icon.height()),
        format!(
            "{} bytes, {:?}",
            host.app_icon.as_ref().map_or(0, Vec::len),
            icon.map(|icon| (icon.width(), icon.height()))
        ),
    );

    let has_frame = host
        .pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    let first_frame = host.first_frame.map(|at| at.duration_since(started));
    let Some(id) = host.toplevel().filter(|_| has_frame) else {
        finish_failed(env, &host, "desktop: first frame of a toplevel");
        return Ok(());
    };
    env.report.check(
        "desktop: first frame of the main window",
        true,
        format!(
            "{:.1} s after opening the session",
            first_frame.unwrap_or_default().as_secs_f64()
        ),
    );
    host.settle(Duration::from_secs(3), Duration::from_secs(60))
        .await;
    let path = out.join("01-start.png");
    host.save_png(id, &path)?;
    let window = &host.windows[&id];
    env.report.check(
        "desktop: frame size matches the window at scale 2",
        window.width == window.rect.2 * SCALE && window.height == window.rect.3 * SCALE,
        format!(
            "window {}×{} logical, frame {}×{} at scale {}, title {:?}; {}",
            window.rect.2,
            window.rect.3,
            window.width,
            window.height,
            window.scale,
            window.title,
            path.display()
        ),
    );
    note_messages(env, &host, 0, "desktop: messages at start");
    check_corners(
        env,
        &host,
        id,
        "desktop: the window's corners are opaque (tiled, square)",
    );

    resize(env, &mut host, id).await?;
    measure::idle(env, runtime, &mut host).await?;
    input::sign_in_page(env, &mut host, id).await?;
    input::typing(env, &mut host, id).await?;
    transfer::paste_image(env, &mut host, id).await?;
    transfer::files(env, runtime, &mut host, id).await?;
    windows::popup(env, &mut host, id).await?;
    menus::menus_again(env, &mut host, id).await?;
    menus::second_toplevel(env, &mut host, id).await?;
    lifecycle::open_uri(env, &mut host, id).await?;
    measure::open_url(env, runtime, &mut host).await?;
    measure::open_paths(env, runtime, &mut host).await?;
    reveal::reveal(env, runtime, &mut host, id).await?;
    measure::memory(env, runtime).await?;
    let id = menus::app_restart(env, &mut host, id).await?;
    lifecycle::inspect_mains(env, runtime).await?;
    host.settle(Duration::from_secs(2), Duration::from_secs(30))
        .await;
    lifecycle::left_behind(env, runtime, &mut host).await?;
    menus::restart(env, runtime, &mut host, id).await?;
    close(env, runtime, &mut host).await?;
    let keyrings = lifecycle::plant_foreign_keyring(runtime).await?;
    let result = second_session(env, runtime, &secret, &keyrings).await;
    lifecycle::restore_keyring(env, runtime).await?;
    let size = result?;
    lifecycle::same_size_again(env, runtime, &secret, size).await
}

async fn resize(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    let target = (1100, 760);
    host.send(&ToGuest::Configure {
        id,
        width: target.0,
        height: target.1,
        activated: true,
        maximized: false,
        fullscreen: false,
    })
    .await?;
    let is_resized = host
        .pump_until(Duration::from_secs(15), |host| {
            host.windows.get(&id).is_some_and(|window| {
                window.rect.2 == target.0
                    && window.width == target.0 * SCALE
                    && window.height == target.1 * SCALE
            })
        })
        .await;
    host.settle(Duration::from_secs(2), Duration::from_secs(20))
        .await;
    let path = env.path("desktop/02-resized.png");
    host.save_png(id, &path)?;
    let window = &host.windows[&id];
    env.report.check(
        "desktop: a configure resizes the window and its frames",
        is_resized,
        format!(
            "asked {}×{}, window {}×{}, frame {}×{}; {}",
            target.0,
            target.1,
            window.rect.2,
            window.rect.3,
            window.width,
            window.height,
            path.display()
        ),
    );

    // The same size again: the next frame must still be whole (the shell recovers with it).
    let frames = host.windows[&id].frames;
    host.send(&ToGuest::Configure {
        id,
        width: target.0,
        height: target.1,
        activated: true,
        maximized: false,
        fullscreen: false,
    })
    .await?;
    host.pump_until(Duration::from_secs(5), |host| {
        host.windows
            .get(&id)
            .is_some_and(|window| window.frames > frames)
    })
    .await;
    let window = &host.windows[&id];
    env.report.check(
        "desktop: after a configure of the same size the next frame is whole",
        window.frames > frames && window.was_last_whole,
        format!(
            "{} new frames, whole: {}",
            window.frames - frames,
            window.was_last_whole
        ),
    );

    // A live resize: a new size every 50 ms for 4 s, as dragging a corner would.
    let (frames, bytes, wire) = (host.frames, host.payload_bytes, host.wire_bytes);
    let start = Instant::now();
    let mut step = 0u32;
    while start.elapsed() < Duration::from_secs(4) {
        step += 1;
        let width = 1000 + (step * 37) % 400;
        let height = 700 + (step * 23) % 200;
        host.send(&ToGuest::Configure {
            id,
            width,
            height,
            activated: true,
            maximized: false,
            fullscreen: false,
        })
        .await?;
        host.pump_for(Duration::from_millis(50)).await;
    }
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let seconds = start.elapsed().as_secs_f64();
    env.report.note(
        "desktop: live resize",
        format!(
            "{step} sizes in {seconds:.1} s: {} frames ({:.1}/s), {:.1} MB/s compressed, {:.1} MB/s on the channel",
            host.frames - frames,
            (host.frames - frames) as f64 / seconds,
            (host.payload_bytes - bytes) as f64 / seconds / 1e6,
            (host.wire_bytes - wire) as f64 / seconds / 1e6,
        ),
    );
    host.send(&ToGuest::Configure {
        id,
        width: 1200,
        height: 800,
        activated: true,
        maximized: false,
        fullscreen: false,
    })
    .await?;
    host.settle(Duration::from_secs(2), Duration::from_secs(20))
        .await;
    Ok(())
}

async fn close(env: &mut Env, runtime: &InstanceRuntime, host: &mut Host) -> anyhow::Result<()> {
    let start = Instant::now();
    host.eof().await?;
    host.pump_until(Duration::from_secs(20), |host| host.exit.is_some())
        .await;
    let left = crate::guest::sh(
        runtime,
        "sleep 1; for name in claude-desktop chrome_crashpad gnome-keyring-d cm-desktop-disp; do printf '%s=%s ' $name $(pgrep -c -x $name); done; echo folders=$(ls -d /run/user/$(id -u)/cm-desktop.* /tmp/cm-desktop-$(id -u)/cm-desktop.* 2>/dev/null | wc -l) transfers=$(ls ~/.cache/cm-desktop/transfers 2>/dev/null | wc -l)",
    )
    .await?;
    let counts: Vec<&str> = left.stdout.split_whitespace().collect();
    env.report.check(
        "desktop: closing stdin stops the app and removes the session folder",
        host.exit.is_some() && counts.iter().all(|count| count.ends_with("=0")),
        format!(
            "exit {:?} after {:.1} s; app processes and session folders left: {counts:?}",
            host.exit,
            start.elapsed().as_secs_f64()
        ),
    );
    save_stderr(env, host);
    Ok(())
}

/// A second session with Linux's own window buttons (as on Windows), over a login keyring
/// made with another password: it is moved aside without a prompt.
async fn second_session(
    env: &mut Env,
    runtime: &InstanceRuntime,
    secret: &str,
    keyrings: &str,
) -> anyhow::Result<Option<(u32, u32)>> {
    let started = Instant::now();
    // The Code tab's plugin folder and shell prefix; the session launcher stands in for the
    // real prefix (any root-owned program will do for checking the environment).
    let plugin = guest::sh(
        runtime,
        "d=$HOME/.cache/cm-desktop/plugin-e2e; mkdir -p \"$d\" && chmod 700 \"$d\" && echo \"$d\"",
    )
    .await?;
    let plugin = plugin.stdout.trim().to_owned();
    let mut host = Host::open(
        runtime,
        "default",
        secret,
        &["--plugin-dir", &plugin, "--shell-prefix", SESSION],
    )
    .await?;
    host.send(&ToGuest::Hello {
        version: VERSION,
        scale: SCALE,
        output_width: SCREEN.0,
        output_height: SCREEN.1,
        dark: false,
        frames_in_flight: cm_desktop_wire::MAX_FRAMES_IN_FLIGHT,
        scale_120: None,
        work_area: None,
        sound: false,
    })
    .await?;
    host.pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    let Some(id) = host.toplevel() else {
        finish_failed(env, &host, "desktop: second session shows the main window");
        return Ok(None);
    };
    let first_frame = host.first_frame.map(|at| at.duration_since(started));
    host.settle(Duration::from_secs(3), Duration::from_secs(60))
        .await;
    let path = env.path("desktop/06-buttons-default.png");
    host.save_png(id, &path)?;
    let titles: Vec<Option<String>> = host
        .windows
        .values()
        .map(|window| window.title.clone())
        .collect();
    env.report.note(
        "desktop: second session (buttons default)",
        format!(
            "first frame {:.1} s; {}",
            first_frame.unwrap_or_default().as_secs_f64(),
            path.display()
        ),
    );
    let stderr = String::from_utf8_lossy(&host.stderr).into_owned();
    lifecycle::check_recovered_keyring(env, runtime, keyrings, &titles, &stderr).await?;
    check_corners(
        env,
        &host,
        id,
        "desktop: corners stay opaque with Linux's own buttons",
    );
    // Chromium writes its process title over the memory `/proc/<pid>/environ` shows, so the
    // main process's environment is read from the crash handler it starts (a plain execve,
    // no title). Root: Chromium makes its processes non-dumpable.
    let environ = guest::root(
        runtime,
        "for p in $(pgrep -x claude-desktop) $(pgrep -x chrome_crashpad); do tr '\\0' '\\n' < /proc/$p/environ | grep -E '^CLAUDE_CODE_(PLUGIN_DIRS|SHELL_PREFIX)=' | sed \"s/^/$(cat /proc/$p/comm) /\"; done | sort -u",
    )
    .await?;
    let lines: Vec<&str> = environ.stdout.lines().collect();
    let reaches = |wanted: String| lines.iter().any(|line| line.ends_with(&wanted));
    env.report.check(
        "desktop: the Code tab's plugin folder and shell prefix reach claude-desktop",
        reaches(format!(" CLAUDE_CODE_PLUGIN_DIRS={plugin}"))
            && reaches(format!(" CLAUDE_CODE_SHELL_PREFIX={SESSION}")),
        format!("{lines:?} (process name, variable; the Code tab's CLI starts only after sign-in)"),
    );
    let size = host
        .windows
        .get(&id)
        .map(|window| (window.rect.2, window.rect.3));
    lifecycle::note_maps(
        env,
        &host,
        "desktop: the second session's window as it mapped",
    );
    windows::activate_and_close(env, &mut host, id).await?;
    if host.exit.is_none() {
        host.eof().await?;
        host.pump_until(Duration::from_secs(20), |host| host.exit.is_some())
            .await;
    }
    let _ = std::fs::write(env.path("desktop/display-stderr-2.txt"), &host.stderr);
    let lines = String::from_utf8_lossy(&host.stderr).lines().count();
    env.report.note(
        "desktop: stderr of the second session",
        format!("{lines} lines"),
    );
    Ok(size)
}

/// Transparent corners show as black wedges in the Mac's window frame.
fn check_corners(env: &mut Env, host: &Host, id: WindowId, name: &str) {
    let alphas = host
        .windows
        .get(&id)
        .map(|window| window.corner_alphas())
        .unwrap_or_default();
    env.report.check(
        name,
        alphas == [255; 4],
        format!("alpha at top-left, top-right, bottom-left, bottom-right: {alphas:?}"),
    );
}

pub fn finish_failed(env: &mut Env, host: &Host, name: &str) {
    env.report.check(
        name,
        false,
        format!(
            "exit {:?}, error {:?}, {} messages: {:?}",
            host.exit,
            host.error,
            host.messages.len(),
            host.messages.iter().map(kind).collect::<Vec<_>>()
        ),
    );
    save_stderr(env, host);
}

pub fn note_messages(env: &mut Env, host: &Host, since: usize, name: &str) {
    let summary: Vec<String> = host
        .messages_since(since)
        .iter()
        .map(|message| match message {
            ToHost::Clipboard { text } => format!("clipboard({} bytes)", text.len()),
            ToHost::OpenUrl { .. } => "open_url".to_owned(),
            other => serde_json::to_string(other).unwrap_or_default(),
        })
        .collect();
    env.report.note(name, summary.join(" "));
}

/// The display program's own diagnostics, kept for reading after the run; the daemon logs at
/// most 200 lines of them.
pub fn save_stderr(env: &mut Env, host: &Host) {
    let _ = std::fs::write(env.path("desktop/display-stderr.txt"), &host.stderr);
    let lines = String::from_utf8_lossy(&host.stderr).lines().count();
    env.report
        .note("desktop: stderr of the session", format!("{lines} lines"));
}
