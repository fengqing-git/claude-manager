//! Notifications an earlier version left in macOS's Notification Center. The app posts none any
//! more and asks for no permission to: what it has to say comes in its own small window
//! (`docs/desktop.md`〈通知小窗〉). A click on an old one still brings the main window up, on what
//! the notification was about.

#[cfg(target_os = "macos")]
mod macos;

use cm_proto::DeskNoticePlace;

/// Something of 協作 that needed the person, followed by its id.
const NEEDS_YOU_PREFIX: &str = "needs-you-";
/// A plugin's: `plugin/<plugin>/<page>/<number>`, the page empty without one.
const PLUGIN_PREFIX: &str = "plugin/";

/// Whether the old notifications are this program's to answer: the installed app's, not a
/// self-test's.
pub(crate) fn is_available(is_self_test: bool) -> bool {
    !is_self_test && cfg!(target_os = "macos") && cm_platform::is_installed_app()
}

/// Has a click on an old notification open what it was about.
#[cfg(target_os = "macos")]
pub(crate) fn open_on_click<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let app = app.clone();
    macos::open_on_click(Box::new(move |id: &str| {
        crate::notice_window::open(&app, place_of(id));
    }));
}

/// What the notification `id` was about: 協作, a plugin's page, or else the app as it is.
fn place_of(id: &str) -> DeskNoticePlace {
    if id.starts_with(NEEDS_YOU_PREFIX) {
        return DeskNoticePlace::Crew { project: None };
    }
    plugin_page_of(id).unwrap_or(DeskNoticePlace::App)
}

/// The plugin's page the notification `id` was about, when it was a plugin's.
fn plugin_page_of(id: &str) -> Option<DeskNoticePlace> {
    let mut parts = id.strip_prefix(PLUGIN_PREFIX)?.split('/');
    let (plugin, page, _number) = (parts.next()?, parts.next()?, parts.next()?);
    let is_valid =
        parts.next().is_none() && is_plugin_id(plugin) && (page.is_empty() || is_page_id(page));
    is_valid.then(|| DeskNoticePlace::Plugin {
        plugin: plugin.to_owned(),
        page: (!page.is_empty()).then(|| page.to_owned()),
    })
}

/// A plugin's id in the store, as it may stand in a notification's id.
fn is_plugin_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// A page's id, as manifests may name one (`[a-z][a-z0-9-]{0,31}`).
fn is_page_id(page: &str) -> bool {
    let mut bytes = page.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && page.len() <= 32
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLUGIN: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";

    #[test]
    fn a_self_test_or_a_build_outside_the_app_answers_none() {
        assert!(!is_available(true));
        // Test programs run from the build folder, not an app bundle.
        assert!(!is_available(false));
    }

    #[test]
    fn what_needed_the_person_opens_the_crew() {
        for id in [
            "needs-you-t7k2a",
            "needs-you-due-k7f2a9",
            "needs-you-terminal-q7f2a9",
            "needs-you-",
        ] {
            assert_eq!(
                place_of(id),
                DeskNoticePlace::Crew { project: None },
                "{id}"
            );
        }
    }

    #[test]
    fn a_plugins_opens_the_page_it_named() {
        let place = |page: Option<&str>| DeskNoticePlace::Plugin {
            plugin: PLUGIN.to_owned(),
            page: page.map(str::to_owned),
        };
        assert_eq!(
            place_of(&format!("plugin/{PLUGIN}/panel/1765526400000-3")),
            place(Some("panel"))
        );
        assert_eq!(
            place_of(&format!("plugin/{PLUGIN}//1765526400000-4")),
            place(None)
        );
    }

    #[test]
    fn any_other_brings_the_app_up_as_it_is() {
        for id in [
            "",
            "open-files-low",
            "crew-quota-gpt-weekly",
            // None of these was ever a plugin's.
            "plugin/",
            "plugin/x/panel",
            "plugin/x/panel/1/2",
            "plugin/x y/panel/1",
            "plugin//panel/1",
            "plugin/x/Panel/1",
            "plugin/x/../1",
            &format!("plugin/{}/panel/1", "a".repeat(65)),
        ] {
            assert_eq!(place_of(id), DeskNoticePlace::App, "{id}");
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
