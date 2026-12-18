//! Where a plugin's page files are: `cmplugin://<slug>/<path>` on macOS, and on Windows, where a
//! custom scheme becomes a host under `localhost`, `http://cmplugin.localhost/<slug>/<path>`.
//! The path is the file's path in the package, always under `ui/`.

use tauri::Url;

use super::SCHEME;

/// The host plugin files have on Windows.
const WINDOWS_HOST: &str = "cmplugin.localhost";
/// The query that lets the one load the app made for a frame through the navigation guard.
const TICKET_KEY: &str = "cm-frame";
/// The package checker's limits on paths, so nothing it refused can be asked for.
const MAX_PATH_BYTES: usize = 200;
const MAX_SEGMENT_BYTES: usize = 64;
const DEVICE_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// How plugin file URLs are written on a platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// macOS: the scheme itself, with the slug as host.
    Scheme,
    /// Windows: the `localhost` host WebView2 serves custom schemes under.
    Localhost,
}

impl Form {
    pub(crate) const CURRENT: Self = if cfg!(windows) {
        Self::Localhost
    } else {
        Self::Scheme
    };
}

/// One file of one plugin's pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PluginAddress {
    pub(crate) slug: String,
    /// In the package, under `ui/`.
    pub(crate) path: String,
}

impl PluginAddress {
    pub(crate) fn new(slug: &str, path: &str) -> Option<Self> {
        (is_slug(slug) && is_ui_path(path)).then(|| Self {
            slug: slug.to_owned(),
            path: path.to_owned(),
        })
    }

    /// The file a URL asks for, ignoring its query; `None` unless it is exactly one.
    pub(crate) fn parse(url: &Url, form: Form) -> Option<Self> {
        match form {
            Form::Scheme => Self::read(url, SCHEME, None),
            Form::Localhost => Self::read(url, "http", Some(WINDOWS_HOST)),
        }
    }

    /// The file a request to the scheme's handler asks for, which on Windows wry 0.57 hands over
    /// with WebView2's `http://cmplugin.localhost/` turned back into `cmplugin://localhost/`, so
    /// check this again when upgrading wry.
    pub(crate) fn parse_request(url: &Url, form: Form) -> Option<Self> {
        match form {
            Form::Scheme => Self::parse(url, form),
            Form::Localhost => Self::read(url, SCHEME, Some("localhost")),
        }
    }

    fn read(url: &Url, scheme: &str, host: Option<&str>) -> Option<Self> {
        if url.scheme() != scheme
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return None;
        }
        let path = url.path().strip_prefix('/')?;
        let (slug, path) = match host {
            None => (url.host_str()?, path),
            Some(host) if url.host_str() == Some(host) => path.split_once('/')?,
            Some(_) => return None,
        };
        Self::new(slug, path)
    }

    pub(crate) fn url(&self, form: Form, ticket: Option<&str>) -> String {
        let base = match form {
            Form::Scheme => format!("{SCHEME}://{}/{}", self.slug, self.path),
            Form::Localhost => format!("http://{WINDOWS_HOST}/{}/{}", self.slug, self.path),
        };
        match ticket {
            Some(ticket) => format!("{base}?{TICKET_KEY}={ticket}"),
            None => base,
        }
    }
}

/// The CSP source that covers one plugin's files and no other's.
pub(crate) fn plugin_source(slug: &str, form: Form) -> String {
    match form {
        Form::Scheme => format!("{SCHEME}://{slug}"),
        Form::Localhost => format!("http://{WINDOWS_HOST}/{slug}/"),
    }
}

/// The ticket a URL carries, when its whole query is one.
pub(crate) fn ticket(url: &Url) -> Option<&str> {
    let ticket = url.query()?.strip_prefix(TICKET_KEY)?.strip_prefix('=')?;
    super::tickets::is_token(ticket).then_some(ticket)
}

/// Any URL on the plugin files' origin, valid or not: what no window may show as its page.
pub(crate) fn is_plugin_url(url: &Url) -> bool {
    url.scheme().eq_ignore_ascii_case(SCHEME)
        || (matches!(url.scheme(), "http" | "https")
            && url
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case(WINDOWS_HOST)))
}

/// A plugin's slug: 3–40 lowercase letters and digits in groups joined by single hyphens, or
/// for one loaded from a folder in developer mode, `dev--` and such a slug, which the store
/// never gives.
pub(crate) fn is_slug(slug: &str) -> bool {
    is_store_slug(slug.strip_prefix(cm_proto::DEV_SLUG_PREFIX).unwrap_or(slug))
}

fn is_store_slug(slug: &str) -> bool {
    (3..=40).contains(&slug.len())
        && slug.split('-').all(|group| {
            !group.is_empty()
                && group
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// A file of the pages: a path a package may hold, inside `ui/`. Plain ASCII only, so nothing
/// encoded (`%2e`, `%2f`, `%5c`) gets through.
pub(crate) fn is_ui_path(path: &str) -> bool {
    path.strip_prefix("ui/")
        .is_some_and(|rest| !rest.is_empty())
        && path.len() <= MAX_PATH_BYTES
        && path.split('/').all(is_segment)
}

/// An HTML file of the pages, as a placement's `entry` must be.
pub(crate) fn is_entry(path: &str) -> bool {
    is_ui_path(path)
        && path
            .rsplit_once('.')
            .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("html"))
}

fn is_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let (Some(first), Some(last)) = (bytes.first(), bytes.last()) else {
        return false;
    };
    bytes.len() <= MAX_SEGMENT_BYTES
        && (first.is_ascii_alphanumeric() || *first == b'_')
        && *last != b'.'
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        && !is_device_name(segment)
}

/// `CON`, `NUL`, `COM1`, `LPT9` and the like, with or without an extension, in any case.
fn is_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if DEVICE_NAMES.contains(&stem.as_str()) {
        return true;
    }
    let numbered = stem
        .strip_prefix("com")
        .or_else(|| stem.strip_prefix("lpt"));
    numbered.is_some_and(|number| matches!(number.as_bytes(), [b'1'..=b'9']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn address(slug: &str, path: &str) -> PluginAddress {
        PluginAddress::new(slug, path).unwrap()
    }

    #[test]
    fn reads_both_platforms_forms() {
        assert_eq!(
            PluginAddress::parse(&url("cmplugin://weather/ui/index.html"), Form::Scheme),
            Some(address("weather", "ui/index.html"))
        );
        assert_eq!(
            PluginAddress::parse(
                &url("http://cmplugin.localhost/weather/ui/js/app.js"),
                Form::Localhost
            ),
            Some(address("weather", "ui/js/app.js"))
        );
        // The query is the frame's ticket; it names no other file.
        assert_eq!(
            PluginAddress::parse(
                &url("cmplugin://weather/ui/index.html?cm-frame=0123"),
                Form::Scheme
            ),
            Some(address("weather", "ui/index.html"))
        );
        // Each platform reads its own form only.
        assert_eq!(
            PluginAddress::parse(&url("cmplugin://weather/ui/index.html"), Form::Localhost),
            None
        );
        assert_eq!(
            PluginAddress::parse(
                &url("http://cmplugin.localhost/weather/ui/index.html"),
                Form::Scheme
            ),
            None
        );
    }

    #[test]
    fn the_handler_reads_what_wry_hands_it() {
        assert_eq!(
            PluginAddress::parse_request(
                &url("cmplugin://localhost/weather/ui/index.html?cm-frame=0123"),
                Form::Localhost
            ),
            Some(address("weather", "ui/index.html"))
        );
        assert_eq!(
            PluginAddress::parse_request(
                &url("cmplugin://localhost/dev--weather/ui/js/app.js"),
                Form::Localhost
            ),
            Some(address("dev--weather", "ui/js/app.js"))
        );
        assert_eq!(
            PluginAddress::parse_request(&url("cmplugin://weather/ui/index.html"), Form::Scheme),
            Some(address("weather", "ui/index.html"))
        );
        for text in [
            "cmplugin://localhost/weather/cm-plugin.json",
            "cmplugin://localhost/weather/plugin.wasm",
            "cmplugin://localhost/weather/ui/../cm-plugin.json",
            "cmplugin://localhost/weather/ui/%2e%2e/cm-plugin.json",
            "cmplugin://localhost/weather/ui/..%2fcm-plugin.json",
            "cmplugin://localhost/weather/ui/..%5ccm-plugin.json",
            "cmplugin://localhost/weather/ui/caf%C3%A9.html",
            "cmplugin://localhost/weather/ui/",
            "cmplugin://localhost/weather",
            "cmplugin://localhost/",
            "cmplugin://localhost/Weather/ui/index.html",
            "cmplugin://localhost:8080/weather/ui/index.html",
            "cmplugin://user@localhost/weather/ui/index.html",
            "cmplugin://evil.localhost/weather/ui/index.html",
            "cmplugin://localhost.evil.example/weather/ui/index.html",
            "cmplugin://weather/ui/index.html",
            "http://cmplugin.localhost/weather/ui/index.html",
            "http://localhost/weather/ui/index.html",
        ] {
            assert_eq!(
                PluginAddress::parse_request(&url(text), Form::Localhost),
                None,
                "{text}"
            );
        }
        for text in [
            "cmplugin://localhost/weather/ui/index.html",
            "http://cmplugin.localhost/weather/ui/index.html",
        ] {
            assert_eq!(
                PluginAddress::parse_request(&url(text), Form::Scheme),
                None,
                "{text}"
            );
        }
    }

    #[test]
    fn refuses_whatever_could_reach_another_file() {
        for text in [
            // Outside `ui/`, or `ui/` itself.
            "cmplugin://weather/cm-plugin.json",
            "cmplugin://weather/plugin.wasm",
            "cmplugin://weather/ui/",
            "cmplugin://weather/",
            // Climbing out: the URL parser resolves `..` first, so these leave `ui/`.
            "cmplugin://weather/ui/../cm-plugin.json",
            "cmplugin://weather/ui/%2e%2e/cm-plugin.json",
            // Encoded separators and dots stay encoded, and nothing encoded passes.
            "cmplugin://weather/ui/..%2fcm-plugin.json",
            "cmplugin://weather/ui/..%2Fcm-plugin.json",
            "cmplugin://weather/ui/..%5ccm-plugin.json",
            "cmplugin://weather/ui/%2e%2e%2fcm-plugin.json",
            "cmplugin://weather/ui/a%00.html",
            "cmplugin://weather/ui/caf%C3%A9.html",
            "cmplugin://weather/ui/a\\..\\b.html",
            // Odd segments.
            "cmplugin://weather/ui//index.html",
            "cmplugin://weather/ui/.hidden",
            "cmplugin://weather/ui/index.html.",
            "cmplugin://weather/ui/-x.html",
            "cmplugin://weather/ui/nul.html",
            "cmplugin://weather/ui/sub/COM1",
            // Slugs that are not one.
            "cmplugin://Weather/ui/index.html",
            "cmplugin://we/ui/index.html",
            "cmplugin://weather--x/ui/index.html",
            "cmplugin://-weather/ui/index.html",
            "cmplugin://weather_x/ui/index.html",
            // Anything else in the authority.
            "cmplugin://user@weather/ui/index.html",
            "cmplugin://weather:8080/ui/index.html",
        ] {
            assert_eq!(
                PluginAddress::parse(&url(text), Form::Scheme),
                None,
                "{text}"
            );
        }
        for text in [
            "http://cmplugin.localhost/weather/cm-plugin.json",
            "http://cmplugin.localhost/weather/ui/../cm-plugin.json",
            "http://cmplugin.localhost/weather/ui/..%2f..%2fother/ui/index.html",
            "http://cmplugin.localhost/weather",
            "http://cmplugin.localhost/",
            "http://cmplugin.localhost:8080/weather/ui/index.html",
            "https://cmplugin.localhost/weather/ui/index.html",
            "http://cmplugin.localhost.evil.example/weather/ui/index.html",
            "http://tauri.localhost/weather/ui/index.html",
        ] {
            assert_eq!(
                PluginAddress::parse(&url(text), Form::Localhost),
                None,
                "{text}"
            );
        }
    }

    #[test]
    fn a_climb_on_windows_names_another_plugin_which_the_csp_keeps_out() {
        // The URL parser resolves the climb first: the address is the other plugin's, which a
        // frame can neither load (its CSP names its own plugin's path alone) nor navigate to
        // (no ticket).
        assert_eq!(
            PluginAddress::parse(
                &url("http://cmplugin.localhost/weather/ui/../../other/ui/x.js"),
                Form::Localhost
            ),
            Some(address("other", "ui/x.js"))
        );
        assert_eq!(
            plugin_source("weather", Form::Localhost),
            "http://cmplugin.localhost/weather/"
        );
        // macOS keeps the slug in the host, out of the path's reach.
        assert_eq!(
            PluginAddress::parse(
                &url("cmplugin://weather/ui/../../other/ui/x.js"),
                Form::Scheme
            ),
            None
        );
    }

    #[test]
    fn writes_urls_the_parser_reads_back() {
        let page = address("weather", "ui/pages/Settings.HTML");
        for form in [Form::Scheme, Form::Localhost] {
            let written = url(&page.url(form, Some("00ff")));
            assert_eq!(PluginAddress::parse(&written, form), Some(page.clone()));
        }
        assert_eq!(
            page.url(Form::Scheme, None),
            "cmplugin://weather/ui/pages/Settings.HTML"
        );
        assert_eq!(
            page.url(Form::Localhost, Some("ab")),
            "http://cmplugin.localhost/weather/ui/pages/Settings.HTML?cm-frame=ab"
        );
    }

    #[test]
    fn takes_the_slugs_of_plugins_loaded_from_folders() {
        let page = address("dev--weather", "ui/index.html");
        for form in [Form::Scheme, Form::Localhost] {
            let written = url(&page.url(form, None));
            assert_eq!(PluginAddress::parse(&written, form), Some(page.clone()));
        }
        assert_eq!(
            page.url(Form::Scheme, None),
            "cmplugin://dev--weather/ui/index.html"
        );
        for slug in [
            "dev--",
            "dev---weather",
            "dev--dev--weather",
            "dev--we",
            "dev-weather-",
        ] {
            assert!(!is_slug(slug), "{slug}");
        }
        assert!(is_slug("dev-weather"));
    }

    #[test]
    fn knows_every_url_of_the_plugin_origin() {
        for text in [
            "cmplugin://weather/ui/index.html",
            "CMPLUGIN://weather/",
            "cmplugin://anything/at/all",
            "http://cmplugin.localhost/weather/ui/index.html",
            "https://cmplugin.localhost/",
            "http://CMPLUGIN.localhost:81/x",
        ] {
            assert!(is_plugin_url(&url(text)), "{text}");
        }
        for text in [
            "tauri://localhost/",
            "http://tauri.localhost/",
            "http://cmplugin.localhost.evil.example/",
            "https://example.com/cmplugin.localhost",
            "about:blank",
        ] {
            assert!(!is_plugin_url(&url(text)), "{text}");
        }
    }

    #[test]
    fn entries_are_html_files_of_the_pages() {
        assert!(is_entry("ui/index.html"));
        assert!(is_entry("ui/panel/Index.HTML"));
        for path in ["ui/index.htm", "ui/app.js", "index.html", "ui/.html", "ui/"] {
            assert!(!is_entry(path), "{path}");
        }
    }

    #[test]
    fn reads_only_a_whole_ticket_query() {
        let token = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            ticket(&url(&format!(
                "cmplugin://weather/ui/a.html?cm-frame={token}"
            ))),
            Some(token)
        );
        for query in [
            "",
            "?cm-frame=",
            "?cm-frame=short",
            &format!("?cm-frame={token}&x=1"),
            &format!("?x=1&cm-frame={token}"),
            &format!("?cm-frame={}", token.to_uppercase()),
        ] {
            assert_eq!(
                ticket(&url(&format!("cmplugin://weather/ui/a.html{query}"))),
                None,
                "{query}"
            );
        }
    }
}
