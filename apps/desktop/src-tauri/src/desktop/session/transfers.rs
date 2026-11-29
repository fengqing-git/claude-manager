//! Pastes and drops whose files go to Linux first: the upload runs on its own, and the paste
//! keystroke or the drop follows once every file was written. A window that closes, or a
//! session that ends, cancels its uploads.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cm_desktop_wire::{ClipboardItem, FileRef, WindowId};
use cm_proto::ApiError;
use tokio::time::Instant;

use super::Session;
use crate::desktop::engine::DropTarget;
use crate::desktop::files::{Shares, Upload};
use crate::desktop::host_clipboard::Pasted;
use crate::desktop::native::{self, Drag};

/// What waits for an upload.
pub(super) enum Purpose {
    Paste {
        items: Vec<ClipboardItem>,
        payload: Vec<u8>,
    },
    Drop(DropTarget),
}

pub(super) struct Pending {
    toplevel: WindowId,
    purpose: Purpose,
    cancel: Arc<AtomicBool>,
}

/// An upload is over.
pub(super) struct Finished {
    number: u64,
    files: Result<Vec<FileRef>, ApiError>,
}

impl Session {
    pub(super) fn paste(
        &mut self,
        toplevel: WindowId,
        pasted: Pasted,
        now: Instant,
    ) -> Result<(), ApiError> {
        let Pasted {
            items,
            payload,
            files,
        } = pasted;
        if files.is_empty() {
            return self
                .engine
                .paste(toplevel, items, &payload, Vec::new(), now);
        }
        if !self.engine.is_open(toplevel) {
            return Err(ApiError::not_found("desktop window", toplevel));
        }
        self.engine.touched(toplevel, now);
        self.upload(toplevel, files, Purpose::Paste { items, payload });
        Ok(())
    }

    pub(super) fn drag(&mut self, toplevel: WindowId, drag: Drag, now: Instant) {
        let Some(window) = self.window(toplevel).cloned() else {
            return;
        };
        match drag {
            Drag::Enter {
                has_files: true,
                at,
            } => {
                if let Some((x, y)) = native::logical(&window, at) {
                    self.engine.drag_enter(toplevel, x, y);
                }
            }
            Drag::Enter { .. } => {}
            Drag::Over { at } => {
                if let Some((x, y)) = native::logical(&window, at) {
                    self.engine.drag_over(toplevel, x, y);
                }
            }
            Drag::Leave => self.engine.drag_leave(),
            Drag::Drop { paths, at } => {
                let target = native::logical(&window, at)
                    .and_then(|(x, y)| self.engine.drop_at(toplevel, x, y, now));
                match target {
                    Some(target) if !paths.is_empty() => {
                        self.upload(toplevel, paths, Purpose::Drop(target));
                    }
                    Some(target) => self.engine.dropped(target, None),
                    None => self.engine.drag_leave(),
                }
            }
        }
    }

    fn upload(&mut self, toplevel: WindowId, paths: Vec<std::path::PathBuf>, purpose: Purpose) {
        let Some(bulk) = self.outbox.as_ref().map(|outbox| outbox.bulk()) else {
            return;
        };
        let number = self.next_upload;
        self.next_upload += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.uploads.insert(
            number,
            Pending {
                toplevel,
                purpose,
                cancel: Arc::clone(&cancel),
            },
        );
        let link = self.link.clone();
        let instance = self.instance;
        let transfers = Arc::clone(&self.transfers);
        let finished = self.finished.clone();
        tokio::spawn(async move {
            let shares = Shares::of(&link, instance).await;
            let upload = Upload {
                paths,
                shares,
                bulk,
                transfers,
                cancel,
            };
            let files = upload.run().await;
            let _ = finished.send(Finished { number, files });
        });
    }

    pub(super) fn upload_finished(&mut self, finished: Finished) {
        let Some(pending) = self.uploads.remove(&finished.number) else {
            return;
        };
        let files = match finished.files {
            Ok(files) => Some(files),
            Err(error) => {
                tracing::info!(code = %error.code, error = %error.message, "files did not reach Linux");
                None
            }
        };
        match pending.purpose {
            Purpose::Paste { items, payload } => {
                // What could go goes; the person sees what landed.
                let files = files.unwrap_or_default();
                if items.is_empty() && files.is_empty() {
                    return;
                }
                if let Err(error) =
                    self.engine
                        .paste(pending.toplevel, items, &payload, files, Instant::now())
                {
                    tracing::info!(code = %error.code, "a paste with files could not finish");
                }
            }
            Purpose::Drop(target) => self.engine.dropped(target, files),
        }
    }

    /// Cancels the uploads into a toplevel, or every upload.
    pub(super) fn cancel_uploads(&mut self, toplevel: Option<WindowId>) {
        self.uploads.retain(|_, pending| {
            let is_cancelled = toplevel.is_none_or(|toplevel| toplevel == pending.toplevel);
            if is_cancelled {
                pending.cancel.store(true, Ordering::Relaxed);
            }
            !is_cancelled
        });
    }
}
