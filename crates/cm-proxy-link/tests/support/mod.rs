//! Helpers shared by the refusal tests.

#![allow(dead_code, reason = "each test file uses a different part")]

use cm_proxy_link::{LinkError, parse};

pub fn unsupported(name: &str) -> LinkError {
    LinkError::UnsupportedOption(name.to_owned())
}

pub fn forbidden(name: &str) -> LinkError {
    LinkError::Forbidden(name.to_owned())
}

/// Each input is refused with exactly its error.
pub fn assert_refused(cases: &[(String, LinkError)]) {
    for (input, expected) in cases {
        match parse(input) {
            Ok(parsed) => panic!("accepted {input:?}: {parsed:?}"),
            Err(error) => assert_eq!(&error, expected, "{input}"),
        }
    }
}

pub fn base64_encode(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(text)
}

/// A base64 key as it appears percent-encoded in a query.
pub fn encode(key: &str) -> String {
    key.replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D")
}
