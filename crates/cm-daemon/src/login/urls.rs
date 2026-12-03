//! Which addresses the sign-in flow accepts, and the link it hands on: Claude Code's own link
//! for signing in on another device.

use std::borrow::Cow;
use std::net::Ipv4Addr;

use url::{Host, Url, form_urlencoded};

/// Sign-in pages live on these sites or their subdomains.
const SIGN_IN_SITES: &[&str] = &["claude.ai", "claude.com", "anthropic.com"];
pub(crate) const MAX_PAGE_LEN: usize = 4 * 1024;
/// Where Claude Code's manual sign-in sends the browser: a page that shows the code to paste
/// into Claude Code.
pub(crate) const MANUAL_REDIRECT: &str = "https://platform.claude.com/oauth/code/callback";

/// An `https` page on a sign-in site, at most 4 KiB, without credentials or an unusual port.
pub(crate) fn is_sign_in_page(url: &Url) -> bool {
    url.as_str().len() <= MAX_PAGE_LEN
        && url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(url.host(), Some(Host::Domain(host)) if is_sign_in_site(host))
}

/// The page `claude auth login` asks for (`…/oauth/authorize`), naming `email` as the account it
/// is for when one is given, and no other.
pub(crate) fn is_authorization(url: &Url, email: Option<&str>) -> bool {
    let is_page = is_sign_in_page(url)
        && url.path().ends_with("/oauth/authorize")
        && url
            .path_segments()
            .is_some_and(|segments| segments.count() <= 3);
    let mut hints = url
        .query_pairs()
        .filter(|(name, _)| name == "login_hint")
        .map(|(_, value)| value.into_owned());
    let hint = hints.next();
    is_page
        && hints.next().is_none()
        && email.is_none_or(|email| {
            hint.is_some_and(|hint| hint.to_lowercase() == email.trim().to_lowercase())
        })
}

fn is_sign_in_site(host: &str) -> bool {
    SIGN_IN_SITES.iter().any(|site| {
        host == *site
            || host
                .strip_suffix(site)
                .is_some_and(|prefix| prefix.ends_with('.') && prefix.len() > 1)
    })
}

/// The page with every `redirect_uri` that points at Claude Code's listener inside Linux
/// replaced by [`MANUAL_REDIRECT`]; that is the link Claude Code prints for signing in
/// elsewhere. The other parameters stay exactly as they were, in their places.
pub(crate) fn with_manual_redirect(url: &Url) -> Url {
    let Some(query) = url.query() else {
        return url.clone();
    };
    let mut is_changed = false;
    let pairs: Vec<Cow<'_, str>> = query
        .split('&')
        .map(|pair| match manual_pair(pair) {
            Some(replaced) => {
                is_changed = true;
                Cow::Owned(replaced)
            }
            None => Cow::Borrowed(pair),
        })
        .collect();
    let mut page = url.clone();
    if is_changed {
        page.set_query(Some(&pairs.join("&")));
    }
    page
}

/// Whether the page `url` sends the browser back to Claude Code's listener inside Linux, where
/// a sign-in finishes without anyone pasting a code.
pub(crate) fn has_listener_redirect(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.query_pairs()
            .any(|(name, value)| name == "redirect_uri" && is_listener(&value))
    })
}

/// Whether the page `url` shows a code to paste into Claude Code ([`MANUAL_REDIRECT`]).
pub(crate) fn is_manual_sign_in(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.query_pairs()
            .any(|(name, value)| name == "redirect_uri" && value == MANUAL_REDIRECT)
    })
}

/// `pair` with its value replaced, if it is a `redirect_uri` to the listener.
fn manual_pair(pair: &str) -> Option<String> {
    let (key, _) = pair.split_once('=')?;
    let (name, value) = form_urlencoded::parse(pair.as_bytes()).next()?;
    (name == "redirect_uri" && is_listener(&value)).then(|| {
        let value: String = form_urlencoded::byte_serialize(MANUAL_REDIRECT.as_bytes()).collect();
        format!("{key}={value}")
    })
}

/// `http://localhost:<port>/…` or `http://127.0.0.1:<port>/…`, where Claude Code waits for
/// the redirect.
fn is_listener(text: &str) -> bool {
    let Ok(url) = Url::parse(text) else {
        return false;
    };
    let is_loopback = match url.host() {
        Some(Host::Domain(host)) => host == "localhost",
        Some(Host::Ipv4(address)) => address == Ipv4Addr::LOCALHOST,
        _ => false,
    };
    url.scheme() == "http"
        && is_loopback
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_some_and(|port| port != 0)
}

/// The host and path of a URL for logs: never its query, which carries codes and state.
pub(crate) fn redacted(url: &Url) -> String {
    format!("{}{}", url.host_str().unwrap_or(""), url.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> bool {
        is_sign_in_page(&Url::parse(text).unwrap())
    }

    fn manual(text: &str) -> String {
        with_manual_redirect(&Url::parse(text).unwrap()).into()
    }

    fn redirect_of(text: &str) -> Option<String> {
        Url::parse(text)
            .unwrap()
            .query_pairs()
            .find(|(name, _)| name == "redirect_uri")
            .map(|(_, value)| value.into_owned())
    }

    #[test]
    fn only_https_pages_on_the_sign_in_sites_open() {
        for text in [
            "https://claude.ai/oauth/authorize?code=true&state=x",
            "https://claude.com/cai/oauth/authorize?client_id=y",
            "https://console.anthropic.com/oauth/authorize",
            "https://CLAUDE.AI/login",
            "https://claude.ai:443/login",
        ] {
            assert!(page(text), "{text}");
        }
        for text in [
            "http://claude.ai/oauth",
            "https://claude.ai.evil.com/oauth",
            "https://evilclaude.ai/oauth",
            "https://notanthropic.com/",
            "https://.claude.ai/",
            "https://claude.ai:8443/oauth",
            "https://user:pw@claude.ai/oauth",
            "https://203.0.113.7/oauth",
            "https://[2001:db8::1]/oauth",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(!page(text), "{text}");
        }
        let long = format!("https://claude.ai/?{}", "a".repeat(MAX_PAGE_LEN));
        assert!(!page(&long));
    }

    #[test]
    fn a_sign_in_for_an_account_opens_its_authorization_page_alone() {
        let is =
            |text: &str, email: Option<&str>| is_authorization(&Url::parse(text).unwrap(), email);
        let page = "https://claude.com/cai/oauth/authorize?code=true&state=s\
            &login_hint=desk%2Bx%40example.com";
        assert!(is(page, Some("Desk+x@example.com")));
        assert!(is(page, None));
        assert!(!is(page, Some("other@example.com")));
        assert!(is("https://claude.ai/oauth/authorize?state=s", None));
        assert!(!is(
            "https://claude.ai/oauth/authorize?state=s",
            Some("desk@example.com")
        ));
        assert!(!is(
            "https://claude.ai/oauth/authorize?login_hint=a%40b.c&login_hint=d%40e.f",
            Some("a@b.c")
        ));
        assert!(!is(
            "https://claude.ai/settings?login_hint=a%40b.c",
            Some("a@b.c")
        ));
        assert!(!is("https://example.com/oauth/authorize", None));
        assert!(!is("https://claude.ai/a/b/c/oauth/authorize", None));
    }

    #[test]
    fn the_listener_on_localhost_becomes_the_manual_redirect() {
        // As Claude Code builds it, with `URLSearchParams`.
        let local = "https://claude.com/cai/oauth/authorize?code=true\
            &client_id=9d1c250a-e61b-44d9-88ed-5944d1962f5e&response_type=code\
            &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback\
            &scope=org%3Acreate_api_key+user%3Aprofile+user%3Ainference\
            &code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM\
            &code_challenge_method=S256&state=x_Y-z";
        let expected = "https://claude.com/cai/oauth/authorize?code=true\
            &client_id=9d1c250a-e61b-44d9-88ed-5944d1962f5e&response_type=code\
            &redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback\
            &scope=org%3Acreate_api_key+user%3Aprofile+user%3Ainference\
            &code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM\
            &code_challenge_method=S256&state=x_Y-z";
        assert_eq!(manual(local), expected);
        assert_eq!(redirect_of(expected).as_deref(), Some(MANUAL_REDIRECT));
        assert!(page(expected));

        let numeric = "https://claude.ai/oauth/authorize?state=s\
            &redirect_uri=http%3A%2F%2F127.0.0.1%3A8080%2Fcallback%3Fx%3D1";
        assert_eq!(
            manual(numeric),
            "https://claude.ai/oauth/authorize?state=s\
                &redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback"
        );
    }

    #[test]
    fn any_spelling_of_the_listener_is_replaced_and_encoded_once() {
        for text in [
            "https://claude.ai/oauth/authorize?redirect_uri=http://localhost:54545/callback&state=s",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A//LOCALHOST:54545/&state=s",
            "https://claude.ai/oauth/authorize?redirect%5Furi=http%3A%2F%2Flocalhost%3A1%2F&state=s",
        ] {
            let rewritten = manual(text);
            assert_eq!(
                redirect_of(&rewritten).as_deref(),
                Some(MANUAL_REDIRECT),
                "{text}"
            );
            assert!(
                rewritten.ends_with("%2Foauth%2Fcode%2Fcallback&state=s"),
                "{rewritten}"
            );
        }
    }

    #[test]
    fn other_links_stay_as_they_are() {
        for text in [
            "https://claude.ai/login",
            "https://claude.ai/oauth/authorize?code=true&state=s",
            "https://claude.ai/oauth/authorize?redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback",
            "https://claude.ai/oauth/authorize?redirect_uri=https%3A%2F%2Flocalhost%3A54545%2Fcallback",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Fexample.com%3A54545%2Fcallback",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2F%5B%3A%3A1%5D%3A54545%2F",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2F10.98.0.2%3A54545%2F",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%2Fcallback",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Fu%3Ap%40localhost%3A1%2F",
            "https://claude.ai/oauth/authorize?redirect_uri=not+a+url",
            "https://claude.ai/oauth/authorize?redirect_uri",
            "https://claude.ai/oauth/authorize?xredirect_uri=http%3A%2F%2Flocalhost%3A1%2F",
            "https://claude.ai/oauth/authorize?next=http%3A%2F%2Flocalhost%3A1%2F&a=%20b+c&&d",
        ] {
            assert_eq!(manual(text), text);
        }
    }

    #[test]
    fn a_page_that_returns_to_the_listener_is_told_apart() {
        let local = "https://claude.ai/oauth/authorize?state=s\
            &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback";
        assert!(has_listener_redirect(local));
        assert!(!has_listener_redirect(&manual(local)));
        assert!(!has_listener_redirect(
            "https://claude.ai/oauth/authorize?state=s"
        ));
        assert!(!has_listener_redirect("not a page"));
    }

    #[test]
    fn logs_never_see_the_query() {
        let url = Url::parse("https://claude.ai/oauth/authorize?code=secret&state=s").unwrap();
        assert_eq!(redacted(&url), "claude.ai/oauth/authorize");
    }
}
