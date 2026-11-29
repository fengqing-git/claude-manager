//! Pasting images and files and dropping files, as the app's windows send them. Without a
//! sign-in the app has no message box, so what is proven here is what the app reads (traced by
//! the display program as kinds and sizes) and what lands in Linux.

use std::time::Duration;

use cm_desktop_wire::{ClipboardItem, FileRef, ToGuest, WindowId};
use cm_instance::InstanceRuntime;

use crate::desktop::host::Host;
use crate::desktop::input::{KEY_A, KEY_LEFTCTRL, KEY_V, tap};
use crate::env::Env;
use crate::guest;

const KEY_BACKSPACE: u32 = 14;
const TEXT: &str = "text/plain;charset=utf-8";
const PNG: &str = "image/png";

/// Text and a PNG offered together, pasted into the focused field.
pub async fn paste_image(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    clear_field(host, id).await?;
    let image = image::RgbaImage::from_pixel(16, 16, image::Rgba([200, 30, 30, 255]));
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    let text = b"with-image".to_vec();
    let items = vec![
        ClipboardItem {
            mime: TEXT.to_owned(),
            len: text.len() as u32,
        },
        ClipboardItem {
            mime: PNG.to_owned(),
            len: png.len() as u32,
        },
    ];
    let payload = [text, png.clone()].concat();
    let before = host.windows[&id].pixels.clone();
    let since = host.stderr.len();
    host.send_with_payload(
        &ToGuest::ClipboardOffer {
            items,
            files: Vec::new(),
        },
        &payload,
    )
    .await?;
    tap(host, KEY_V, &[KEY_LEFTCTRL]).await?;
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let reads = reads(host, since);
    let changed = Host::changed_pixels(&before, &host.windows[&id].pixels);
    env.report.check(
        "desktop: a paste of text and a PNG offers both; the field takes the text",
        changed > 50 && reads.iter().any(|read| read.starts_with(TEXT)),
        format!(
            "{} byte PNG; the app read {reads:?}; {changed} pixels changed (the sign-in field takes no image)",
            png.len()
        ),
    );
    Ok(())
}

/// A shared file and a sent file pasted, then a sent file dropped onto the window.
pub async fn files(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    id: WindowId,
) -> anyhow::Result<()> {
    let shared = env.path("desktop/files/shared.txt").canonicalize()?;
    let content = b"sent from this computer\n";
    send_file(host, 1, "sent paste.txt", content).await?;
    clear_field(host, id).await?;
    let since = host.stderr.len();
    host.send(&ToGuest::ClipboardOffer {
        items: Vec::new(),
        files: vec![
            FileRef::Shared {
                path: shared.to_string_lossy().into_owned(),
            },
            FileRef::Sent { transfer: 1 },
        ],
    })
    .await?;
    tap(host, KEY_V, &[KEY_LEFTCTRL]).await?;
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let paste_reads = reads(host, since);
    let landed = guest::sh(
        runtime,
        "f=$(ls -d ~/.cache/cm-desktop/transfers/*/1/'sent paste.txt' | head -1); cat \"$f\"; stat -c %a \"$f\" \"$(dirname \"$f\")\" | paste -sd' '",
    )
    .await?;
    let lines: Vec<&str> = landed.stdout.lines().collect();
    env.report.check(
        "desktop: a sent file lands whole in the session's folder, private",
        lines.first() == Some(&"sent from this computer") && lines.get(1) == Some(&"600 700"),
        format!("{lines:?}"),
    );
    env.report.note(
        "desktop: pasting a shared and a sent file into the sign-in field",
        format!(
            "the app read {paste_reads:?}; skipped files: {}",
            skipped(host, since)
        ),
    );

    send_file(host, 2, "dropped.txt", b"dropped\n").await?;
    let since = host.stderr.len();
    let before = host.windows[&id].pixels.clone();
    let (x, y) = (500.0, 320.0);
    host.send(&ToGuest::DragEnter { id, x, y }).await?;
    host.pump_for(Duration::from_millis(300)).await;
    host.send(&ToGuest::DragMotion { id, x: x + 5.0, y })
        .await?;
    host.pump_for(Duration::from_millis(300)).await;
    host.send(&ToGuest::DragDrop {
        id,
        x: x + 5.0,
        y,
        files: vec![FileRef::Sent { transfer: 2 }],
    })
    .await?;
    host.pump_for(Duration::from_secs(3)).await;
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let traces = host.traces_since(since);
    let path = env.path("desktop/11-after-drop.png");
    let _ = host.save_png(id, &path);
    let changed = Host::changed_pixels(&before, &host.windows[&id].pixels);
    let is_read = traces
        .iter()
        .any(|line| line.contains("reads text/uri-list from a drop"));
    let title = host
        .windows
        .get(&id)
        .and_then(|window| window.title.clone());
    env.report.check(
        "desktop: a file dropped onto the window reaches the app (it reads the list, its page changes)",
        is_read && changed > 100 && host.exit.is_none() && title.as_deref() == Some("Claude"),
        format!(
            "traces {traces:?}; {changed} pixels changed; title {title:?}; {}",
            path.display()
        ),
    );
    Ok(())
}

async fn send_file(
    host: &mut Host,
    transfer: u32,
    name: &str,
    content: &[u8],
) -> anyhow::Result<()> {
    host.send(&ToGuest::FileBegin {
        transfer,
        name: name.to_owned(),
        size: content.len() as u64,
    })
    .await?;
    host.send_with_payload(&ToGuest::FileChunk { transfer }, content)
        .await?;
    host.send(&ToGuest::FileEnd { transfer }).await?;
    host.pump_for(Duration::from_millis(200)).await;
    Ok(())
}

async fn clear_field(host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    host.send(&ToGuest::KeyboardFocus { id: Some(id) }).await?;
    tap(host, KEY_A, &[KEY_LEFTCTRL]).await?;
    tap(host, KEY_BACKSPACE, &[]).await?;
    host.settle(Duration::from_millis(500), Duration::from_secs(5))
        .await;
    Ok(())
}

/// "reads <type> (<n> bytes)" traces since `since`.
fn reads(host: &Host, since: usize) -> Vec<String> {
    host.traces_since(since)
        .iter()
        .filter_map(|line| line.strip_prefix("the app reads "))
        .map(|read| read.trim_end_matches(" from a paste").to_owned())
        .collect()
}

fn skipped(host: &Host, since: usize) -> String {
    host.traces_since(since)
        .iter()
        .find(|line| line.starts_with("left out"))
        .cloned()
        .unwrap_or_else(|| "none".to_owned())
}
