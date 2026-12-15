//! Keeps the app's window on the app's own pages, and hardens it. A file or link dropped onto a window, or any stray link, would otherwise
//! replace the interface with whatever it points at.
//!
//! WebKit asks about every navigation, a frame's included, with nothing but its URL. The
//! sign-in screens frame the account server's Turnstile page, which frames Cloudflare's
//! challenge, so those two may load as well; and a plugin's page loads into the frame the app
//! made a ticket for (`plugin_ui`). WebView2 asks here about a window's own page alone, which a
//! plugin page never is; `plugin_ui` guards its frames.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::utils::config::Csp;
use tauri::{Manager, Runtime, Url, Webview};

use crate::{plugin_ui, window};

/// Freezes `Object.prototype` in the main window before any page script runs, as Tauri's
/// `freezePrototype` would.
const FREEZE_PROTOTYPE: &str = "{ const label = window.__TAURI_INTERNALS__?.metadata?.currentWebview?.label; if (label === 'main') Object.freeze(Object.prototype); }";

/// Whether the window is the app's own: the main window.
pub(crate) fn is_app_window(label: &str) -> bool {
    label == window::MAIN
}

/// The dev server the pages load from in development builds, otherwise none.
#[cfg(windows)]
pub(crate) fn dev_url<R: Runtime>(webview: &tauri::Webview<R>) -> Option<Url> {
    if tauri::is_dev() {
        webview.config().build.dev_url.clone()
    } else {
        None
    }
}

pub(crate) fn guard<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("navigation-guard")
        .js_init_script(FREEZE_PROTOTYPE)
        .on_navigation(|webview, url| {
            // Development builds load the page from the dev server instead of the bundle.
            let dev_url = if tauri::is_dev() {
                webview.config().build.dev_url.as_ref()
            } else {
                None
            };
            let csp = webview.config().app.security.csp.as_ref();
            if plugin_ui::is_plugin_url(url) {
                return is_plugin_frame(webview, url);
            }
            let is_allowed = is_app_page(url, dev_url) || is_sign_in_frame(url, csp);
            if !is_allowed {
                // Only the scheme: the rest of a URL may carry tokens.
                tracing::warn!(
                    window = webview.label(),
                    scheme = url.scheme(),
                    "kept the window from leaving the app"
                );
            }
            is_allowed
        })
        .build()
}

/// A plugin's page, loading with the ticket the app made for this window's frame. WebView2
/// asks here only about the window's own page, which a plugin page must never become.
fn is_plugin_frame<R: Runtime>(webview: &Webview<R>, url: &Url) -> bool {
    let is_allowed =
        !cfg!(windows) && plugin_ui::redeem_ticket(webview.app_handle(), webview.label(), url);
    if !is_allowed {
        tracing::warn!(
            window = webview.label(),
            "kept a plugin page from loading without its ticket"
        );
    }
    is_allowed
}

pub(crate) fn is_app_page(url: &Url, dev_url: Option<&Url>) -> bool {
    // `tauri:` origins are opaque, so they are compared by their parts.
    let is_bundled = url.scheme() == "tauri" && url.host_str() == Some("localhost");
    let is_windows_bundle = cfg!(target_os = "windows")
        && url.scheme() == "http"
        && url.host_str() == Some("tauri.localhost")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    is_bundled || is_windows_bundle || dev_url.is_some_and(|dev| dev.origin() == url.origin())
}

/// The account server's Turnstile page, on an origin the CSP lets the app frame, or the
/// Cloudflare challenge that page frames (with the blank frames the challenge makes).
fn is_sign_in_frame(url: &Url, csp: Option<&Csp>) -> bool {
    let is_challenge = url.scheme() == "https"
        && url.host_str() == Some("challenges.cloudflare.com")
        && url.port().is_none();
    let is_blank_frame = url.scheme() == "about" && matches!(url.path(), "blank" | "srcdoc");
    let is_turnstile_page = url.path() == "/turnstile"
        && url.username().is_empty()
        && url.password().is_none()
        && framed_origins(csp).contains(&url.origin());
    is_challenge || is_blank_frame || is_turnstile_page
}

/// The http(s) origins in the CSP's `frame-src`.
fn framed_origins(csp: Option<&Csp>) -> Vec<url::Origin> {
    let sources: Vec<String> = match csp {
        Some(Csp::DirectiveMap(directives)) => directives
            .get("frame-src")
            .cloned()
            .map(Vec::from)
            .unwrap_or_default(),
        Some(Csp::Policy(policy)) => policy
            .split(';')
            .filter_map(|directive| directive.trim().strip_prefix("frame-src "))
            .flat_map(|sources| sources.split_whitespace().map(str::to_owned))
            .collect(),
        None => Vec::new(),
    };
    sources
        .iter()
        .filter_map(|source| Url::parse(source).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
        .filter(|url| !plugin_ui::is_plugin_url(url))
        .map(|url| url.origin())
        .collect()
}

#[cfg(test)]
mod tests {
    use tauri::utils::config::CspDirectiveSources;

    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn stays_on_the_bundled_pages() {
        assert!(is_app_page(&url("tauri://localhost/accounts/2"), None));
        for elsewhere in [
            "file:///Users/me/notes.txt",
            "https://claude.ai/login",
            "http://localhost:1420/",
            "tauri://elsewhere/",
            "about:blank",
        ] {
            assert!(!is_app_page(&url(elsewhere), None), "{elsewhere}");
        }
    }

    #[test]
    fn allows_the_dev_server_only_in_development() {
        let dev = url("http://localhost:1420/");
        assert!(is_app_page(
            &url("http://localhost:1420/settings/general"),
            Some(&dev)
        ));
        assert!(!is_app_page(&url("http://localhost:3000/"), Some(&dev)));
        assert!(!is_app_page(&url("https://localhost:1420/"), Some(&dev)));
    }

    #[test]
    fn permits_only_the_exact_windows_bundle_origin() {
        assert_eq!(
            is_app_page(&url("http://tauri.localhost/accounts/2"), None),
            cfg!(target_os = "windows")
        );
        for text in [
            "http://tauri.localhost:1234/",
            "http://tauri.localhost.evil.example/",
            "https://tauri.localhost/",
            "http://user@tauri.localhost/",
        ] {
            assert!(!is_app_page(&url(text), None), "{text}");
        }
    }

    fn frame_src(sources: &str) -> Csp {
        Csp::DirectiveMap(
            [(
                "frame-src".to_owned(),
                CspDirectiveSources::Inline(sources.to_owned()),
            )]
            .into(),
        )
    }

    #[test]
    fn lets_frames_load_only_the_turnstile_page_and_its_challenge() {
        let csp = frame_src("https://claude.example.com");
        for allowed in [
            "https://claude.example.com/turnstile?action=login&origin=tauri%3A%2F%2Flocalhost",
            "https://challenges.cloudflare.com/cdn-cgi/challenge-platform/h/b/turnstile/if/ov2",
            "about:blank",
            "about:srcdoc",
        ] {
            assert!(is_sign_in_frame(&url(allowed), Some(&csp)), "{allowed}");
        }
        for refused in [
            "https://claude.example.com/admin/",
            "https://claude.example.com/turnstile/../admin",
            "http://claude.example.com/turnstile",
            "https://claude.example.com:8443/turnstile",
            "https://user@claude.example.com/turnstile",
            "https://evil.example/turnstile",
            "https://challenges.cloudflare.com.evil.example/",
            "http://challenges.cloudflare.com/",
            "about:config",
            "data:text/html,<p>hi</p>",
        ] {
            assert!(!is_sign_in_frame(&url(refused), Some(&csp)), "{refused}");
        }
    }

    #[test]
    fn plugin_origins_framed_by_the_csp_are_no_sign_in_server() {
        let csp = frame_src("https://claude.example.com cmplugin: http://cmplugin.localhost");
        assert!(is_sign_in_frame(
            &url("https://claude.example.com/turnstile"),
            Some(&csp)
        ));
        for refused in [
            "http://cmplugin.localhost/turnstile",
            "cmplugin://weather/turnstile",
        ] {
            assert!(!is_sign_in_frame(&url(refused), Some(&csp)), "{refused}");
        }
        assert!(!is_app_page(&url("cmplugin://weather/ui/index.html"), None));
        assert!(!is_app_page(
            &url("http://cmplugin.localhost/weather/ui/index.html"),
            None
        ));
    }

    #[test]
    fn takes_the_server_from_the_csp_alone() {
        let page = url("https://claude.example.com/turnstile");
        assert!(!is_sign_in_frame(&page, None));
        assert!(!is_sign_in_frame(&page, Some(&frame_src("'none'"))));
        let policy = Csp::Policy(
            "default-src 'self'; frame-src https://claude.example.com; img-src 'self'".into(),
        );
        assert!(is_sign_in_frame(&page, Some(&policy)));
        let local = frame_src("http://127.0.0.1:58080");
        assert!(is_sign_in_frame(
            &url("http://127.0.0.1:58080/turnstile?action=register"),
            Some(&local)
        ));
    }

    /// The configuration leaves freezing to this plugin, which does it in the main window.
    #[test]
    fn freezes_the_prototype_in_the_main_window_only() {
        let config = include_str!("../tauri.conf.json");
        assert!(config.contains("\"freezePrototype\": false"));
        assert!(FREEZE_PROTOTYPE.contains(&format!("=== '{}'", window::MAIN)));
        assert!(FREEZE_PROTOTYPE.contains("Object.freeze(Object.prototype)"));
    }

    #[test]
    fn treats_only_the_main_window_as_the_apps_own() {
        assert!(is_app_window("main"));
        let id = cm_model::InstanceId::generate();
        assert!(!is_app_window(&format!(
            "browser-{}",
            id.as_uuid().simple()
        )));
    }
}
