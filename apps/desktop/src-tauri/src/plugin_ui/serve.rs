//! Serves plugin files under the `cmplugin` scheme. The shell never reads a plugin's folder: it
//! asks the daemon (`plugin.uiFile`), whose signed package decides which files exist, and serves
//! them read-only to the windows that may show that plugin.

use std::future::Future;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_proto::method::{self, Method as _};
use cm_proto::{ApiError, ErrorCode, MAX_PLUGIN_UI_FILE_BYTES, PluginUiFile, PluginUiFileQuery};
use tauri::http::{Method, Request, Response, StatusCode};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder, Url};

use super::address::{Form, PluginAddress, plugin_source};
use super::content;
use super::may_show;
use crate::link::{DaemonLink, remote_refusal};

pub(super) fn handle<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = context.app_handle().clone();
    let window = context.webview_label().to_owned();
    let method = request.method().clone();
    let uri = request.uri().to_string();
    tauri::async_runtime::spawn(async move {
        let fetch = |query: PluginUiFileQuery| {
            let app = app.clone();
            async move {
                match app.try_state::<DaemonLink>() {
                    // Another computer's plugins aren't shown here (`link::forward`).
                    Some(link) if link.is_remote() => {
                        Err(remote_refusal(method::PluginUiFileGet::NAME))
                    }
                    Some(link) => link.call_typed::<method::PluginUiFileGet>(query).await,
                    None => Err(ApiError::disconnected()),
                }
            }
        };
        responder.respond(respond(&window, &method, &uri, Form::CURRENT, fetch).await);
    });
}

/// The answer to a request from the window `window`; `fetch` asks the daemon for a file.
async fn respond<F, Fut>(
    window: &str,
    method: &Method,
    uri: &str,
    form: Form,
    fetch: F,
) -> Response<Vec<u8>>
where
    F: FnOnce(PluginUiFileQuery) -> Fut,
    Fut: Future<Output = Result<PluginUiFile, ApiError>>,
{
    if method != Method::GET {
        return content::refusal(StatusCode::METHOD_NOT_ALLOWED);
    }
    let url = Url::parse(uri).ok();
    let Some(address) = url
        .as_ref()
        .and_then(|url| PluginAddress::parse_request(url, form))
    else {
        tracing::warn!(
            window,
            scheme = url.as_ref().map(Url::scheme),
            host = url.as_ref().and_then(Url::host_str),
            "a window asked for an address that names no plugin file"
        );
        return content::refusal(StatusCode::NOT_FOUND);
    };
    if !may_show(window, &address.slug) {
        tracing::warn!(window, "a window asked for a plugin file it may not show");
        return content::refusal(StatusCode::NOT_FOUND);
    }
    let query = PluginUiFileQuery {
        slug: address.slug.clone(),
        path: address.path.clone(),
    };
    match fetch(query).await {
        Ok(file) => match decode(&file) {
            Some(bytes) => content::file(&address.path, &plugin_source(&address.slug, form), bytes),
            None => content::refusal(StatusCode::BAD_GATEWAY),
        },
        Err(error) if error.code == ErrorCode::NotFound => content::refusal(StatusCode::NOT_FOUND),
        Err(error) => {
            tracing::debug!(code = %error.code, "could not get a plugin file");
            content::refusal(StatusCode::SERVICE_UNAVAILABLE)
        }
    }
}

fn decode(file: &PluginUiFile) -> Option<Vec<u8>> {
    let bytes = STANDARD.decode(&file.base64).ok()?;
    (u64::try_from(bytes.len()).ok()? <= MAX_PLUGIN_UI_FILE_BYTES).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::plugin_ui::SCHEME;

    fn file(bytes: &[u8]) -> Result<PluginUiFile, ApiError> {
        Ok(PluginUiFile {
            // The daemon's word for the type is not taken.
            content_type: "text/html".to_owned(),
            base64: STANDARD.encode(bytes),
        })
    }

    /// Answers `uri` for `window`, and what the daemon was asked, if anything.
    fn ask(
        window: &str,
        uri: &str,
        answer: Result<PluginUiFile, ApiError>,
    ) -> (Response<Vec<u8>>, Option<PluginUiFileQuery>) {
        ask_on(Form::Scheme, window, uri, answer)
    }

    fn ask_on(
        form: Form,
        window: &str,
        uri: &str,
        answer: Result<PluginUiFile, ApiError>,
    ) -> (Response<Vec<u8>>, Option<PluginUiFileQuery>) {
        let asked = RefCell::new(None);
        let fetch = |query: PluginUiFileQuery| {
            *asked.borrow_mut() = Some(query);
            async { answer }
        };
        let response =
            tauri::async_runtime::block_on(respond(window, &Method::GET, uri, form, fetch));
        (response, asked.into_inner())
    }

    mod wry_0_57 {
        pub(super) fn is_work_around_uri(uri: &str, http_or_https: &str, protocol: &str) -> bool {
            uri.strip_prefix(http_or_https)
                .and_then(|rest| rest.strip_prefix("://"))
                .and_then(|rest| rest.strip_prefix(protocol))
                .and_then(|rest| rest.strip_prefix("."))
                .is_some()
        }

        pub(super) fn revert_uri_work_around(
            uri: &str,
            http_or_https: &str,
            protocol: &str,
        ) -> String {
            uri.replace(
                &work_around_uri_prefix(http_or_https, protocol),
                &original_uri_prefix(protocol),
            )
        }

        fn original_uri_prefix(protocol: &str) -> String {
            format!("{protocol}://")
        }

        fn work_around_uri_prefix(http_or_https: &str, protocol: &str) -> String {
            format!("{http_or_https}://{protocol}.")
        }
    }

    fn header<'a>(response: &'a Response<Vec<u8>>, name: &str) -> &'a str {
        response.headers()[name].to_str().unwrap()
    }

    #[test]
    fn serves_the_daemons_file_with_its_own_type_and_policy() {
        let (response, asked) = ask(
            "main",
            "cmplugin://weather/ui/app.js?cm-frame=x",
            file(b"console.log(1)"),
        );
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"console.log(1)");
        assert_eq!(
            header(&response, "content-type"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(header(&response, "x-content-type-options"), "nosniff");
        assert!(
            header(&response, "content-security-policy").contains("script-src cmplugin://weather;")
        );
        let asked = asked.unwrap();
        assert_eq!(
            (asked.slug.as_str(), asked.path.as_str()),
            ("weather", "ui/app.js")
        );
    }

    #[test]
    fn never_asks_for_what_is_not_a_page_file() {
        for uri in [
            "cmplugin://weather/cm-plugin.json",
            "cmplugin://weather/ui/../plugin.wasm",
            "cmplugin://weather/ui/..%2f..%2fdata/secrets.json",
            "cmplugin://Weather/ui/index.html",
            "cmplugin://weather/ui/%2e%2e/%2e%2e/x",
            "tauri://localhost/index.html",
            "not a url",
        ] {
            let (response, asked) = ask("main", uri, file(b"x"));
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
            assert!(asked.is_none(), "{uri} reached the daemon");
            assert!(response.body().is_empty());
        }
    }

    #[test]
    fn a_window_gets_only_the_plugins_it_may_show() {
        let (response, asked) = ask(
            "plugin-notes:main",
            "cmplugin://weather/ui/index.html",
            file(b"x"),
        );
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(asked.is_none());
        let (response, _) = ask("desktop-3", "cmplugin://weather/ui/index.html", file(b"x"));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let (response, _) = ask(
            "plugin-weather:main",
            "cmplugin://weather/ui/index.html",
            file(b"<p>"),
        );
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[test]
    fn reads_only() {
        let response = tauri::async_runtime::block_on(respond(
            "main",
            &Method::POST,
            "cmplugin://weather/ui/index.html",
            Form::Scheme,
            |_| async { file(b"x") },
        ));
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    }

    #[test]
    fn the_daemons_refusals_and_absence_show_nothing() {
        let (missing, _) = ask(
            "main",
            "cmplugin://weather/ui/gone.html",
            Err(ApiError::not_found("file", "ui/gone.html")),
        );
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let (away, _) = ask(
            "main",
            "cmplugin://weather/ui/index.html",
            Err(ApiError::disconnected()),
        );
        assert_eq!(away.status(), StatusCode::SERVICE_UNAVAILABLE);
        let (garbled, _) = ask(
            "main",
            "cmplugin://weather/ui/index.html",
            Ok(PluginUiFile {
                content_type: "text/html".into(),
                base64: "%%%".into(),
            }),
        );
        assert_eq!(garbled.status(), StatusCode::BAD_GATEWAY);
        for response in [&missing, &away, &garbled] {
            assert!(response.body().is_empty());
            assert_eq!(header(response, "cache-control"), "no-store");
        }
    }

    #[test]
    fn on_windows_serves_the_address_wry_hands_over() {
        let (response, asked) = ask_on(
            Form::Localhost,
            "main",
            "cmplugin://localhost/weather/ui/index.html",
            file(b"<p>"),
        );
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"<p>");
        assert!(
            header(&response, "content-security-policy")
                .contains("script-src http://cmplugin.localhost/weather/;")
        );
        let asked = asked.unwrap();
        assert_eq!(
            (asked.slug.as_str(), asked.path.as_str()),
            ("weather", "ui/index.html")
        );
    }

    #[test]
    fn on_windows_never_asks_for_what_is_not_a_page_file() {
        for uri in [
            "cmplugin://localhost/weather/cm-plugin.json",
            "cmplugin://localhost/weather/ui/../cm-plugin.json",
            "cmplugin://localhost/weather/ui/%2e%2e/cm-plugin.json",
            "cmplugin://localhost/weather/ui/..%2fcm-plugin.json",
            "cmplugin://localhost/weather/ui/",
            "cmplugin://localhost:8080/weather/ui/index.html",
            "cmplugin://evil.localhost/weather/ui/index.html",
            "cmplugin://weather/ui/index.html",
            "http://cmplugin.localhost/weather/ui/index.html",
        ] {
            let (response, asked) = ask_on(Form::Localhost, "main", uri, file(b"x"));
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
            assert!(asked.is_none(), "{uri} reached the daemon");
            assert!(response.body().is_empty());
        }
    }

    #[test]
    fn on_windows_a_window_gets_only_the_plugins_it_may_show() {
        for uri in [
            "cmplugin://localhost/weather/ui/index.html",
            "cmplugin://localhost/notes/ui/../../weather/ui/index.html",
        ] {
            let (response, asked) = ask_on(Form::Localhost, "plugin-notes:main", uri, file(b"x"));
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
            assert!(asked.is_none(), "{uri} reached the daemon");
        }
        let (response, _) = ask_on(
            Form::Localhost,
            "plugin-notes:main",
            "cmplugin://localhost/notes/ui/index.html",
            file(b"x"),
        );
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[test]
    fn serves_what_webview2_asks_for_once_wry_rewrites_it() {
        let token = "0123456789abcdef0123456789abcdef";
        for (path, ticket) in [
            ("ui/index.html", Some(token)),
            ("ui/cm-plugin-ui.js", None),
            ("ui/assets/main.js", None),
            ("ui/pages/settings.html", Some(token)),
        ] {
            let seen = PluginAddress::new("weather", path)
                .unwrap()
                .url(Form::Localhost, ticket);
            assert!(
                wry_0_57::is_work_around_uri(&seen, "http", SCHEME),
                "{seen}"
            );
            let handed = wry_0_57::revert_uri_work_around(&seen, "http", SCHEME);
            assert!(handed.starts_with("cmplugin://localhost/weather/"));
            let (response, asked) = ask_on(Form::Localhost, "main", &handed, file(b"x"));
            assert_eq!(response.status(), StatusCode::OK, "{handed}");
            let asked = asked.unwrap();
            assert_eq!(
                (asked.slug.as_str(), asked.path.as_str()),
                ("weather", path)
            );
        }
        let seen = PluginAddress::new("weather", "ui/index.html")
            .unwrap()
            .url(Form::Scheme, Some(token));
        let (response, _) = ask_on(Form::Scheme, "main", &seen, file(b"x"));
        assert_eq!(response.status(), StatusCode::OK, "{seen}");
    }
}
