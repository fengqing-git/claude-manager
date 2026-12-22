//! What the notice window's page hears: the notices, how it is to look, and what goes on around
//! its window. Nothing else of the daemon's reaches it.

use cm_proto::DeskNotices;
use serde::Serialize;

use crate::on_top::look::Look;

/// One message of the feed, as JSON.
#[derive(Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum Update<'a> {
    /// Everything at once: first, and after each new connection.
    State {
        look: ShownLook,
        connected: bool,
        is_operated: bool,
        is_shown: bool,
        notices: &'a DeskNotices,
    },
    Look {
        look: ShownLook,
    },
    Notices {
        notices: &'a DeskNotices,
    },
    /// The window came on screen or changed places, or was put away.
    Screen {
        is_shown: bool,
    },
    /// Whether the pointer is on a card, which the page cannot tell while another app has the
    /// keyboard.
    Pointer {
        is_inside: bool,
    },
    Keyboard {
        has_it: bool,
    },
    Connection {
        connected: bool,
    },
    Operated {
        is_operated: bool,
    },
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ShownLook {
    language: &'static str,
    /// None follows the system.
    theme: Option<&'static str>,
}

impl From<Look> for ShownLook {
    fn from(look: Look) -> Self {
        Self {
            language: look.language(),
            theme: look.theme(),
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_model::{Appearance, LanguagePreference, Preferences};
    use serde_json::{Value, json};

    use super::*;
    use crate::notice_window::list::tests::listed;

    fn look(appearance: Appearance) -> ShownLook {
        Look::of(&Preferences {
            language: LanguagePreference::ZhCn,
            appearance,
            ..Preferences::default()
        })
        .into()
    }

    fn sent(update: &Update<'_>) -> Value {
        serde_json::to_value(update).unwrap()
    }

    #[test]
    fn messages_are_tagged_by_kind() {
        let notices = listed("a", 3, Vec::new());
        let state = sent(&Update::State {
            look: look(Appearance::Dark),
            connected: true,
            is_operated: false,
            is_shown: false,
            notices: &notices,
        });
        assert_eq!(state["kind"], "state");
        assert_eq!(state["look"], json!({"language": "zh-CN", "theme": "dark"}));
        assert_eq!(state["connected"], true);
        assert_eq!(state["isOperated"], false);
        assert_eq!(state["isShown"], false);
        assert_eq!(state["notices"]["revision"], 3);
        for (update, message) in [
            (
                Update::Look {
                    look: look(Appearance::System),
                },
                json!({"kind": "look", "look": {"language": "zh-CN", "theme": null}}),
            ),
            (
                Update::Screen { is_shown: true },
                json!({"kind": "screen", "isShown": true}),
            ),
            (
                Update::Pointer { is_inside: true },
                json!({"kind": "pointer", "isInside": true}),
            ),
            (
                Update::Keyboard { has_it: false },
                json!({"kind": "keyboard", "hasIt": false}),
            ),
            (
                Update::Connection { connected: false },
                json!({"kind": "connection", "connected": false}),
            ),
            (
                Update::Operated { is_operated: true },
                json!({"kind": "operated", "isOperated": true}),
            ),
        ] {
            assert_eq!(sent(&update), message);
        }
    }
}
