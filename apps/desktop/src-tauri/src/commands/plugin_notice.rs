//! A plugin's notification (`plugin.notified`) that came while the window was not in front: on a
//! Mac it becomes a system notification under the plugin's name. The window keeps any that did
//! not, to show once it is in front again.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cm_proto::{
    ApiError, MAX_PLUGIN_NAME_CHARS, MAX_PLUGIN_NOTICE_BODY_CHARS, MAX_PLUGIN_NOTICE_TITLE_CHARS,
};
use serde::Deserialize;
use tauri::{AppHandle, Manager};

use crate::native::NativeState;
use crate::system_notice::{self, PluginPage, is_page_id, is_plugin_id};
use crate::window;

/// What the window hands on of a `plugin.notified` event.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PluginNotice {
    plugin: String,
    name: String,
    title: String,
    body: String,
    #[serde(default)]
    page: Option<String>,
}

impl PluginNotice {
    fn check(&self) -> Result<(), ApiError> {
        if !is_plugin_id(&self.plugin) {
            return Err(ApiError::invalid_request("the plugin id is not one"));
        }
        if self.page.as_deref().is_some_and(|page| !is_page_id(page)) {
            return Err(ApiError::invalid_request("the page id is not one"));
        }
        let fits = |text: &str, max: usize| !text.trim().is_empty() && text.chars().count() <= max;
        let is_body_fit = self.body.chars().count() <= MAX_PLUGIN_NOTICE_BODY_CHARS;
        if !fits(&self.name, MAX_PLUGIN_NAME_CHARS)
            || !fits(&self.title, MAX_PLUGIN_NOTICE_TITLE_CHARS)
            || !is_body_fit
        {
            return Err(ApiError::invalid_request(
                "the plugin's name, title or text is empty or too long",
            ));
        }
        Ok(())
    }
}

/// Where a plugin's notification reaches the person from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// A system notification.
    System,
    /// The window shows it: now if it is in front, else once it is.
    Window,
}

fn reach(is_window_in_front: bool, can_notify: bool) -> Reach {
    if can_notify && !is_window_in_front {
        Reach::System
    } else {
        Reach::Window
    }
}

/// Shows `notice` as a system notification unless the window is in front after all; answers
/// whether it did.
#[tauri::command]
pub(crate) async fn plugin_notice(app: AppHandle, notice: PluginNotice) -> Result<bool, ApiError> {
    notice.check()?;
    if reach(is_window_in_front(&app), can_notify(&app)) == Reach::Window {
        return Ok(false);
    }
    let language = app.state::<NativeState>().language();
    let PluginNotice {
        plugin,
        name,
        title,
        body,
        page,
    } = notice;
    let note = system_notice::plugin_note(
        &PluginPage { plugin, page },
        &name,
        &title,
        &body,
        &number(),
        language,
    );
    Ok(system_notice::show_answered(note).await)
}

/// Sets each notification's id apart, also from those of earlier launches still on screen.
fn number() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    format!("{millis}-{}", COUNT.fetch_add(1, Ordering::Relaxed))
}

fn is_window_in_front(app: &AppHandle) -> bool {
    window::main_window(app).is_some_and(|main| {
        main.is_visible().unwrap_or(false)
            && !main.is_minimized().unwrap_or(false)
            && main.is_focused().unwrap_or(false)
    })
}

#[cfg(target_os = "macos")]
fn can_notify(app: &AppHandle) -> bool {
    app.try_state::<NativeState>()
        .is_some_and(|state| state.can_notify())
}

#[cfg(not(target_os = "macos"))]
fn can_notify(_app: &AppHandle) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn notice(value: serde_json::Value) -> Result<PluginNotice, String> {
        let notice: PluginNotice =
            serde_json::from_value(value).map_err(|error| error.to_string())?;
        notice.check().map_err(|error| error.message)?;
        Ok(notice)
    }

    fn valid() -> serde_json::Value {
        json!({
            "plugin": "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10",
            "name": "Quota alert",
            "title": "Almost out",
            "body": "",
            "page": "panel",
        })
    }

    #[test]
    fn a_system_notification_only_while_the_window_is_not_in_front() {
        assert_eq!(reach(false, true), Reach::System);
        assert_eq!(reach(true, true), Reach::Window);
        assert_eq!(reach(false, false), Reach::Window, "no notifications here");
        assert_eq!(reach(true, false), Reach::Window);
    }

    #[test]
    fn takes_only_a_notification_that_fits() {
        notice(valid()).unwrap();
        let mut without_page = valid();
        without_page.as_object_mut().unwrap().remove("page");
        notice(without_page).unwrap();
        let wrong = [
            ("plugin", json!("../x")),
            ("plugin", json!("")),
            ("page", json!("Panel")),
            ("name", json!(" ")),
            ("name", json!("n".repeat(MAX_PLUGIN_NAME_CHARS + 1))),
            ("title", json!("")),
            (
                "title",
                json!("字".repeat(MAX_PLUGIN_NOTICE_TITLE_CHARS + 1)),
            ),
            ("body", json!("x".repeat(MAX_PLUGIN_NOTICE_BODY_CHARS + 1))),
        ];
        for (field, value) in wrong {
            let mut request = valid();
            request[field] = value;
            assert!(notice(request).is_err(), "{field}");
        }
        let mut extra = valid();
        extra["at"] = json!("2026-12-12T08:00:00Z");
        assert!(notice(extra).is_err(), "only what it names");
    }

    #[test]
    fn each_notification_has_an_id_of_its_own() {
        assert_ne!(number(), number());
    }
}
