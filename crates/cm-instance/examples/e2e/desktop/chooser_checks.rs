//! The portal backend called with `gdbus` while this test answers as the app's picker.

use std::time::{Duration, Instant};

use cm_desktop_wire::{ListingError, ToGuest, ToHost};
use cm_instance::InstanceRuntime;

use crate::desktop::chooser::{Folders, listed, new_toplevel, toplevels};
use crate::desktop::host::Host;
use crate::desktop::portal_calls::Bus;
use crate::env::Env;

const ASK_LIMIT: Duration = Duration::from_secs(10);
const ANSWER_LIMIT: Duration = Duration::from_secs(30);
const FLOOR_MS: u64 = 500;

/// A `choose_folders` as this test received it.
#[derive(Debug, Clone)]
pub struct Asked {
    pub request: u32,
    pub title: String,
    pub accept_label: Option<String>,
    pub multiple: bool,
    pub current_folder: Option<String>,
    pub home: String,
}

pub fn asked(host: &Host, since: usize) -> Option<Asked> {
    host.messages_since(since)
        .iter()
        .find_map(|message| match message {
            ToHost::ChooseFolders {
                request,
                title,
                accept_label,
                multiple,
                current_folder,
                home,
            } => Some(Asked {
                request: *request,
                title: title.clone(),
                accept_label: accept_label.clone(),
                multiple: *multiple,
                current_folder: current_folder.clone(),
                home: home.clone(),
            }),
            _ => None,
        })
}

fn withdrawn(host: &Host, since: usize, wanted: u32) -> bool {
    host.messages_since(since)
        .iter()
        .any(|message| matches!(message, ToHost::ChooseClosed { request } if *request == wanted))
}

async fn wait_asked(host: &mut Host, since: usize) -> Option<Asked> {
    host.pump_until(ASK_LIMIT, |host| asked(host, since).is_some())
        .await;
    asked(host, since)
}

/// Through xdg-desktop-portal, as Claude Desktop calls it: the folder chooser reaches this
/// computer, so `claudemanager-portals.conf` routes it here. `gdbus` leaves right away, and
/// the frontend closes the requests of a caller that left.
pub async fn frontend(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    bus: &Bus,
    folders: &Folders,
) -> anyhow::Result<()> {
    let since = host.messages.len();
    let handle = bus.frontend_open(runtime, "{'directory': <true>}").await?;
    let asked = wait_asked(host, since).await;
    let request = asked.as_ref().map_or(0, |asked| asked.request);
    let is_withdrawn = host
        .pump_until(Duration::from_secs(5), |host| {
            withdrawn(host, since, request)
        })
        .await;
    if asked.is_some() && !is_withdrawn {
        host.send(&ToGuest::Chosen {
            request,
            folders: Vec::new(),
        })
        .await?;
        host.pump_for(Duration::from_secs(1)).await;
    }
    env.report.check(
        "desktop chooser: the portal frontend routes a folder chooser to this computer",
        asked.as_ref().is_some_and(|asked| {
            asked.title == "Pick"
                && !asked.multiple
                && asked.accept_label.is_none()
                && asked.current_folder.is_none()
                && asked.home == folders.home
        }),
        format!(
            "frontend answered {handle:?}; {asked:?}; withdrawn when gdbus left: {is_withdrawn}"
        ),
    );
    Ok(())
}

/// The whole round: options as sent, Linux listings while the picker is open, the answer
/// as `file://` URIs (a missing folder dropped), and no listings after it.
pub async fn answer(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    bus: &Bus,
    folders: &Folders,
) -> anyhow::Result<()> {
    let home = &folders.home;
    let since = host.messages.len();
    let options = format!(
        "{{'directory': <true>, 'multiple': <true>, 'accept_label': <'_Use'>, 'current_folder': <b'{home}/cm-chooser-e2e/'>, 'modal': <true>}}"
    );
    let handle = "/org/freedesktop/portal/desktop/request/e2e/answer";
    bus.start(
        runtime,
        "answer",
        "OpenFile",
        handle,
        "E2E folders",
        &options,
    )
    .await?;
    let Some(asked) = wait_asked(host, since).await else {
        env.report.check(
            "desktop chooser: a backend call asks this computer",
            false,
            "no choose_folders",
        );
        return Ok(());
    };
    env.report.check(
        "desktop chooser: the options reach this computer as sent",
        asked.title == "E2E folders"
            && asked.accept_label.as_deref() == Some("Use")
            && asked.multiple
            && asked.current_folder.as_deref() == Some(format!("{home}/cm-chooser-e2e").as_str()),
        format!("{asked:?}"),
    );

    let base = format!("{home}/cm-chooser-e2e");
    let asks = [
        (1, home.clone()),
        (2, base.clone()),
        (3, "/nonexistent-cm-e2e".to_owned()),
        (4, format!("{base}/file.txt")),
        (5, "/".to_owned()),
    ];
    let started = Instant::now();
    for (listing, path) in &asks {
        host.send(&ToGuest::ListFolders {
            listing: *listing,
            path: path.clone(),
        })
        .await?;
    }
    host.pump_until(Duration::from_secs(10), |host| {
        asks.iter()
            .all(|(listing, _)| listed(host, since, *listing).is_some())
    })
    .await;
    let took = started.elapsed();
    let results: Vec<_> = asks
        .iter()
        .map(|(listing, _)| listed(host, since, *listing))
        .collect();
    let names = |list: &[&str]| {
        list.iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
    };
    let is_right = matches!(&results[0], Some((path, entries, _, None)) if path == home && entries.iter().any(|name| name == "cm-chooser-e2e"))
        && matches!(&results[1], Some((path, entries, false, None)) if *path == base && *entries == names(&["Alpha", "beta", "gamma 9", "gamma 10", "link"]))
        && matches!(&results[2], Some((_, entries, _, Some(ListingError::Missing))) if entries.is_empty())
        && matches!(&results[3], Some((_, _, _, Some(ListingError::NotFolder))))
        && matches!(&results[4], Some((path, entries, _, None)) if path == "/" && entries.iter().any(|name| name == "usr"));
    env.report.check(
        "desktop chooser: Linux lists folders only, in order, with reasons for the rest",
        is_right,
        format!(
            "5 listings in {:.0} ms: home has {:?} entries, test folder {:?}, missing {:?}, file {:?}, root {:?} entries",
            took.as_secs_f64() * 1000.0,
            results[0].as_ref().map(|(_, entries, _, _)| entries.len()),
            results[1].as_ref().map(|(_, entries, _, error)| (entries.clone(), *error)),
            results[2].as_ref().map(|(_, _, _, error)| *error),
            results[3].as_ref().map(|(_, _, _, error)| *error),
            results[4].as_ref().map(|(_, entries, _, error)| (entries.len(), *error)),
        ),
    );

    let started = Instant::now();
    host.send(&ToGuest::Chosen {
        request: asked.request,
        folders: vec![
            folders.picked.clone(),
            "/nonexistent-cm-e2e/chosen".to_owned(),
        ],
    })
    .await?;
    let reply = bus.answer(runtime, "answer", ANSWER_LIMIT).await?;
    let expected = file_uri(&folders.picked);
    env.report.check(
        "desktop chooser: the answer is the existing folder as a file:// URI",
        reply.response() == Some(0) && reply.output.contains(&format!("'uris': <['{expected}']>")),
        format!(
            "{:?} after {:.1} s (a missing folder waits ~3 s for a mount)",
            reply.output,
            started.elapsed().as_secs_f64()
        ),
    );

    let since = host.messages.len();
    host.send(&ToGuest::ListFolders {
        listing: 6,
        path: home.clone(),
    })
    .await?;
    host.pump_until(Duration::from_secs(5), |host| {
        listed(host, since, 6).is_some()
    })
    .await;
    let after = listed(host, since, 6);
    env.report.check(
        "desktop chooser: no listings once the chooser is answered",
        matches!(&after, Some((_, entries, _, Some(ListingError::Closed))) if entries.is_empty()),
        format!("{after:?}"),
    );
    Ok(())
}

/// A cancel never comes back sooner than 500 ms after the call, even when this computer
/// answers at once, and a second folder chooser while one is open is cancelled without
/// asking this computer.
pub async fn floor(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    bus: &Bus,
) -> anyhow::Result<()> {
    let directory = "{'directory': <true>}";
    let since = host.messages.len();
    bus.start(
        runtime,
        "cancel",
        "OpenFile",
        "/org/freedesktop/portal/desktop/request/e2e/cancel",
        "E2E cancel",
        directory,
    )
    .await?;
    let cancelled = wait_asked(host, since).await;
    let turnaround = Instant::now();
    if let Some(cancelled) = &cancelled {
        host.send(&ToGuest::Chosen {
            request: cancelled.request,
            folders: Vec::new(),
        })
        .await?;
    }
    let turnaround = turnaround.elapsed();
    let reply = bus.answer(runtime, "cancel", ANSWER_LIMIT).await?;
    env.report.check(
        "desktop chooser: an immediate cancel comes back after at least 500 ms",
        cancelled.is_some() && reply.response() == Some(1) && reply.millis >= FLOOR_MS,
        format!(
            "{:?} after {} ms in Linux; this test answered {:.1} ms after choose_folders",
            reply.output,
            reply.millis,
            turnaround.as_secs_f64() * 1000.0
        ),
    );

    let since = host.messages.len();
    bus.start(
        runtime,
        "open",
        "OpenFile",
        "/org/freedesktop/portal/desktop/request/e2e/open",
        "E2E open",
        directory,
    )
    .await?;
    let first = wait_asked(host, since).await;
    let after_first = host.messages.len();
    bus.start(
        runtime,
        "busy",
        "OpenFile",
        "/org/freedesktop/portal/desktop/request/e2e/busy",
        "E2E busy",
        directory,
    )
    .await?;
    let busy = bus.answer(runtime, "busy", ANSWER_LIMIT).await?;
    host.pump_for(Duration::from_millis(500)).await;
    let second = asked(host, after_first);
    if let Some(first) = &first {
        host.send(&ToGuest::Chosen {
            request: first.request,
            folders: Vec::new(),
        })
        .await?;
    }
    let open = bus.answer(runtime, "open", ANSWER_LIMIT).await?;
    env.report.check(
        "desktop chooser: a second folder chooser while one is open is cancelled after 500 ms",
        first.is_some()
            && second.is_none()
            && busy.response() == Some(1)
            && busy.millis >= FLOOR_MS
            && open.response() == Some(1),
        format!(
            "second: {:?} after {} ms, asked this computer: {}; first: {:?}",
            busy.output,
            busy.millis,
            second.is_some(),
            open.output
        ),
    );
    Ok(())
}

/// The app withdrawing a request closes this computer's picker, and the call ends with 2.
pub async fn close(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    bus: &Bus,
) -> anyhow::Result<()> {
    let handle = "/org/freedesktop/portal/desktop/request/e2e/close";
    let since = host.messages.len();
    bus.start(
        runtime,
        "close",
        "OpenFile",
        handle,
        "E2E close",
        "{'directory': <true>}",
    )
    .await?;
    let asked = wait_asked(host, since).await;
    let closed = bus.close(runtime, handle).await?;
    let request = asked.as_ref().map_or(0, |asked| asked.request);
    let is_withdrawn = host
        .pump_until(Duration::from_secs(5), |host| {
            withdrawn(host, since, request)
        })
        .await;
    let reply = bus.answer(runtime, "close", ANSWER_LIMIT).await?;
    env.report.check(
        "desktop chooser: Request.Close withdraws the picker and ends the call with 2",
        asked.is_some() && is_withdrawn && reply.response() == Some(2),
        format!(
            "close answered {closed:?}; choose_closed: {is_withdrawn}; call {:?} after {} ms",
            reply.output, reply.millis
        ),
    );
    Ok(())
}

/// File choosers and Save dialogs go to GTK's portal unchanged; closing the request closes
/// GTK's dialog.
pub async fn forwarded(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    bus: &Bus,
) -> anyhow::Result<()> {
    let calls = [
        ("OpenFile", "gtk-open", "{'directory': <false>}"),
        ("SaveFile", "gtk-save", "{'current_name': <'e2e.txt'>}"),
    ];
    for (method, name, options) in calls {
        let handle = format!(
            "/org/freedesktop/portal/desktop/request/e2e/{}",
            name.replace('-', "_")
        );
        let since = host.messages.len();
        let before = toplevels(host);
        bus.start(runtime, name, method, &handle, "E2E GTK", options)
            .await?;
        host.pump_until(Duration::from_secs(20), |host| {
            new_toplevel(host, &before).is_some()
        })
        .await;
        let dialog = new_toplevel(host, &before);
        let mut title = None;
        if let Some(dialog) = dialog {
            host.settle(Duration::from_millis(800), Duration::from_secs(10))
                .await;
            let _ = host.save_png(dialog, &env.path(&format!("desktop/23-{name}.png")));
            title = host
                .windows
                .get(&dialog)
                .and_then(|window| window.title.clone());
        }
        let closed = bus.close(runtime, &handle).await?;
        let is_gone = match dialog {
            Some(dialog) => {
                host.pump_until(Duration::from_secs(10), |host| {
                    !host.windows.contains_key(&dialog)
                })
                .await
            }
            None => false,
        };
        let reply = bus.answer(runtime, name, ANSWER_LIMIT).await?;
        env.report.check(
            &format!("desktop chooser: {method} goes to GTK's portal; Close closes its dialog"),
            dialog.is_some()
                && is_gone
                && asked(host, since).is_none()
                && reply.response() == Some(2),
            format!(
                "dialog {dialog:?} titled {title:?}, gone after close: {is_gone}; close answered {closed:?}; call {:?} after {} ms",
                reply.output, reply.millis
            ),
        );
    }
    Ok(())
}

/// The URI the display program answers with, percent-encoded the same way.
fn file_uri(path: &str) -> String {
    let mut uri = "file://".to_owned();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}
