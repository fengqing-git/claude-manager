//! A plugin's notification as a system notification. Its title starts with the plugin's name, so
//! it never reads as the app's own words; a click on it opens the plugin's page in the window.

use cm_model::Language;
use cm_model::plain_text::{plain_line, plain_paragraphs};
use cm_proto::{
    MAX_PLUGIN_NAME_CHARS, MAX_PLUGIN_NOTICE_BODY_CHARS, MAX_PLUGIN_NOTICE_TITLE_CHARS,
};
use serde::Serialize;

use super::SystemNote;

/// Plugins' notifications: `plugin/<plugin>/<page>/<number>`, the page empty without one.
const PREFIX: &str = "plugin/";

/// What the window hears when a plugin's notification is clicked: open this page of the plugin.
#[cfg(target_os = "macos")]
const OPEN_EVENT: &str = "cm://plugin-notice";

/// A plugin, and the page of it a click on its notification opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PluginPage {
    pub(crate) plugin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) page: Option<String>,
}

/// A plugin's id in the store, as it may stand in a notification's id.
pub(crate) fn is_plugin_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// A page's id, as manifests may name one (`[a-z][a-z0-9-]{0,31}`).
pub(crate) fn is_page_id(page: &str) -> bool {
    let mut bytes = page.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && page.len() <= 32
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// `target`'s notification `title` with `body`, under the plugin's `name`. `number` keeps its
/// id apart from every other, so none takes another's place.
pub(crate) fn plugin_note(
    target: &PluginPage,
    name: &str,
    title: &str,
    body: &str,
    number: &str,
    language: Language,
) -> SystemNote {
    let name = plain_line(name, MAX_PLUGIN_NAME_CHARS);
    let title = plain_line(title, MAX_PLUGIN_NOTICE_TITLE_CHARS);
    SystemNote {
        id: format!(
            "{PREFIX}{}/{}/{number}",
            target.plugin,
            target.page.as_deref().unwrap_or_default()
        ),
        title: match language {
            Language::ZhTw => format!("插件「{name}」：{title}"),
            Language::ZhCn => format!("插件“{name}”：{title}"),
            Language::Ja => format!("プラグイン「{name}」：{title}"),
            Language::En => format!("Plugin “{name}”: {title}"),
        },
        body: plain_paragraphs(body, MAX_PLUGIN_NOTICE_BODY_CHARS),
    }
}

/// The plugin and page the notification `id` is about, when it is a plugin's.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn page_of(id: &str) -> Option<PluginPage> {
    let mut parts = id.strip_prefix(PREFIX)?.split('/');
    let (plugin, page, _number) = (parts.next()?, parts.next()?, parts.next()?);
    let is_valid =
        parts.next().is_none() && is_plugin_id(plugin) && (page.is_empty() || is_page_id(page));
    is_valid.then(|| PluginPage {
        plugin: plugin.to_owned(),
        page: (!page.is_empty()).then(|| page.to_owned()),
    })
}

/// Brings the window up and has it open `target`.
#[cfg(target_os = "macos")]
pub(crate) fn open<R: tauri::Runtime>(app: &tauri::AppHandle<R>, target: &PluginPage) {
    use tauri::Emitter;

    crate::window::reveal(app);
    if let Err(error) = app.emit_to(crate::window::MAIN, OPEN_EVENT, target) {
        tracing::warn!(%error, "could not hand a plugin's notification to the window");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLUGIN: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";

    fn target(page: Option<&str>) -> PluginPage {
        PluginPage {
            plugin: PLUGIN.to_owned(),
            page: page.map(str::to_owned),
        }
    }

    #[test]
    fn the_title_names_the_plugin_in_every_language() {
        let note =
            |language| plugin_note(&target(None), "額度提醒", "快用完了", "", "1", language).title;
        assert_eq!(note(Language::ZhTw), "插件「額度提醒」：快用完了");
        assert_eq!(note(Language::ZhCn), "插件“額度提醒”：快用完了");
        assert_eq!(note(Language::Ja), "プラグイン「額度提醒」：快用完了");
        assert_eq!(note(Language::En), "Plugin “額度提醒”: 快用完了");
    }

    #[test]
    fn what_the_plugin_wrote_stays_plain_text_and_within_its_limits() {
        let note = plugin_note(
            &target(Some("panel")),
            "\u{202e}Quota\u{7}",
            &format!("Almost\nout{}", "!".repeat(200)),
            &format!("Line one\u{1b}[2J\r\n\n\n\nline two{}", "x".repeat(2000)),
            "1",
            Language::En,
        );
        assert!(note.title.starts_with("Plugin “Quota”: Almost out!!!"));
        assert_eq!(
            note.title.chars().count(),
            "Plugin “Quota”: ".chars().count() + MAX_PLUGIN_NOTICE_TITLE_CHARS
        );
        assert!(note.body.starts_with("Line one[2J\n\nline twoxxx"));
        assert_eq!(note.body.chars().count(), MAX_PLUGIN_NOTICE_BODY_CHARS);
        assert!(note.body.ends_with('…'));
    }

    #[test]
    fn a_click_finds_the_plugin_and_page_again() {
        for page in [Some("panel"), None] {
            let note = plugin_note(
                &target(page),
                "Quota",
                "Out",
                "",
                "1765526400000-3",
                Language::En,
            );
            assert_eq!(page_of(&note.id), Some(target(page)), "{}", note.id);
        }
        for id in [
            "needs-you-t7k2a",
            "plugin/",
            "plugin/x/panel",
            "plugin/x/panel/1/2",
            "plugin/x y/panel/1",
            "plugin/x/Panel/1",
            "plugin/x/../1",
            &format!("plugin/{}/panel/1", "a".repeat(65)),
        ] {
            assert_eq!(page_of(id), None, "{id}");
        }
    }

    #[test]
    fn page_ids_are_those_manifests_may_name() {
        for page in ["panel", "a", "quota-2", &"a".repeat(32)] {
            assert!(is_page_id(page), "{page}");
        }
        for page in ["", "2panel", "Panel", "-a", "a_b", "a/b", &"a".repeat(33)] {
            assert!(!is_page_id(page), "{page}");
        }
    }
}
