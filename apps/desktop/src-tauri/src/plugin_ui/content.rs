//! How a plugin file is served: its type from its extension alone, and the headers that keep a
//! page inside its frame, reaching nothing but its own plugin's files (`docs/desktop.md`, 插件畫面).

use tauri::http::header::{
    ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE,
};
use tauri::http::{HeaderName, HeaderValue, Response, StatusCode};

/// Read as the `X-*` and policy headers browsers know them by.
const NOSNIFF: HeaderName = HeaderName::from_static("x-content-type-options");
const REFERRER_POLICY: HeaderName = HeaderName::from_static("referrer-policy");
const DNS_PREFETCH: HeaderName = HeaderName::from_static("x-dns-prefetch-control");
const PERMISSIONS_POLICY: HeaderName = HeaderName::from_static("permissions-policy");

/// What no plugin page may use, whatever its frame would delegate.
const PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), display-capture=(), \
fullscreen=(), payment=(), usb=(), serial=(), hid=(), bluetooth=(), midi=(), clipboard-read=(), \
clipboard-write=(), screen-wake-lock=(), web-share=(), publickey-credentials-get=()";

const OCTET_STREAM: &str = "application/octet-stream";

/// The origin a sandboxed frame's requests carry: opaque. Module scripts and fonts are fetched
/// with CORS, so without it a page couldn't load its own; no other page has this origin, and
/// `connect-src 'none'` still keeps `fetch` from reading anything.
const OPAQUE_ORIGIN: &str = "null";

/// The type of a file by its extension; anything unlisted is opaque bytes, which `nosniff`
/// keeps from running as a script or showing as a page.
pub(super) fn content_type(path: &str) -> &'static str {
    let Some((_, extension)) = path.rsplit_once('.') else {
        return OCTET_STREAM;
    };
    match extension.to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => OCTET_STREAM,
    }
}

/// The page's policy. `source` is its own plugin's files; a page may run scripts, while any
/// other file shown as a document (an SVG opened on its own) may not.
pub(super) fn policy(source: &str, is_page: bool) -> String {
    let sandbox = if is_page {
        "sandbox allow-scripts"
    } else {
        "sandbox"
    };
    format!(
        "default-src 'none'; script-src {source}; style-src {source} 'unsafe-inline'; \
         img-src {source} data: blob:; font-src {source}; media-src {source}; \
         connect-src 'none'; frame-src 'none'; child-src 'none'; object-src 'none'; \
         worker-src 'none'; manifest-src 'none'; base-uri 'none'; form-action 'none'; {sandbox}"
    )
}

/// A file of `path`, of plugin files `source`.
pub(super) fn file(path: &str, source: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    let content_type = content_type(path);
    let is_page = content_type.starts_with("text/html");
    let mut response = guarded(StatusCode::OK, content_type, &policy(source, is_page), body);
    response.headers_mut().insert(
        ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static(OPAQUE_ORIGIN),
    );
    response
}

/// Nothing to show: no file, a refused address, or no daemon to ask.
pub(super) fn refusal(status: StatusCode) -> Response<Vec<u8>> {
    guarded(
        status,
        "text/plain; charset=utf-8",
        "default-src 'none'; sandbox",
        Vec::new(),
    )
}

fn guarded(
    status: StatusCode,
    content_type: &str,
    policy: &str,
    body: Vec<u8>,
) -> Response<Vec<u8>> {
    let built = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, content_type)
        .header(NOSNIFF, "nosniff")
        .header(CACHE_CONTROL, "no-store")
        .header(REFERRER_POLICY, "no-referrer")
        .header(DNS_PREFETCH, "off")
        .header(PERMISSIONS_POLICY, PERMISSIONS)
        .header(CONTENT_SECURITY_POLICY, policy)
        .body(body);
    // Every value above is plain ASCII, so building cannot fail.
    built.unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header<'a>(response: &'a Response<Vec<u8>>, name: &str) -> &'a str {
        response.headers()[name].to_str().unwrap()
    }

    fn directives(policy: &str) -> Vec<(&str, Vec<&str>)> {
        policy
            .split(';')
            .map(|directive| {
                let mut words = directive.split_whitespace();
                (words.next().unwrap(), words.collect())
            })
            .collect()
    }

    fn directive<'a>(policy: &'a str, name: &str) -> Vec<&'a str> {
        directives(policy)
            .into_iter()
            .find(|(directive, _)| *directive == name)
            .map(|(_, sources)| sources)
            .unwrap_or_else(|| panic!("no {name} in {policy}"))
    }

    #[test]
    fn types_come_from_the_extension_alone() {
        assert_eq!(content_type("ui/index.html"), "text/html; charset=utf-8");
        assert_eq!(content_type("ui/INDEX.HTM"), "text/html; charset=utf-8");
        assert_eq!(content_type("ui/app.mjs"), "text/javascript; charset=utf-8");
        assert_eq!(content_type("ui/icon.svg"), "image/svg+xml");
        assert_eq!(content_type("ui/font.woff2"), "font/woff2");
        for opaque in [
            "ui/run.exe",
            "ui/page.xhtml",
            "ui/data.xml",
            "ui/noext",
            "ui/app.wasm",
        ] {
            assert_eq!(content_type(opaque), OCTET_STREAM, "{opaque}");
        }
    }

    #[test]
    fn a_page_reaches_its_own_files_and_nothing_else() {
        let policy = policy("cmplugin://weather", true);
        assert_eq!(directive(&policy, "default-src"), ["'none'"]);
        assert_eq!(directive(&policy, "script-src"), ["cmplugin://weather"]);
        assert_eq!(
            directive(&policy, "style-src"),
            ["cmplugin://weather", "'unsafe-inline'"]
        );
        assert_eq!(
            directive(&policy, "img-src"),
            ["cmplugin://weather", "data:", "blob:"]
        );
        assert_eq!(directive(&policy, "font-src"), ["cmplugin://weather"]);
        assert_eq!(directive(&policy, "media-src"), ["cmplugin://weather"]);
        for closed in [
            "connect-src",
            "frame-src",
            "child-src",
            "object-src",
            "worker-src",
            "manifest-src",
            "base-uri",
            "form-action",
        ] {
            assert_eq!(directive(&policy, closed), ["'none'"], "{closed}");
        }
        assert_eq!(directive(&policy, "sandbox"), ["allow-scripts"]);
        // No inline script, no eval, nothing from anywhere else.
        assert!(!policy.contains("'unsafe-eval'") && !policy.contains("*"));
        assert_eq!(policy.matches("'unsafe-inline'").count(), 1);
    }

    #[test]
    fn other_files_shown_as_documents_run_no_script() {
        let policy = policy("cmplugin://weather", false);
        assert_eq!(directive(&policy, "sandbox"), Vec::<&str>::new());
    }

    #[test]
    fn every_response_carries_the_guarding_headers() {
        let page = file(
            "ui/index.html",
            "cmplugin://weather",
            b"<!doctype html>".to_vec(),
        );
        let refused = refusal(StatusCode::NOT_FOUND);
        for response in [&page, &refused] {
            assert_eq!(header(response, "x-content-type-options"), "nosniff");
            assert_eq!(header(response, "cache-control"), "no-store");
            assert_eq!(header(response, "referrer-policy"), "no-referrer");
            assert_eq!(header(response, "x-dns-prefetch-control"), "off");
            let permissions = header(response, "permissions-policy");
            for feature in ["camera", "microphone", "geolocation", "clipboard-read"] {
                assert!(permissions.contains(&format!("{feature}=()")), "{feature}");
            }
        }
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(header(&page, "content-type"), "text/html; charset=utf-8");
        assert!(header(&page, "content-security-policy").ends_with("sandbox allow-scripts"));
        assert_eq!(refused.status(), StatusCode::NOT_FOUND);
        assert!(refused.body().is_empty());
        assert_eq!(
            header(&refused, "content-security-policy"),
            "default-src 'none'; sandbox"
        );
    }

    #[test]
    fn module_scripts_and_fonts_load_in_the_opaque_frame() {
        // A sandboxed frame's origin is opaque: it fetches both with CORS, as `null`.
        for path in [
            "ui/index.html",
            "ui/assets/index-4f2a.js",
            "ui/app.mjs",
            "ui/fonts/inter.woff2",
            "ui/fonts/serif.ttf",
            "ui/style.css",
        ] {
            let response = file(path, "cmplugin://weather", b"x".to_vec());
            assert_eq!(
                header(&response, "access-control-allow-origin"),
                "null",
                "{path}"
            );
            assert!(
                response
                    .headers()
                    .get("access-control-allow-credentials")
                    .is_none()
            );
        }
        for source in ["cmplugin://weather", "http://cmplugin.localhost/weather/"] {
            let page = policy(source, true);
            assert_eq!(directive(&page, "script-src"), [source]);
            assert_eq!(directive(&page, "font-src"), [source]);
        }
    }

    #[test]
    fn fetch_still_reads_no_file() {
        let page = file(
            "ui/index.html",
            "cmplugin://weather",
            b"<!doctype html>".to_vec(),
        );
        // CORS would let the opaque origin read the answer; the policy never sends the request.
        assert_eq!(
            directive(header(&page, "content-security-policy"), "connect-src"),
            ["'none'"]
        );
        // Only the opaque origin: never every origin, so no page of the app's own reads a file.
        assert_ne!(header(&page, "access-control-allow-origin"), "*");
        for name in [
            "access-control-allow-methods",
            "access-control-allow-headers",
            "access-control-expose-headers",
        ] {
            assert!(page.headers().get(name).is_none(), "{name}");
        }
        let refused = refusal(StatusCode::NOT_FOUND);
        assert!(
            refused
                .headers()
                .get("access-control-allow-origin")
                .is_none()
        );
    }
}
