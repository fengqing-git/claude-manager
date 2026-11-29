//! At most one outstanding image per terminal, with a bounded application-wide allocation.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use bytes::Bytes;
use cm_proto::{ApiError, MAX_PASTE_IMAGE_BYTES};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::time::Instant;

use super::clipboard;

static IMAGES: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(4)));
const REPLY_LIMIT: Duration = Duration::from_secs(60);
const READ_LIMIT: Duration = Duration::from_secs(3);

pub(crate) struct Request {
    png: Bytes,
    completed: oneshot::Sender<Result<bool, ApiError>>,
    _permit: OwnedSemaphorePermit,
}

impl Request {
    pub(crate) fn png(
        bytes: &[u8],
    ) -> Result<(Self, oneshot::Receiver<Result<bool, ApiError>>), ApiError> {
        if bytes.is_empty() || bytes.len() > MAX_PASTE_IMAGE_BYTES {
            return Err(ApiError::invalid_request("paste a PNG up to 8 MiB"));
        }
        let permit = permit()?;
        Ok(Self::new(Bytes::copy_from_slice(bytes), permit))
    }

    fn new(
        png: Bytes,
        permit: OwnedSemaphorePermit,
    ) -> (Self, oneshot::Receiver<Result<bool, ApiError>>) {
        let (completed, receiver) = oneshot::channel();
        (
            Self {
                png,
                completed,
                _permit: permit,
            },
            receiver,
        )
    }
}

fn permit() -> Result<OwnedSemaphorePermit, ApiError> {
    Arc::clone(&IMAGES)
        .try_acquire_owned()
        .map_err(|_| ApiError::invalid_request("another image is still being pasted"))
}

pub(crate) struct Captured {
    png: Option<Bytes>,
    _permit: OwnedSemaphorePermit,
}

impl Captured {
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.png.unwrap_or_default().to_vec()
    }
}

pub(crate) async fn capture() -> Result<Captured, ApiError> {
    read_bounded(permit()?, clipboard::read).await
}

#[derive(Default)]
pub(super) struct Pending {
    next: u32,
    request: Option<(u32, Instant, Request)>,
}

impl Pending {
    pub(super) fn begin(&mut self, request: Request, ready: bool) -> Option<(u32, Bytes)> {
        if !ready || self.request.is_some() {
            let _ = request.completed.send(Err(ApiError::invalid_request(
                "images need a ready Claude terminal",
            )));
            return None;
        }
        let bytes = request.png.clone();
        let Some(id) = self.next.checked_add(1) else {
            let _ = request.completed.send(Err(ApiError::internal(
                "reopen this terminal before pasting another image",
            )));
            return None;
        };
        self.next = id;
        self.request = Some((id, Instant::now() + REPLY_LIMIT, request));
        Some((id, bytes))
    }

    pub(super) fn finish(&mut self, id: u32, error: Option<ApiError>) -> bool {
        if !self
            .request
            .as_ref()
            .is_some_and(|(pending, _, _)| *pending == id)
        {
            return false;
        }
        if let Some((_, _, request)) = self.request.take() {
            let _ = request.completed.send(error.map_or(Ok(true), Err));
        }
        true
    }

    pub(super) async fn expired(&self) {
        match &self.request {
            Some((_, deadline, _)) => tokio::time::sleep_until(*deadline).await,
            None => std::future::pending().await,
        }
    }
}

async fn read_bounded(
    permit: OwnedSemaphorePermit,
    read: impl FnOnce() -> Result<Option<Bytes>, ApiError> + Send + 'static,
) -> Result<Captured, ApiError> {
    // A blocked clipboard provider keeps its worker slot until the OS call really returns.
    let task = tokio::task::spawn_blocking(move || {
        Ok(Captured {
            png: read()?,
            _permit: permit,
        })
    });
    tokio::time::timeout(READ_LIMIT, task)
        .await
        .map_err(|_| ApiError::internal("the clipboard image took too long; try again"))?
        .map_err(|_| ApiError::internal("the clipboard image could not be read"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_timed_out_clipboard_provider_keeps_its_worker_slot_until_it_finishes() {
        let slots = Arc::new(Semaphore::new(1));
        let permit = Arc::clone(&slots).try_acquire_owned().unwrap();
        let (started, ready) = oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let task = tokio::spawn(read_bounded(permit, move || {
            started.send(()).unwrap();
            blocked.recv().unwrap();
            Ok(None)
        }));
        ready.await.unwrap();
        tokio::time::advance(READ_LIMIT).await;
        assert!(task.await.unwrap().is_err());
        assert_eq!(slots.available_permits(), 0);
        release.send(()).unwrap();
        let returned = slots.acquire().await.unwrap();
        drop(returned);
        assert_eq!(slots.available_permits(), 1);
    }

    #[tokio::test]
    async fn rejected_or_foreign_replies_never_complete_another_image() {
        let mut pending = Pending::default();
        let (request, completion) = Request::png(b"synthetic").unwrap();
        let (id, _) = pending.begin(request, true).unwrap();
        assert!(!pending.finish(id + 1, None));
        assert!(pending.finish(id, None));
        assert_eq!(completion.await.unwrap(), Ok(true));
        assert!(!pending.finish(id, None));
    }

    #[tokio::test]
    async fn refuses_images_before_ready_without_touching_the_clipboard() {
        let mut pending = Pending::default();
        let (request, completion) = Request::png(b"synthetic").unwrap();
        assert!(pending.begin(request, false).is_none());
        assert!(completion.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn closing_the_stream_cancels_its_outstanding_image() {
        let mut pending = Pending::default();
        let (request, completion) = Request::png(b"synthetic").unwrap();
        pending.begin(request, true).unwrap();
        drop(pending);
        assert!(completion.await.is_err());
    }
}
