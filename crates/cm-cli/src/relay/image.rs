use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use cm_client::SessionControl;
use cm_proto::ApiError;
use tokio::sync::oneshot;

use super::input::{Parser, Part};

const ACK_LIMIT: Duration = Duration::from_secs(60);
const ESCAPE_LIMIT: Duration = Duration::from_millis(25);

#[derive(Clone, Default)]
pub(super) struct Replies(Arc<Mutex<Option<Pending>>>);

struct Pending {
    id: u32,
    reply: oneshot::Sender<Option<ApiError>>,
}

impl Replies {
    fn begin(&self, id: u32) -> Result<oneshot::Receiver<Option<ApiError>>, Error> {
        let mut pending = self.0.lock().map_err(|_| Error::Connection)?;
        if pending.is_some() {
            return Err(Error::Connection);
        }
        let (reply, receiver) = oneshot::channel();
        *pending = Some(Pending { id, reply });
        Ok(receiver)
    }

    pub(super) fn finish(&self, id: u32, error: Option<ApiError>) -> bool {
        let Ok(mut pending) = self.0.lock() else {
            return false;
        };
        if !pending.as_ref().is_some_and(|value| value.id == id) {
            return false;
        }
        pending
            .take()
            .is_some_and(|value| value.reply.send(error).is_ok())
    }

    fn cancel(&self, id: u32) {
        if let Ok(mut pending) = self.0.lock()
            && pending.as_ref().is_some_and(|value| value.id == id)
        {
            pending.take();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Error {
    Connection,
    Timeout,
    Exhausted,
}

impl Error {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Connection => "image.connection_failed",
            Self::Timeout => "image.ack_timeout",
            Self::Exhausted => "image.reopen_terminal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Warning {
    Capture,
    Rejected,
}

impl Warning {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Capture => "image.capture_failed",
            Self::Rejected => "image.rejected",
        }
    }
}

pub(super) trait Sink {
    fn data(&self, bytes: Bytes) -> impl Future<Output = Result<(), ApiError>> + Send;
    fn image(&self, id: u32, bytes: Bytes) -> impl Future<Output = Result<(), ApiError>> + Send;
}

impl Sink for SessionControl {
    async fn data(&self, bytes: Bytes) -> Result<(), ApiError> {
        self.send_input(bytes).await
    }

    async fn image(&self, id: u32, bytes: Bytes) -> Result<(), ApiError> {
        self.paste_image(id, bytes).await
    }
}

#[derive(Default)]
pub(super) struct Images {
    parser: Parser,
    next: u32,
    pub(super) replies: Replies,
    escape_deadline: Option<tokio::time::Instant>,
}

impl Images {
    pub(super) fn escape_deadline(&self) -> Option<tokio::time::Instant> {
        self.escape_deadline
    }

    pub(super) async fn flush(&mut self, sink: &impl Sink) -> Result<(), Error> {
        self.escape_deadline = None;
        if let Some(bytes) = self.parser.flush() {
            sink.data(bytes).await.map_err(|_| Error::Connection)?;
        }
        Ok(())
    }

    pub(super) async fn send<S, F, R>(
        &mut self,
        bytes: Bytes,
        sink: &S,
        mut capture: F,
        mut warn: impl FnMut(Warning),
    ) -> Result<(), Error>
    where
        S: Sink,
        F: FnMut() -> R,
        R: Future<Output = Result<Option<Bytes>, ()>>,
    {
        if self
            .escape_deadline
            .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
        {
            self.flush(sink).await?;
        }
        let parts = self.parser.push(&bytes);
        self.escape_deadline = self
            .parser
            .has_pending_escape()
            .then(|| tokio::time::Instant::now() + ESCAPE_LIMIT);
        for part in parts {
            match part {
                Part::Data(data) => sink.data(data).await.map_err(|_| Error::Connection)?,
                Part::Image(fallback) => match capture().await {
                    Ok(Some(png)) => self.upload(sink, png, &mut warn).await?,
                    Ok(None) => sink.data(fallback).await.map_err(|_| Error::Connection)?,
                    Err(()) => warn(Warning::Capture),
                },
            }
        }
        Ok(())
    }

    async fn upload(
        &mut self,
        sink: &impl Sink,
        png: Bytes,
        warn: &mut impl FnMut(Warning),
    ) -> Result<(), Error> {
        self.next = self.next.checked_add(1).ok_or(Error::Exhausted)?;
        let id = self.next;
        let reply = self.replies.begin(id)?;
        if sink.image(id, png).await.is_err() {
            self.replies.cancel(id);
            return Err(Error::Connection);
        }
        let result = tokio::time::timeout(ACK_LIMIT, reply).await;
        self.replies.cancel(id);
        match result {
            Ok(Ok(None)) => Ok(()),
            Ok(Ok(Some(_))) => {
                warn(Warning::Rejected);
                Ok(())
            }
            Ok(Err(_)) => Err(Error::Connection),
            Err(_) => Err(Error::Timeout),
        }
    }
}

pub(super) async fn capture() -> Result<Option<Bytes>, ()> {
    #[cfg(any(target_os = "macos", windows))]
    return cm_platform::clipboard_image::capture_png()
        .await
        .map(|image| image.map(|image| Bytes::from(image.into_png())))
        .map_err(|_| ());
    #[cfg(not(any(target_os = "macos", windows)))]
    Ok(None)
}

#[cfg(test)]
#[path = "image_tests.rs"]
mod tests;
