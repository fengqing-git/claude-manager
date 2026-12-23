//! What Linux copied, text or an image, put on this computer's clipboard one after another in
//! the order Linux copied it, and only while the person lets Linux copy.

use cm_proto::method::PrefsGet;
use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt as _;
use tokio::sync::mpsc;

use crate::clipboard_png;
use crate::desktop::host_clipboard::{Change, change};
use crate::link::DaemonLink;

/// Copies waiting for the clipboard; the gate lets through only a few a second anyway.
const QUEUE: usize = 8;

pub(super) enum Copied {
    Text(String),
    /// PNG bytes, unchecked.
    Png(Vec<u8>),
}

pub(super) struct Copies(mpsc::Sender<Copied>);

impl Copies {
    /// Tells `written` what the clipboard is at with each copy that is on it. Ends once the
    /// session drops it.
    pub(super) fn start(
        app: AppHandle,
        link: DaemonLink,
        written: mpsc::UnboundedSender<Option<Change>>,
    ) -> Self {
        let (sender, mut copies) = mpsc::channel::<Copied>(QUEUE);
        tauri::async_runtime::spawn(async move {
            while let Some(copied) = copies.recv().await {
                match link.call_typed::<PrefsGet>(()).await {
                    Ok(preferences) if preferences.copy_from_linux => {
                        if put(&app, copied).await {
                            let _ = written.send(change());
                        }
                    }
                    Ok(_) => tracing::debug!("copying from Linux is off"),
                    Err(error) => {
                        tracing::debug!(code = %error.code, "could not tell whether to copy from Linux");
                    }
                }
            }
        });
        Self(sender)
    }

    pub(super) fn copy(&self, copied: Copied) {
        if self.0.try_send(copied).is_err() {
            tracing::debug!("dropped a copy from Linux behind others");
        }
    }
}

/// Whether the copy is on the clipboard now.
async fn put(app: &AppHandle, copied: Copied) -> bool {
    let written = match copied {
        Copied::Text(text) => app.clipboard().write_text(text),
        Copied::Png(png) => {
            let Ok(Ok(image)) =
                tokio::task::spawn_blocking(move || clipboard_png::decode(&png)).await
            else {
                tracing::info!("ignored an image Linux copied that is not a usable PNG");
                return false;
            };
            app.clipboard().write_image(&image)
        }
    };
    if let Err(error) = &written {
        tracing::warn!(%error, "could not copy what Claude Desktop copied");
    }
    written.is_ok()
}
