//! What Linux asks this computer to open or show: web links, and files or folders given as a
//! path or a `file://` link; size-limited and rate-limited. Also the files this computer asks
//! Google Chrome to open.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use std::path::PathBuf;

use cm_desktop_wire::{MAX_PATH_BYTES, MAX_URL_BYTES, is_file_link};
use url::Url;

use crate::transfers;

pub(crate) const RATE_WINDOW: Duration = Duration::from_secs(10);
pub(crate) const RATE_LIMIT: usize = 5;
/// Items one call to the file manager may name; Electron and the portal name one.
pub(crate) const MAX_ITEMS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rejection {
    TooLong,
    NotAUrl,
    NotWeb,
    NotShared,
    TooOften,
    TooMany,
}

/// What a request to open names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    Web(Url),
    /// A local path, `file://` decoded; still to be checked against the shared folders.
    Path(PathBuf),
}

impl Rejection {
    pub fn reason(self) -> &'static str {
        match self {
            Self::TooLong => "too long",
            Self::NotAUrl => "not a link",
            Self::NotWeb => "not an http or https link, a file or a folder",
            Self::NotShared => "not a file or folder in a shared folder",
            Self::TooOften => "too many links at once",
            Self::TooMany => "too many items in one call",
        }
    }
}

/// An http or https link, normalised by the URL parser.
pub(crate) fn check(text: &str) -> Result<Url, Rejection> {
    let text = text.trim();
    if text.len() > MAX_URL_BYTES {
        return Err(Rejection::TooLong);
    }
    let url = Url::parse(text).map_err(|_| Rejection::NotAUrl)?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(Rejection::NotWeb);
    }
    if url.as_str().len() > MAX_URL_BYTES {
        return Err(Rejection::TooLong);
    }
    Ok(url)
}

/// A web link, an absolute path, or a `file://` link (percent-decoded) for a local path.
pub(crate) fn classify(text: &str) -> Result<Target, Rejection> {
    let text = text.trim();
    if text.starts_with('/') {
        if text.len() > MAX_PATH_BYTES {
            return Err(Rejection::TooLong);
        }
        return Ok(Target::Path(PathBuf::from(text)));
    }
    let is_file = text
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file://"));
    if !is_file {
        return check(text).map(Target::Web);
    }
    file_path(text).map(Target::Path)
}

/// The local path a `file://` link names, percent-decoded. Nothing else: no plain paths, no
/// other hosts, and no query or fragment (Electron and GLib escape `?` and `#` in paths).
pub(crate) fn file_path(text: &str) -> Result<PathBuf, Rejection> {
    if text.len() > MAX_URL_BYTES {
        return Err(Rejection::TooLong);
    }
    let url = Url::parse(text).map_err(|_| Rejection::NotAUrl)?;
    if url.scheme() != "file" || url.query().is_some() || url.fragment().is_some() {
        return Err(Rejection::NotAUrl);
    }
    let is_local = url
        .host_str()
        .is_none_or(|host| host.is_empty() || host == "localhost");
    if !is_local {
        return Err(Rejection::NotShared);
    }
    url.to_file_path().map_err(|()| Rejection::NotAUrl)
}

/// The page of a file this computer wants opened, checked here again: a regular file that,
/// links resolved, lies in a shared folder (`mounts`). The page is made from its real path.
pub(crate) fn file_page(text: &str, mounts: &[PathBuf]) -> Result<String, Rejection> {
    if !is_file_link(text) {
        return Err(Rejection::NotAUrl);
    }
    let real = file_path(text)?
        .to_str()
        .and_then(|path| transfers::shared_path(path, mounts))
        .filter(|real| real.is_file())
        .ok_or(Rejection::NotShared)?;
    Url::from_file_path(real)
        .map(String::from)
        .map_err(|()| Rejection::NotShared)
}

/// The paths a file manager call names, all `file://` links: a call naming too many is
/// refused whole; each link is checked on its own.
pub(crate) fn file_paths(uris: &[String]) -> Result<Vec<Result<PathBuf, Rejection>>, Rejection> {
    if uris.len() > MAX_ITEMS {
        return Err(Rejection::TooMany);
    }
    Ok(uris.iter().map(|uri| file_path(uri)).collect())
}

/// What may be logged of a link: its scheme and host (paths can name the person's things).
pub(crate) fn redact(url: &Url) -> String {
    format!("{}://{}", url.scheme(), url.host_str().unwrap_or(""))
}

#[derive(Debug)]
pub(crate) struct RateLimit {
    window: Duration,
    limit: usize,
    recent: VecDeque<Instant>,
}

impl RateLimit {
    pub fn new(window: Duration, limit: usize) -> Self {
        Self {
            window,
            limit,
            recent: VecDeque::new(),
        }
    }

    pub fn allow(&mut self, now: Instant) -> bool {
        while self
            .recent
            .front()
            .is_some_and(|earlier| now.saturating_duration_since(*earlier) >= self.window)
        {
            self.recent.pop_front();
        }
        if self.recent.len() >= self.limit {
            return false;
        }
        self.recent.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_web_links() {
        assert_eq!(
            check(" https://claude.ai/login?x=1 ").map(|url| url.to_string()),
            Ok("https://claude.ai/login?x=1".to_owned())
        );
        assert!(check("http://example.com").is_ok());
    }

    #[test]
    fn refuses_other_schemes_and_junk() {
        assert_eq!(check("file:///etc/passwd"), Err(Rejection::NotWeb));
        assert_eq!(check("javascript:alert(1)"), Err(Rejection::NotWeb));
        assert_eq!(check("claude://login"), Err(Rejection::NotWeb));
        assert_eq!(check("not a link"), Err(Rejection::NotAUrl));
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_BYTES));
        assert_eq!(check(&long), Err(Rejection::TooLong));
    }

    #[test]
    fn tells_links_from_paths() {
        assert!(matches!(classify("https://claude.ai/"), Ok(Target::Web(_))));
        assert_eq!(
            classify("/Users/me/a b.txt"),
            Ok(Target::Path("/Users/me/a b.txt".into()))
        );
        assert_eq!(
            classify("file:///Users/me/%E5%B0%88%E6%A1%88/a%20b.txt"),
            Ok(Target::Path("/Users/me/專案/a b.txt".into()))
        );
        assert_eq!(
            classify("file://localhost/tmp/x"),
            Ok(Target::Path("/tmp/x".into()))
        );
        assert_eq!(classify("file://server/share/x"), Err(Rejection::NotShared));
        assert_eq!(classify("relative/path"), Err(Rejection::NotAUrl));
        assert_eq!(classify("ftp://example.com/x"), Err(Rejection::NotWeb));
    }

    #[test]
    fn takes_only_local_file_links_for_the_file_manager() {
        assert_eq!(
            file_path("file:///Users/me/%E5%A0%B1%E5%91%8A%201.xlsx"),
            Ok("/Users/me/報告 1.xlsx".into())
        );
        assert_eq!(
            file_path("file:///Users/me/100%25%20%3F%23.txt"),
            Ok("/Users/me/100% ?#.txt".into()),
            "escaped specials, as Electron and GLib send them"
        );
        assert_eq!(file_path("FILE://localhost/tmp/x"), Ok("/tmp/x".into()));
        assert_eq!(file_path("/Users/me/a.txt"), Err(Rejection::NotAUrl));
        assert_eq!(file_path("https://example.com/a"), Err(Rejection::NotAUrl));
        assert_eq!(file_path("file:///tmp/a?b"), Err(Rejection::NotAUrl));
        assert_eq!(file_path("file:///tmp/a#b"), Err(Rejection::NotAUrl));
        assert_eq!(
            file_path("file://server/share/x"),
            Err(Rejection::NotShared)
        );
        assert_eq!(file_path("not a link"), Err(Rejection::NotAUrl));
        let long = format!("file:///{}", "a".repeat(MAX_URL_BYTES));
        assert_eq!(file_path(&long), Err(Rejection::TooLong));
    }

    #[test]
    fn opens_only_regular_files_of_a_shared_folder_in_google_chrome() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let share = root.join("share");
        std::fs::create_dir_all(share.join("docs")).unwrap();
        std::fs::write(share.join("報告 100% #1.html"), b"x").unwrap();
        std::fs::write(root.join("secret.html"), b"x").unwrap();
        std::os::unix::fs::symlink(root.join("secret.html"), share.join("out.html")).unwrap();
        std::os::unix::fs::symlink(share.join("報告 100% #1.html"), share.join("in.html")).unwrap();
        let mounts = [share.clone()];
        let page = |name: &str| format!("file://{}/{name}", share.display());
        let report = page("%E5%A0%B1%E5%91%8A%20100%25%20%231.html");
        assert_eq!(file_page(&report, &mounts), Ok(report.clone()));
        assert_eq!(
            file_page(&page("in.html"), &mounts),
            Ok(report.clone()),
            "the real path, not the link's"
        );
        for (refused, why) in [
            (page("out.html"), "a link that leads out"),
            (format!("file://{}/secret.html", root.display()), "outside"),
            (page("gone.html"), "missing"),
            (page("docs"), "a folder"),
        ] {
            assert_eq!(
                file_page(&refused, &mounts),
                Err(Rejection::NotShared),
                "{why}"
            );
        }
        for (refused, why) in [
            (page("../secret.html"), "dots"),
            (page("%2e%2e/secret.html"), "escaped dots"),
            (report.replace("file://", "file://server"), "a host"),
            (report.replace("file://", "file://localhost"), "this host"),
            (format!("{report}?x"), "a query"),
            ("https://example.com/a.html".to_owned(), "a web link"),
        ] {
            assert_eq!(
                file_page(&refused, &mounts),
                Err(Rejection::NotAUrl),
                "{why}"
            );
        }
        assert_eq!(file_page(&report, &[]), Err(Rejection::NotShared));
    }

    #[test]
    fn refuses_a_file_manager_call_naming_too_many_items() {
        let uris: Vec<String> = (0..MAX_ITEMS).map(|i| format!("file:///tmp/{i}")).collect();
        let paths = file_paths(&uris).unwrap();
        assert_eq!(paths.len(), MAX_ITEMS);
        assert_eq!(paths[3], Ok("/tmp/3".into()));
        let mixed = file_paths(&["file:///tmp/a".to_owned(), "/tmp/b".to_owned()]).unwrap();
        assert_eq!(mixed, [Ok("/tmp/a".into()), Err(Rejection::NotAUrl)]);
        let too_many: Vec<String> = (0..=MAX_ITEMS)
            .map(|i| format!("file:///tmp/{i}"))
            .collect();
        assert_eq!(file_paths(&too_many), Err(Rejection::TooMany));
        assert_eq!(file_paths(&[]), Ok(Vec::new()));
    }

    #[test]
    fn redacts_query_and_credentials() {
        let url = check("https://user:secret@claude.ai/oauth?code=abc#frag").unwrap();
        assert_eq!(redact(&url), "https://claude.ai");
    }

    #[test]
    fn limits_the_rate() {
        let mut limit = RateLimit::new(Duration::from_secs(10), 2);
        let start = Instant::now();
        assert!(limit.allow(start));
        assert!(limit.allow(start + Duration::from_secs(1)));
        assert!(!limit.allow(start + Duration::from_secs(2)));
        assert!(limit.allow(start + Duration::from_secs(10)));
    }
}
