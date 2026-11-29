//! The local `chat.*` protocol: how this computer's app watches and drives the conversations
//! the daemon runs (`docs/daemon-chat/stage2.md`, 本機協定). The chat contract
//! (`cm-chat-proto`) is re-exported here whole; this module adds what only the local app uses:
//! the engine switch in the answer to `chat.hello`, and `chat.watch`, the stream that makes one
//! window place a viewer of one conversation. The desktop's own methods are in
//! [`crate::chat_desktop`].

pub use cm_chat_proto::*;

use cm_model::{ChatEngine, ChatEngineChoice, ChatEngineReason};
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// Longest window label a viewer names.
pub const MAX_WINDOW_CHARS: usize = 128;

/// The answer to the local `chat.hello`: the contract's, and which engine the tabs that start
/// now run on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHelloAnswer {
    #[serde(flatten)]
    #[cfg_attr(feature = "ts", ts(flatten))]
    pub hello: ChatHelloReply,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub engine: Option<ChatEngineSwitch>,
}

/// Whether a tab that starts now runs on the daemon's engine (`chat.start`) or on the app's
/// own, as in stage 1. A tab keeps the engine it started on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatEngineSwitch {
    pub is_on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<ChatEngineReason>,
}

impl From<ChatEngineChoice> for ChatEngineSwitch {
    fn from(choice: ChatEngineChoice) -> Self {
        Self {
            is_on: choice.engine == ChatEngine::Daemon,
            reason: Some(choice.reason),
        }
    }
}

/// Parameters of `chat.watch`: the events of `chat` after `after` while the daemon still has
/// them in `epoch`, else its snapshot, then everything new, for as long as the stream lasts.
/// The stream is the viewer: it registers when the stream opens and leaves when it ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WatchChat {
    pub chat: ChatRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub after: Option<u64>,
    pub viewer: DesktopViewer,
}

impl WatchChat {
    /// The same request as the contract's `chat.open`.
    pub fn open(&self) -> OpenChat {
        OpenChat {
            chat: self.chat.clone(),
            epoch: self.epoch.clone(),
            after: self.after,
        }
    }

    /// Refuses what the contract's `chat.open` refuses, and a window that is no label.
    pub fn validate(&self) -> Result<(), RequestError> {
        self.open().validate()?;
        let window = &self.viewer.window;
        if window.is_empty() || window.chars().count() > MAX_WINDOW_CHARS {
            return Err(RequestError::Invalid("viewer.window"));
        }
        if window.chars().any(char::is_control) {
            return Err(RequestError::ControlCharacter("viewer.window"));
        }
        Ok(())
    }
}

/// Which place of which window watches: a tab, or the list's preview of a conversation (which
/// may answer cards but not write).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopViewer {
    /// The window's label.
    pub window: String,
    pub place: ViewerPlace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ViewerPlace {
    Tab,
    Preview,
}

/// The answer to `chat.watch`, before the stream's first frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatWatching {
    /// The daemon's id for this viewer, the same for the same window and place every time it
    /// watches: what `chat.command`'s `viewer` names, and what a card's `answered.viewer.id`
    /// is when this viewer answered it.
    pub viewer: String,
}

/// What a `chat.watch` stream carries, daemon to client, each as one CONTROL frame. The client
/// sends only `{"close":{}}` ([`crate::StreamCommand::Close`]), or leaves by closing the
/// connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChatWatchEvent {
    /// First, and again after `followed`: the snapshot, or the events after `after`. When
    /// `hasLater` says more follow, they come as `events`; nothing is to be asked again.
    Opened(ChatOpened),
    /// What the conversation added, about every 100 ms, within
    /// [`limits::MAX_DESKTOP_BATCH_BYTES`].
    Events(ChatEventBatch),
    /// What only the desktop shows, whole, whenever it changed: at most
    /// [`limits::DESKTOP_PUSHES_PER_SECOND`] a second.
    Desktop(Box<ChatDesktop>),
    /// Something Claude asks of the app; every one not yet answered comes again to a viewer
    /// that starts watching.
    AppRequest(ChatAppRequest),
    /// `/clear`: the same `claude` goes on as the conversation `chat`. Its snapshot follows on
    /// this stream, and the viewer stays registered.
    Followed { chat: ChatRef },
    /// The viewer fell too far behind; the daemon closes the stream next. Watch again with
    /// `after` and the epoch to catch up.
    Lagged {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        next: u64,
    },
    /// The stream failed; the daemon closes it next.
    Error(ApiError),
}

/// The desktop's extension of the contract, as the watch stream carries it.
pub use cm_chat_proto::desktop::{ChatAppRequest, ChatDesktop};

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";
    const SESSION: &str = "33333333-2222-4333-8444-555555555555";

    fn chat() -> ChatRef {
        ChatRef {
            instance: INSTANCE.parse().expect("an id"),
            session: SESSION.to_owned(),
        }
    }

    fn chat_json() -> serde_json::Value {
        json!({"instance": INSTANCE, "session": SESSION})
    }

    #[test]
    fn the_hello_answer_is_the_contracts_with_the_engine_beside_it() {
        let answer = ChatHelloAnswer {
            hello: ChatHelloReply {
                protocol: CHAT_PROTOCOL,
                min_protocol: MIN_CHAT_PROTOCOL,
                capabilities: vec![Capability::Images, Capability::Terminal],
                viewer: None,
            },
            engine: Some(ChatEngineSwitch::from(ChatEngineChoice {
                engine: ChatEngine::Daemon,
                reason: ChatEngineReason::Build,
            })),
        };
        let wire = serde_json::to_value(&answer).unwrap();
        assert_eq!(
            wire,
            json!({
                "protocol": 1,
                "minProtocol": 1,
                "capabilities": ["images", "terminal"],
                "engine": {"isOn": true, "reason": "build"},
            })
        );
        assert_eq!(
            serde_json::from_value::<ChatHelloAnswer>(wire.clone()).unwrap(),
            answer
        );
        let reply: ChatHelloReply = serde_json::from_value(wire).unwrap();
        assert_eq!(reply, answer.hello);
        let off = ChatEngineSwitch::from(ChatEngineChoice {
            engine: ChatEngine::App,
            reason: ChatEngineReason::Server,
        });
        assert_eq!(
            serde_json::to_value(off).unwrap(),
            json!({"isOn": false, "reason": "server"})
        );
    }

    #[test]
    fn watching_names_the_viewer_and_takes_nothing_else() {
        let wire = json!({
            "chat": chat_json(),
            "epoch": "e1",
            "after": 41,
            "viewer": {"window": "main", "place": "tab"},
        });
        let params: WatchChat = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(params.viewer.place, ViewerPlace::Tab);
        assert_eq!(params.open().after, Some(41));
        assert!(params.validate().is_ok());
        assert_eq!(serde_json::to_value(&params).unwrap(), wire);
        let mut extra = wire.clone();
        extra["follow"] = json!(false);
        assert!(serde_json::from_value::<WatchChat>(extra).is_err());
        let mut wider = wire.clone();
        wider["viewer"]["tab"] = json!("t1");
        assert!(serde_json::from_value::<WatchChat>(wider).is_err());
        let mut place = wire;
        place["viewer"]["place"] = json!("sidebar");
        assert!(serde_json::from_value::<WatchChat>(place).is_err());
    }

    #[test]
    fn checks_what_a_watch_names() {
        let watch = |session: &str, window: &str| WatchChat {
            chat: ChatRef {
                instance: INSTANCE.parse().unwrap(),
                session: session.to_owned(),
            },
            epoch: None,
            after: None,
            viewer: DesktopViewer {
                window: window.to_owned(),
                place: ViewerPlace::Preview,
            },
        };
        assert!(watch(SESSION, "main").validate().is_ok());
        assert!(matches!(
            watch("../x", "main").validate(),
            Err(RequestError::Invalid("chat.session"))
        ));
        assert!(matches!(
            watch(SESSION, "").validate(),
            Err(RequestError::Invalid("viewer.window"))
        ));
        assert!(matches!(
            watch(SESSION, "a\nb").validate(),
            Err(RequestError::ControlCharacter("viewer.window"))
        ));
        assert_eq!(
            serde_json::to_value(ChatWatching {
                viewer: "main:tab".into()
            })
            .unwrap(),
            json!({"viewer": "main:tab"})
        );
    }

    #[test]
    fn stream_frames_have_the_documented_shapes() {
        let batch = ChatEventBatch {
            chat: chat(),
            epoch: "e1".into(),
            events: Vec::new(),
            next: 7,
        };
        let cases = [
            (
                ChatWatchEvent::Opened(ChatOpened::Events {
                    events: Vec::new(),
                    next: 7,
                    has_later: false,
                }),
                json!({"opened": {"kind": "events", "events": [], "next": 7, "hasLater": false}}),
            ),
            (
                ChatWatchEvent::Events(batch),
                json!({"events": {"chat": chat_json(), "epoch": "e1", "events": [], "next": 7}}),
            ),
            (
                ChatWatchEvent::AppRequest(ChatAppRequest {
                    id: "p-1".into(),
                    kind: desktop::AppRequestKind::Sessions,
                    input: None,
                    is_withdrawn: false,
                }),
                json!({"appRequest": {"id": "p-1", "kind": "sessions", "isWithdrawn": false}}),
            ),
            (
                ChatWatchEvent::Followed { chat: chat() },
                json!({"followed": {"chat": chat_json()}}),
            ),
            (
                ChatWatchEvent::Lagged { next: 9 },
                json!({"lagged": {"next": 9}}),
            ),
            (
                ChatWatchEvent::Error(ApiError::internal("broke")),
                json!({"error": {"code": "internal", "message": "broke"}}),
            ),
        ];
        for (frame, wire) in cases {
            assert_eq!(serde_json::to_value(&frame).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<ChatWatchEvent>(wire).unwrap(),
                frame
            );
        }
    }
}
