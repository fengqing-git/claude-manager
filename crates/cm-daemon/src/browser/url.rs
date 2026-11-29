use cm_proto::ApiError;
use url::Url;

/// The page a browser opened without a requested page starts on.
pub(super) fn blank() -> Url {
    Url::parse("about:blank").expect("the constant about:blank URL is valid")
}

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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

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
