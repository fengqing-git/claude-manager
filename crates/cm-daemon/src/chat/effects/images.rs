//! The images of messages on their way in: kept in the host's `images/` from the `send` that
//! names them until their message reached the CLI or left the queue, so that a queue survives a
//! restart (stage2.md, daemon 重新啟動), and sent to Linux when the engine asks (`SaveImage`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_chat::wire::BridgeCommand;
use cm_proto::ApiError;
use cm_proto::chat::{ChatImage, QueuedMessage};

use crate::chat::handle::DeliveredImage;
use crate::chat::runner::config::SavedImage;
use crate::chat_host::{Host, ImageKind, StoredImage, files};

#[derive(Default)]
pub(crate) struct SendImages {
    /// By the id the image store gave each.
    kept: HashMap<String, StoredImage>,
    /// Asked to be sent to Linux; kept until their message reached the CLI.
    in_flight: HashSet<String>,
    /// Of the message going in, which left the queue before its images were asked for.
    going: HashSet<String>,
    /// In the queue as it last stood.
    queued: HashSet<String>,
}

fn extension(kind: ImageKind) -> &'static str {
    match kind {
        ImageKind::Png => "png",
        ImageKind::Jpeg => "jpg",
        ImageKind::Gif => "gif",
        ImageKind::Webp => "webp",
    }
}

impl SendImages {
    /// Keeps a send's images in the host's folder; refused, keeping none, when one is not an
    /// image or they do not fit the host's limits.
    pub(crate) async fn keep(
        &mut self,
        host: &Arc<Host>,
        images: Vec<DeliveredImage>,
    ) -> Result<Vec<SavedImage>, ApiError> {
        let mut saved = Vec::new();
        for delivered in images {
            match self.keep_one(host, delivered).await {
                Ok(image) => saved.push(image),
                Err(error) => {
                    let ids: Vec<String> =
                        saved.iter().map(|image| image.image.id.clone()).collect();
                    self.discard(host, &ids);
                    return Err(error);
                }
            }
        }
        Ok(saved)
    }

    async fn keep_one(
        &mut self,
        host: &Arc<Host>,
        delivered: DeliveredImage,
    ) -> Result<SavedImage, ApiError> {
        let DeliveredImage { image, bytes } = delivered;
        let kind = ImageKind::sniff(&bytes)
            .ok_or_else(|| ApiError::invalid_request("send a PNG, JPEG, GIF or WebP image"))?;
        // A removal waits for this before it deletes the folder.
        let _saving = host.saving.lock().await;
        {
            let state = host.lock();
            if state.is_removed {
                return Err(ApiError::invalid_request("the chat has ended"));
            }
            files::fits(&state.images, 0, bytes.len() as u64)?;
        }
        let folder = host.folder.clone();
        let stored = tokio::task::spawn_blocking(move || files::write(&folder, &bytes, kind))
            .await
            .map_err(|error| crate::errors::internal("could not keep an image", &error))?
            .map_err(|error| crate::errors::internal("could not keep an image", &error))?;
        host.lock().images.push(stored.clone());
        self.kept.insert(image.id.clone(), stored.clone());
        Ok(SavedImage {
            image,
            stored: stored.id,
        })
    }

    /// The images a restart kept for its queue, found among the host's.
    pub(crate) fn adopt(&mut self, host: &Host, saved: &[SavedImage]) {
        let state = host.lock();
        for image in saved {
            if let Some(stored) = state.images.iter().find(|stored| stored.id == image.stored) {
                self.kept.insert(image.image.id.clone(), stored.clone());
            }
        }
    }

    /// What `conversation.json` keeps of a message's images.
    pub(crate) fn saved(&self, images: &[ChatImage]) -> Vec<SavedImage> {
        images
            .iter()
            .filter_map(|image| {
                let stored = self.kept.get(&image.id)?;
                Some(SavedImage {
                    image: image.clone(),
                    stored: stored.id.clone(),
                })
            })
            .collect()
    }

    pub(crate) fn going<'a>(&mut self, ids: impl Iterator<Item = &'a str>) {
        self.going = ids.map(str::to_owned).collect();
    }

    pub(crate) fn sending(&mut self, id: &str) {
        self.in_flight.insert(id.to_owned());
    }

    pub(crate) fn failed(&mut self, id: &str) {
        self.in_flight.remove(id);
    }

    /// The CLI reported the message: its images are in Linux now.
    pub(crate) fn sent(&mut self, host: &Arc<Host>, images: &[ChatImage]) {
        let ids: Vec<String> = images.iter().map(|image| image.id.clone()).collect();
        self.discard(host, &ids);
    }

    /// Images that left the queue without going anywhere are let go.
    pub(crate) fn queue_changed(&mut self, host: &Arc<Host>, queue: &[QueuedMessage]) {
        let now: HashSet<String> = queue
            .iter()
            .flat_map(|message| message.images.iter().map(|image| image.id.clone()))
            .collect();
        let gone: Vec<String> = self
            .queued
            .difference(&now)
            .filter(|id| !self.in_flight.contains(*id) && !self.going.contains(*id))
            .cloned()
            .collect();
        self.queued = now;
        self.discard(host, &gone);
    }

    pub(crate) fn discard(&mut self, host: &Arc<Host>, ids: &[String]) {
        for id in ids {
            self.in_flight.remove(id);
            self.queued.remove(id);
            let Some(stored) = self.kept.remove(id) else {
                continue;
            };
            host.lock().images.retain(|kept| kept.id != stored.id);
            let folder = host.folder.clone();
            tokio::task::spawn_blocking(move || files::remove(&folder, &stored));
        }
    }

    /// The bridge's `image` for `id`: what Linux saves for the CLI to attach. One the host no
    /// longer has goes empty, which the bridge answers with `image_failed`.
    pub(crate) async fn command(&mut self, host: &Arc<Host>, id: &str) -> BridgeCommand {
        let read = match self.kept.get(id) {
            Some(stored) => {
                let (folder, stored) = (host.folder.clone(), stored.clone());
                let kind = stored.kind;
                tokio::task::spawn_blocking(move || files::read(&folder, &stored))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .map(|bytes| (kind, STANDARD.encode(bytes)))
            }
            None => None,
        };
        let (ext, data) = match read {
            Some((kind, data)) => (extension(kind), data),
            None => {
                tracing::warn!(host = %host.id, "an image to send was not kept");
                ("png", String::new())
            }
        };
        BridgeCommand::Image {
            id: id.to_owned(),
            ext: ext.to_owned(),
            data,
        }
    }
}
