use cm_proto::ApiError;
use url::Url;

pub(crate) fn validate(value: &str) -> Result<Url, ApiError> {
    if value.is_empty() || value.len() > 8192 || value.bytes().any(|byte| byte <= 32 || byte == 127)
    {
        return Err(ApiError::invalid_request("invalid browser URL"));
    }
    let url = Url::parse(value).map_err(|_| ApiError::invalid_request("invalid browser URL"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(ApiError::invalid_request(
            "browser URL must use HTTP(S) without credentials",
        ));
    }
    Ok(url)
}

/// Whether `link` is how the official page returns to Claude Desktop once somebody signed in with
/// a Claude account: Google's sign-in, a link in an email, or an organization's. Told by where it
/// goes alone: what follows is a code for one use, which nobody here looks at.
pub(super) fn is_sign_in_return(link: &str) -> bool {
    let end = link.find(['?', '#']).unwrap_or(link.len());
    let Some((scheme, place)) = link[..end].split_once("://") else {
        return false;
    };
    let (host, path) = place.split_once('/').unwrap_or((place, ""));
    let host = host.to_ascii_lowercase();
    scheme.eq_ignore_ascii_case("claude")
        && matches!(
            (host.as_str(), path.trim_end_matches('/')),
            ("login", "google-auth") | ("claude.ai", "magic-link" | "sso-callback")
        )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_return_from_the_sign_in_page_is_told_by_where_it_goes() {
        for link in [
            "claude://login/google-auth?code=one",
            "claude://claude.ai/magic-link#one-time",
            "claude://claude.ai/sso-callback?code=one&state=two",
            "Claude://Claude.AI/sso-callback/?code=one",
        ] {
            assert!(is_sign_in_return(link), "{link}");
        }
        for link in [
            "claude://login",
            "claude://login/callback?code=one",
            "claude://claude.ai/new",
            // Connecting a tool, not an account.
            "claude://claude.ai/mcp-auth-callback?code=one",
            "claude://resume?session=0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b",
            "claude://code/new?next=claude://login/google-auth",
            "claude://claude.ai.example.com/magic-link",
            "https://claude.ai/magic-link#one-time",
        ] {
            assert!(!is_sign_in_return(link), "{link}");
        }
    }

    #[test]
    fn opens_only_web_pages() {
        assert!(validate("https://claude.ai/oauth?state=secret").is_ok());
        assert!(validate("about:blank").is_err());
        for value in [
            "",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,test",
            "https://user:password@claude.ai",
            "https://claude.ai\n--no-sandbox",
            "chrome://flags",
        ] {
            assert!(validate(value).is_err());
        }
    }
}
