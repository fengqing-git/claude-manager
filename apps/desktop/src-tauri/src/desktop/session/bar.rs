//! The app's bar in the strip above Linux's windows. The page draws it over its canvas, so
//! nothing in Linux covers it, takes it away or draws one of its own there. In a linked window
//! it says whose computer Linux runs on, over every window from its first moment to its last, in
//! full screen too; elsewhere who else operates this computer (`operator`), while someone does.

use cm_desktop_wire::WindowId;
use cm_model::Language;
use tauri::{AppHandle, Manager};

use super::Session;
use crate::desktop::commands::PLATFORM;
use crate::desktop::engine::PageMessage;
use crate::desktop::native;
use crate::linked_window::trust;
use crate::operated::Operator;
use crate::streams::send_json;

#[derive(Debug)]
pub(super) struct Bar {
    /// In a linked window, whose computer it shows.
    whose: Option<String>,
    pub(super) operator: Operator,
}

impl Bar {
    pub(super) fn of(app: &AppHandle, operator: Operator) -> Self {
        Self {
            whose: trust::whose(app),
            operator,
        }
    }

    fn is_up(&self) -> bool {
        self.whose.is_some() || self.operator.is_some()
    }

    /// What a page draws the bar from; with nothing to say, that it is over.
    fn message(&self, language: Language) -> PageMessage {
        let language = language.as_str();
        match &self.whose {
            Some(label) => PageMessage::Linked {
                label: label.clone(),
                language,
                platform: PLATFORM,
            },
            None => PageMessage::Session {
                grant: self.operator.as_deref().cloned().map(Box::new),
                language,
                platform: PLATFORM,
            },
        }
    }
}

impl Session {
    /// Whether the bar stands above Linux's windows.
    pub(super) fn has_bar(&self) -> bool {
        self.bar.is_up()
    }

    /// A page that (re)loaded hears of the one there is.
    pub(super) fn show_bar(&self, toplevel: WindowId) {
        if self.has_bar() {
            self.tell_bar(toplevel);
        }
    }

    pub(super) fn tell_bar(&self, toplevel: WindowId) {
        if let Some(channel) = self.channels.get(&toplevel) {
            send_json(channel, &self.bar.message(self.page_language()));
        }
    }

    /// The language the app's own parts of a page are in: Claude Manager's, which a desktop
    /// helper was started with.
    pub(super) fn page_language(&self) -> Language {
        let language = self
            .app
            .try_state::<crate::native::NativeState>()
            .map(|state| state.language());
        #[cfg(target_os = "macos")]
        let language = language.or_else(|| {
            self.app
                .try_state::<crate::desktop::PageLanguage>()
                .map(|page| page.0)
        });
        language.unwrap_or(Language::En)
    }

    /// Linux's limits with the strip as it is now, or once the window is back to normal.
    pub(super) fn apply_limits(&mut self, toplevel: WindowId) {
        let has_bar = self.has_bar();
        let Some(shown) = self.windows.get_mut(&toplevel) else {
            return;
        };
        if shown.limits == (None, None) && !shown.are_limits_held {
            return;
        }
        shown.are_limits_held = !native::is_normal(&shown.window);
        if !shown.are_limits_held {
            native::set_limits(&shown.window, shown.limits, has_bar);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cm_proto::PluginGrantState;
    use serde_json::json;

    use super::*;
    use crate::operated::tests::grant;

    fn said(bar: &Bar) -> serde_json::Value {
        serde_json::to_value(bar.message(Language::ZhCn)).unwrap()
    }

    #[test]
    fn a_linked_windows_bar_is_always_up_and_says_whose_computer_it_is() {
        let bar = Bar {
            whose: Some("Ada".to_owned()),
            operator: None,
        };
        assert!(bar.is_up());
        assert_eq!(
            said(&bar),
            json!({"type": "linked", "label": "Ada", "language": "zh-CN", "platform": PLATFORM})
        );
        // Even somebody without a name to show.
        let nameless = Bar {
            whose: Some(String::new()),
            operator: None,
        };
        assert!(nameless.is_up());
    }

    #[test]
    fn elsewhere_it_is_up_while_someone_operates_this_computer() {
        let mut bar = Bar {
            whose: None,
            operator: Some(Arc::new(grant("a", PluginGrantState::Active))),
        };
        assert!(bar.is_up());
        assert_eq!(said(&bar)["grant"]["id"], "a");
        bar.operator = None;
        assert!(!bar.is_up());
        assert_eq!(
            said(&bar),
            json!({"type": "session", "grant": null, "language": "zh-CN", "platform": PLATFORM})
        );
    }
}
