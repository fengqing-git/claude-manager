//! A conversation the daemon runs, watched by one place of a window (`chat.watch`,
//! `docs/daemon-chat/stage2.md`): one stream is one viewer. The daemon registers the viewer
//! while the stream lasts, so a page that reloads or a window that goes away leaves at once.
//!
//! The window names only the place; the shell names the window, so a page can't watch as
//! another window. Every message reaches the window as JSON, and the window acknowledges each
//! once handled: while too much is unacknowledged the shell stops reading, the daemon's queue
//! for this viewer fills, and the daemon's `lagged` (which `cm-client` answers by watching again
//! from the last event) takes over. Memory never grows with a window that can't keep up.

use std::collections::VecDeque;
use std::future::Future;

use cm_client::{ChatWatch, ChatWatchItem, ConnectOptions};
use cm_proto::chat::{ChatAppRequest, ChatDesktop, ChatEventBatch, ChatOpened, ChatRef};
use cm_proto::{ApiError, DesktopViewer, ViewerPlace, WatchChat};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::mpsc;

use super::{Leave, Registry};

/// Viewers all windows may have at once: every tab and the list's preview.
const MAX_WATCHES: usize = 64;
/// Unacknowledged JSON on its way to the window; the next message may go beyond it.
const MAX_ON_THE_WAY_BYTES: usize = 2 * 1024 * 1024;
const MAX_ON_THE_WAY_MESSAGES: usize = 64;

/// What the window asks to watch: `chat.watch` without the window, which the shell names.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ChatWatchRequest {
    chat: ChatRef,
    #[serde(default)]
    epoch: Option<String>,
    #[serde(default)]
    after: Option<u64>,
    place: ViewerPlace,
}

impl ChatWatchRequest {
    /// Refuses anything else, a window of the page's choosing included, as the daemon would.
    pub(crate) fn decode(params: Value) -> Result<Self, ApiError> {
        serde_json::from_value(params).map_err(|error| {
            ApiError::invalid_request(format!("invalid parameters for chat.watch: {error}"))
                .with_param("method", "chat.watch")
        })
    }

    fn for_window(self, window: &str) -> Result<WatchChat, ApiError> {
        let params = WatchChat {
            chat: self.chat,
            epoch: self.epoch,
            after: self.after,
            viewer: DesktopViewer {
                window: window.to_owned(),
                place: self.place,
            },
        };
        params.validate().map_err(|refusal| {
            let error = ApiError::invalid_request(refusal.to_string());
            match refusal.reason() {
                Some(reason) => error.with_param("reason", reason),
                None => error,
            }
        })?;
        Ok(params)
    }
}

pub(crate) enum Input {
    /// The window handled this many more messages.
    Ack(u32),
}

/// What the window gets, each as one JSON message: first `watching`, last `error`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Shown {
    /// The daemon's id for this viewer, for `chat.command`'s `viewer`.
    Watching {
        viewer: String,
    },
    Opened(ChatOpened),
    Events(ChatEventBatch),
    Desktop(Box<ChatDesktop>),
    AppRequest(ChatAppRequest),
    Followed {
        previous: ChatRef,
        chat: ChatRef,
    },
    /// The watch ended: the daemon refused or failed, the connection broke, or catching up
    /// failed (`busy` after watching again too often in a row).
    Error(ApiError),
}

impl From<ChatWatchItem> for Shown {
    fn from(item: ChatWatchItem) -> Self {
        match item {
            ChatWatchItem::Opened(opened) => Self::Opened(opened),
            ChatWatchItem::Events(batch) => Self::Events(batch),
            ChatWatchItem::Desktop(desktop) => Self::Desktop(desktop),
            ChatWatchItem::AppRequest(request) => Self::AppRequest(request),
            ChatWatchItem::Followed { previous, chat } => Self::Followed { previous, chat },
            ChatWatchItem::Failed(error) => Self::Error(error),
        }
    }
}

pub(crate) struct ChatWatches(Registry<Input>);

impl ChatWatches {
    pub(crate) fn new() -> Self {
        Self(Registry::new(MAX_WATCHES))
    }

    /// Watches as a place of the window `owner`; refusals from the daemon come as the
    /// stream's `error`.
    pub(crate) fn open(
        &self,
        owner: &str,
        options: ConnectOptions,
        request: ChatWatchRequest,
        channel: Channel<InvokeResponseBody>,
    ) -> Result<u32, ApiError> {
        let params = request.for_window(owner)?;
        self.0
            .open(owner, |inputs, _| run(options, params, channel, inputs))
    }

    pub(crate) async fn ack(
        &self,
        owner: &str,
        handle: u32,
        messages: u32,
    ) -> Result<(), ApiError> {
        self.0.send(owner, handle, Input::Ack(messages)).await
    }

    pub(crate) fn close(&self, owner: &str, handle: u32) {
        self.0.close(owner, handle, Leave::Close);
    }

    pub(crate) fn close_owned_by(&self, owner: &str) -> usize {
        self.0.close_owned_by(owner)
    }
}

/// Where a watch's items come from.
trait WatchSource: Send {
    fn viewer(&self) -> &str;
    /// The next item; `None` after the last. Cancel-safe.
    fn next_item(&mut self) -> impl Future<Output = Option<ChatWatchItem>> + Send;
}

impl WatchSource for ChatWatch {
    fn viewer(&self) -> &str {
        ChatWatch::viewer(self)
    }

    fn next_item(&mut self) -> impl Future<Output = Option<ChatWatchItem>> + Send {
        ChatWatch::next_item(self)
    }
}

async fn run(
    options: ConnectOptions,
    params: WatchChat,
    channel: Channel<InvokeResponseBody>,
    mut inputs: mpsc::Receiver<Input>,
) {
    let opening = cm_client::watch_chat(&options, params);
    tokio::pin!(opening);
    let watch = loop {
        tokio::select! {
            opened = &mut opening => break opened,
            input = inputs.recv() => {
                // Gone before the daemon answered: dropping the connection is the farewell.
                if input.is_none() {
                    return;
                }
            }
        }
    };
    match watch {
        Ok(watch) => pump(watch, &channel, inputs).await,
        Err(error) => {
            send(&channel, &Shown::Error(error), &mut OnTheWay::default());
        }
    }
}

/// Hands the watch's items to the window while it keeps up. Returning drops the watch, which
/// tells the daemon this viewer left.
async fn pump(
    mut source: impl WatchSource,
    channel: &Channel<InvokeResponseBody>,
    mut inputs: mpsc::Receiver<Input>,
) {
    let mut on_the_way = OnTheWay::default();
    let watching = Shown::Watching {
        viewer: source.viewer().to_owned(),
    };
    if !send(channel, &watching, &mut on_the_way) {
        return;
    }
    loop {
        tokio::select! {
            biased;
            input = inputs.recv() => match input {
                Some(Input::Ack(messages)) => on_the_way.acknowledged(messages),
                None => return,
            },
            item = source.next_item(), if on_the_way.has_room() => {
                let item = item.unwrap_or_else(|| ChatWatchItem::Failed(ApiError::disconnected()));
                let is_last = matches!(item, ChatWatchItem::Failed(_));
                if !send(channel, &Shown::from(item), &mut on_the_way) || is_last {
                    return;
                }
            }
        }
    }
}

/// Sends one message, counting it as on its way; false once the window is gone.
fn send(channel: &Channel<InvokeResponseBody>, message: &Shown, on_the_way: &mut OnTheWay) -> bool {
    let json = match serde_json::to_string(message) {
        Ok(json) => json,
        Err(error) => {
            tracing::error!(%error, "could not encode a chat watch message");
            return true;
        }
    };
    let bytes = json.len();
    let is_sent = channel.send(InvokeResponseBody::Json(json)).is_ok();
    if is_sent {
        on_the_way.sent(bytes);
    }
    is_sent
}

/// Messages sent to the window that it has not acknowledged yet.
#[derive(Debug, Default)]
struct OnTheWay {
    sizes: VecDeque<usize>,
    bytes: usize,
}

impl OnTheWay {
    fn sent(&mut self, bytes: usize) {
        self.sizes.push_back(bytes);
        self.bytes += bytes;
    }

    /// A confused window can't acknowledge more than it was sent.
    fn acknowledged(&mut self, messages: u32) {
        for _ in 0..messages {
            match self.sizes.pop_front() {
                Some(size) => self.bytes -= size,
                None => break,
            }
        }
    }

    fn has_room(&self) -> bool {
        self.sizes.len() < MAX_ON_THE_WAY_MESSAGES && self.bytes <= MAX_ON_THE_WAY_BYTES
    }
}

#[cfg(test)]
mod tests;
