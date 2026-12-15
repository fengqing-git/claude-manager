//! The keys the store's packages are checked with: only the store's own, never the server's.
//! A build made without a server trusts the development store key; a build made for a server
//! trusts the keys it was built with (`CM_BUILD_STORE_KEYS`) and nothing else, so without them
//! no package installs, and with the development key among them it doesn't build at all unless
//! its server is this computer. Programs outside the installed app may add keys from a file
//! (`CM_STORE_KEYS`).

use std::path::Path;

use cm_platform::{EnvOverride, env_override};

use crate::auth::{SigningKeys, read_key_file};

/// The development store's key id and public key; its private key signs packages for servers
/// on developers' computers.
const DEVELOPMENT_KEY_ID: &str = "527b17b6848f5093";
const DEVELOPMENT_KEY: &str = "h8fwbtx0FVDPEa6sCgo9sX8k6vj4NnCGScsV5qjAm4g";
const BUILD_SERVER_URL: Option<&str> = option_env!("CM_BUILD_SERVER_URL");
const BUILD_KEYS: Option<&str> = option_env!("CM_BUILD_STORE_KEYS");

const _: () = assert!(
    !trusts_development_key(BUILD_SERVER_URL, BUILD_KEYS),
    "CM_BUILD_STORE_KEYS holds the development store key in a build for a server: \
     build it with the store's own keys"
);

/// The store keys of this program.
pub(crate) fn store_keys() -> SigningKeys {
    let mut keys = built_in(BUILD_SERVER_URL, BUILD_KEYS);
    if let Some(path) = env_override(EnvOverride::StoreKeys).filter(|path| !path.is_empty()) {
        match read_key_file(Path::new(&path)) {
            Ok(extra) => keys.extend(extra),
            Err(error) => tracing::warn!(%error, "the store keys of CM_STORE_KEYS can't be read"),
        }
    }
    keys
}

fn built_in(server: Option<&str>, list: Option<&str>) -> SigningKeys {
    match (server, list) {
        (_, Some(list)) => SigningKeys::parse(list).unwrap_or_else(|error| {
            tracing::error!(%error, "this build's store keys are not valid; no package installs");
            SigningKeys::default()
        }),
        (None, None) => SigningKeys::parse(&format!("{DEVELOPMENT_KEY_ID} {DEVELOPMENT_KEY}"))
            .unwrap_or_default(),
        (Some(_), None) => SigningKeys::default(),
    }
}

/// Whether a build for `server`, a server other than this computer, would trust the development
/// key among `keys`, by its id or by the key itself.
const fn trusts_development_key(server: Option<&str>, keys: Option<&str>) -> bool {
    match (server, keys) {
        (Some(server), Some(keys)) => {
            !is_loopback(server)
                && (contains(keys, DEVELOPMENT_KEY_ID) || contains(keys, DEVELOPMENT_KEY))
        }
        _ => false,
    }
}

const fn is_loopback(url: &str) -> bool {
    has_host(url, "http://127.0.0.1")
        || has_host(url, "http://localhost")
        || has_host(url, "http://[::1]")
}

/// Whether `url` is `origin`, or `origin` and then a port or a path.
const fn has_host(url: &str, origin: &str) -> bool {
    let (url, origin) = (url.as_bytes(), origin.as_bytes());
    if url.len() < origin.len() {
        return false;
    }
    let mut at = 0;
    while at < origin.len() {
        if url[at] != origin[at] {
            return false;
        }
        at += 1;
    }
    url.len() == origin.len() || url[origin.len()] == b':' || url[origin.len()] == b'/'
}

const fn contains(text: &str, needle: &str) -> bool {
    let (text, needle) = (text.as_bytes(), needle.as_bytes());
    let mut start = 0;
    while start + needle.len() <= text.len() {
        let mut at = 0;
        while at < needle.len() && text[start + at] == needle[at] {
            at += 1;
        }
        if at == needle.len() {
            return true;
        }
        start += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const OTHER: &str = "114d07dce38de82d SqEuaV5z8u0BCwPG59SVk6z-I33IVapo1f47_CsZJwQ";
    const DEVELOPMENT: &str = "527b17b6848f5093 h8fwbtx0FVDPEa6sCgo9sX8k6vj4NnCGScsV5qjAm4g";

    #[test]
    fn a_build_for_a_server_trusts_only_the_keys_it_was_built_with() {
        assert_eq!(built_in(None, None).ids(), [DEVELOPMENT_KEY_ID]);
        assert!(built_in(Some("https://example.com"), None).is_empty());
        assert_eq!(
            built_in(Some("https://example.com"), Some(OTHER)).ids(),
            ["114d07dce38de82d"]
        );
        assert_eq!(built_in(None, Some(OTHER)).ids(), ["114d07dce38de82d"]);
        assert!(built_in(None, Some("114d07dce38de82d nonsense")).is_empty());
    }

    #[test]
    fn a_build_for_a_server_never_takes_the_development_key() {
        let server = Some("https://example.com");
        assert!(trusts_development_key(server, Some(DEVELOPMENT)));
        assert!(trusts_development_key(
            server,
            Some(&format!("{OTHER}\n{DEVELOPMENT}"))
        ));
        assert!(trusts_development_key(
            server,
            Some(r#"{"527b17b6848f5093": "h8fwbtx0FVDPEa6sCgo9sX8k6vj4NnCGScsV5qjAm4g"}"#)
        ));
        assert!(trusts_development_key(
            server,
            Some("0000000000000000 h8fwbtx0FVDPEa6sCgo9sX8k6vj4NnCGScsV5qjAm4g")
        ));
        assert!(trusts_development_key(
            Some("http://localhost.example.com"),
            Some(DEVELOPMENT)
        ));
        assert!(trusts_development_key(
            Some("http://127.0.0.10"),
            Some(DEVELOPMENT)
        ));
        assert!(!trusts_development_key(server, Some(OTHER)));
        assert!(!trusts_development_key(server, None));
        assert!(!trusts_development_key(None, Some(DEVELOPMENT)));
        for local in [
            "http://127.0.0.1:58090",
            "http://localhost",
            "http://[::1]:8080/",
        ] {
            assert!(
                !trusts_development_key(Some(local), Some(DEVELOPMENT)),
                "{local}"
            );
        }
        assert!(
            !trusts_development_key(BUILD_SERVER_URL, BUILD_KEYS),
            "this build"
        );
    }
}
