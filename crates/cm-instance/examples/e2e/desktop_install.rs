//! `desktop-install`: the app's own path to Claude Desktop, on the throwaway VM: the status
//! check, the root install from Anthropic's repository with our display program, and the
//! session launcher answering `hello`. Needs `E2E_DESKTOP_DISPLAY`, the display program built
//! for this Mac's Linux (`aarch64-unknown-linux-musl`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Context;
use bytes::Bytes;
use cm_desktop_wire::{Decoder, ToGuest, ToHost};
use cm_instance::{DesktopAssets, DesktopButtons, DesktopProgress, InstanceRuntime, SessionEvent};
use cm_model::DesktopApp;

use crate::env::Env;
use crate::guest;
use crate::timeline::Timeline;

const FIRST_WINDOW_LIMIT: Duration = Duration::from_secs(120);

pub async fn install(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    // The install waits for provisioning itself, and only when it needs apt.
    let display = std::env::var_os("E2E_DESKTOP_DISPLAY")
        .map(PathBuf::from)
        .context("set E2E_DESKTOP_DISPLAY to the display program built for Linux")?;
    let assets = DesktopAssets::new(display);

    let before = runtime
        .desktop_installed(&assets, DesktopApp::Claude)
        .await?;
    let started = Instant::now();
    let mut last = DesktopProgress {
        received: 0,
        total: None,
    };
    let mut updates = 0u32;
    let outcome = runtime
        .install_desktop(&assets, DesktopApp::Claude, &mut |progress| {
            last = progress;
            updates += 1;
        })
        .await;
    let took = started.elapsed();
    env.report.check(
        "desktop install through the app's path",
        outcome.is_ok(),
        format!(
            "installed before: {before}; {:.1} s; {updates} progress updates, last {} of {:?} bytes; {}",
            took.as_secs_f64(),
            last.received,
            last.total,
            outcome
                .as_ref()
                .map_or_else(|error| format!("{error:#}"), |()| "ok".to_owned())
        ),
    );
    outcome?;

    let after = runtime
        .desktop_installed(&assets, DesktopApp::Claude)
        .await?;
    let files = guest::sh(
        runtime,
        "dpkg-query -W -f='${Version}' claude-desktop; echo; ls -l /usr/local/libexec/cm/cm-desktop-display /usr/local/libexec/cm/cm-desktop-session /usr/share/xdg-desktop-portal/portals/claudemanager.portal /usr/share/xdg-desktop-portal/claudemanager-portals.conf | awk '{print $1, $3, $NF}'; sudo -n cat /var/lib/cm/desktop/state 2>/dev/null | head -5",
    )
    .await?;
    env.report.check(
        "desktop reported installed afterwards",
        after,
        files.stdout.trim().replace('\n', " / "),
    );

    let again = Instant::now();
    runtime
        .install_desktop(&assets, DesktopApp::Claude, &mut |_| {})
        .await
        .context("a second install")?;
    env.report.check(
        "a second install changes nothing",
        again.elapsed() < Duration::from_secs(30),
        format!("{:.1} s", again.elapsed().as_secs_f64()),
    );

    first_window(env, runtime).await
}

/// Opens the session as the daemon does and waits for Claude Desktop's first window.
async fn first_window(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let mut session = runtime.open_desktop_session(DesktopButtons::Hidden).await?;
    let input = session.input().clone();
    input
        .write(Bytes::from(format!("{}\n", "ab".repeat(32))))
        .await?;
    let hello = ToGuest::Hello {
        version: cm_desktop_wire::VERSION,
        scale: 2,
        output_width: 1440,
        output_height: 900,
        dark: false,
        frames_in_flight: cm_desktop_wire::MAX_FRAMES_IN_FLIGHT,
        scale_120: None,
        work_area: None,
        sound: false,
    };
    input
        .write(Bytes::from(cm_desktop_wire::encode(&hello, b"")?))
        .await?;
    let started = Instant::now();
    let mut decoder = Decoder::new();
    let mut seen = Vec::new();
    let mut window = None;
    let outcome = tokio::time::timeout(FIRST_WINDOW_LIMIT, async {
        while let Some(event) = session.recv().await {
            match event {
                SessionEvent::Stdout(bytes) => {
                    decoder.push(&bytes);
                    while let Some((message, payload)) = decoder.next::<ToHost>()? {
                        message.validate(payload.len())?;
                        match &message {
                            ToHost::Hello { app_version, .. } => {
                                seen.push(format!(
                                    "hello {}",
                                    app_version.as_deref().unwrap_or("?")
                                ));
                            }
                            ToHost::Window { width, height, .. } => {
                                window = Some((*width, *height));
                            }
                            ToHost::Frame { id, serial, .. } => {
                                let done = ToGuest::FrameDone {
                                    id: *id,
                                    serial: *serial,
                                };
                                input
                                    .write(Bytes::from(cm_desktop_wire::encode(&done, b"")?))
                                    .await?;
                                if window.is_some() {
                                    return Ok::<_, anyhow::Error>(());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                SessionEvent::Exit(status) => anyhow::bail!("the session ended: {status:?}"),
                _ => {}
            }
        }
        anyhow::bail!("the session closed")
    })
    .await;
    let _ = input.eof().await;
    let detail = format!(
        "{:.1} s; {}; window {:?}",
        started.elapsed().as_secs_f64(),
        seen.join(", "),
        window
    );
    let is_shown = matches!(outcome, Ok(Ok(())));
    env.report.check(
        "the launcher shows Claude Desktop's first window",
        is_shown,
        detail,
    );
    Ok(())
}
