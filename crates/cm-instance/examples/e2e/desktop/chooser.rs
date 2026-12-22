//! `e2e desktop-chooser`: Claude Desktop's folder chooser answered by this test as the app's
//! picker, and file choosers left to GTK's portal. Never signs in.
//!
//! Through the app (Ctrl+Shift+O, Alt+Ctrl+Shift+O), through the portal frontend (proves
//! `claudemanager-portals.conf` routes folder choosers here) and straight at the backend with
//! `gdbus` (answers, listings, the cancel floor, closing, forwarding to GTK).

use std::time::{Duration, Instant};

use cm_desktop_wire::{ListingError, Role, ToGuest, ToHost, VERSION, WindowId};
use cm_instance::InstanceRuntime;

use crate::desktop::checks::{SCALE, SCREEN, finish_failed};
use crate::desktop::host::Host;
use crate::desktop::input::{KEY_LEFTCTRL, tap};
use crate::desktop::portal_calls::Bus;
use crate::desktop::{chooser_checks, prepare};
use crate::env::Env;
use crate::guest;

const KEY_LEFTSHIFT: u32 = 42;
const KEY_LEFTALT: u32 = 56;
const KEY_O: u32 = 24;
const KEY_ESC: u32 = 1;

/// What this test knows about the folders it set up.
pub struct Folders {
    /// The user's home in Linux.
    pub home: String,
    /// A folder in the shared `desktop/files`, with a space and a CJK name.
    pub picked: String,
}

pub async fn chooser(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    prepare::install(env, runtime).await?;
    let secret = prepare::keyring_secret(env)?;
    let picked = env.path("desktop/files").canonicalize()?.join("選 folder");
    std::fs::create_dir_all(&picked)?;
    let made = guest::sh(
        runtime,
        "cd && rm -rf cm-chooser-e2e && mkdir -p cm-chooser-e2e/beta cm-chooser-e2e/Alpha 'cm-chooser-e2e/gamma 10' 'cm-chooser-e2e/gamma 9' && touch cm-chooser-e2e/file.txt && ln -s beta cm-chooser-e2e/link && ln -s file.txt cm-chooser-e2e/file-link && printf %s \"$HOME\"",
    )
    .await?;
    let folders = Folders {
        home: made.stdout.trim().to_owned(),
        picked: picked.to_string_lossy().into_owned(),
    };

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
    host.pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    let Some(id) = host.toplevel() else {
        finish_failed(env, &host, "desktop chooser: the main window shows");
        return Ok(());
    };
    host.settle(Duration::from_secs(3), Duration::from_secs(60))
        .await;
    let bus = Bus::find(runtime).await?;

    open_folder(env, &mut host, id, &folders).await?;
    open_file(env, &mut host, id).await?;
    chooser_checks::frontend(env, runtime, &mut host, &bus, &folders).await?;
    chooser_checks::answer(env, runtime, &mut host, &bus, &folders).await?;
    chooser_checks::floor(env, runtime, &mut host, &bus).await?;
    chooser_checks::close(env, runtime, &mut host, &bus).await?;
    chooser_checks::forwarded(env, runtime, &mut host, &bus).await?;

    host.eof().await?;
    host.pump_until(Duration::from_secs(20), |host| host.exit.is_some())
        .await;
    let stderr = String::from_utf8_lossy(&host.stderr).into_owned();
    let _ = std::fs::write(env.path("desktop/display-stderr-chooser.txt"), &stderr);
    let chooser_lines: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("folder") || line.contains("chooser"))
        .collect();
    env.report.check(
        "desktop chooser: the display program logs no paths, titles or links",
        !stderr.contains(&folders.home)
            && !stderr.contains("選")
            && !stderr.contains("file://")
            && !stderr.contains("Pick")
            && host.exit.is_some(),
        format!(
            "{} stderr lines, {} about choosers: {chooser_lines:?}; exit {:?}",
            stderr.lines().count(),
            chooser_lines.len(),
            host.exit
        ),
    );
    Ok(())
}

/// File → Open Folder… (Ctrl+Shift+O), the way a person opens a folder: the picker is asked,
/// and Claude Desktop takes the answer without its "the file picker may not have opened" box.
async fn open_folder(
    env: &mut Env,
    host: &mut Host,
    id: WindowId,
    folders: &Folders,
) -> anyhow::Result<()> {
    host.send(&ToGuest::KeyboardFocus { id: Some(id) }).await?;
    host.pump_for(Duration::from_millis(300)).await;
    let since = host.messages.len();
    tap(host, KEY_O, &[KEY_LEFTCTRL, KEY_LEFTSHIFT]).await?;
    host.pump_until(Duration::from_secs(10), |host| {
        chooser_checks::asked(host, since).is_some()
    })
    .await;
    let Some(asked) = chooser_checks::asked(host, since) else {
        let path = env.path("desktop/20-open-folder-nothing.png");
        let _ = host.save_png(id, &path);
        env.report.note(
            "desktop chooser: Ctrl+Shift+O (Open Folder…)",
            format!(
                "no choose_folders within 10 s (the app may need a sign-in for it); {}",
                path.display()
            ),
        );
        return Ok(());
    };
    env.report.check(
        "desktop chooser: Open Folder… asks this computer for one folder",
        !asked.multiple && asked.home == folders.home,
        format!("{asked:?}"),
    );
    let before = toplevels(host);
    let started = Instant::now();
    host.send(&ToGuest::Chosen {
        request: asked.request,
        folders: vec![folders.picked.clone()],
    })
    .await?;
    host.pump_for(Duration::from_secs(3)).await;
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let path = env.path("desktop/21-open-folder-chosen.png");
    host.save_png(id, &path)?;
    let appeared: Vec<(WindowId, Option<String>)> = toplevels(host)
        .into_iter()
        .filter(|window| !before.contains(window))
        .collect();
    env.report.check(
        "desktop chooser: after the answer no dialog appears (no \"picker may not have opened\")",
        appeared.is_empty() && host.exit.is_none(),
        format!(
            "new toplevels {appeared:?} within {:.1} s; {}",
            started.elapsed().as_secs_f64(),
            path.display()
        ),
    );
    close_toplevels(host, &appeared).await?;
    // The app asks whether to trust the folder, in its page: Escape says no.
    tap(host, KEY_ESC, &[]).await?;
    host.settle(Duration::from_millis(500), Duration::from_secs(5))
        .await;
    Ok(())
}

/// File → Open File… (Alt+Ctrl+Shift+O) is not a folder chooser: GTK's dialog opens as
/// before, and Escape closes it.
async fn open_file(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    host.send(&ToGuest::KeyboardFocus { id: Some(id) }).await?;
    host.pump_for(Duration::from_millis(300)).await;
    let since = host.messages.len();
    let before = toplevels(host);
    tap(host, KEY_O, &[KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_LEFTALT]).await?;
    let dialog = |host: &Host| new_toplevel(host, &before);
    host.pump_until(Duration::from_secs(20), |host| dialog(host).is_some())
        .await;
    let Some(dialog) = dialog(host) else {
        let path = env.path("desktop/22-open-file-nothing.png");
        let _ = host.save_png(id, &path);
        env.report.check(
            "desktop chooser: Open File… shows GTK's file chooser",
            false,
            format!(
                "no new toplevel within 20 s; asked this computer: {}; {}",
                chooser_checks::asked(host, since).is_some(),
                path.display()
            ),
        );
        return Ok(());
    };
    host.settle(Duration::from_millis(800), Duration::from_secs(10))
        .await;
    let path = env.path("desktop/22-open-file-gtk.png");
    host.save_png(dialog, &path)?;
    let title = host
        .windows
        .get(&dialog)
        .and_then(|window| window.title.clone());
    host.send(&ToGuest::KeyboardFocus { id: Some(dialog) })
        .await?;
    host.pump_for(Duration::from_millis(300)).await;
    tap(host, KEY_ESC, &[]).await?;
    let is_closed = host
        .pump_until(Duration::from_secs(10), |host| {
            !host.windows.contains_key(&dialog)
        })
        .await;
    if !is_closed {
        host.send(&ToGuest::CloseRequest { id: dialog }).await?;
        host.pump_until(Duration::from_secs(5), |host| {
            !host.windows.contains_key(&dialog)
        })
        .await;
    }
    env.report.check(
        "desktop chooser: Open File… shows GTK's file chooser, not this computer's picker",
        chooser_checks::asked(host, since).is_none() && is_closed,
        format!(
            "dialog {dialog} titled {title:?}; Escape closed it: {is_closed}; {}",
            path.display()
        ),
    );
    Ok(())
}

pub fn toplevels(host: &Host) -> Vec<(WindowId, Option<String>)> {
    host.windows
        .iter()
        .filter(|(_, window)| window.role == Role::Toplevel)
        .map(|(id, window)| (*id, window.title.clone()))
        .collect()
}

/// A toplevel with pixels that was not there `before`.
pub fn new_toplevel(host: &Host, before: &[(WindowId, Option<String>)]) -> Option<WindowId> {
    host.windows
        .iter()
        .find(|(id, window)| {
            window.role == Role::Toplevel
                && window.frames > 0
                && !before.iter().any(|(other, _)| other == *id)
        })
        .map(|(id, _)| *id)
}

async fn close_toplevels(
    host: &mut Host,
    windows: &[(WindowId, Option<String>)],
) -> anyhow::Result<()> {
    for (id, _) in windows {
        host.send(&ToGuest::CloseRequest { id: *id }).await?;
    }
    host.pump_for(Duration::from_secs(1)).await;
    Ok(())
}

/// A listing's answer, for the checks.
pub fn listed(
    host: &Host,
    since: usize,
    wanted: u32,
) -> Option<(String, Vec<String>, bool, Option<ListingError>)> {
    host.messages_since(since)
        .iter()
        .find_map(|message| match message {
            ToHost::Folders {
                listing,
                path,
                entries,
                truncated,
                error,
            } if *listing == wanted => Some((path.clone(), entries.clone(), *truncated, *error)),
            _ => None,
        })
}
