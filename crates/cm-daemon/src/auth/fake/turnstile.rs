//! A stand-in for the Turnstile page: it passes at once and tells the embedding window, as
//! the real page does after a successful check.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

use super::http::Reply;

const SCRIPT: &str = r#"
const origin = new URLSearchParams(location.search).get("origin");
const status = document.getElementById("status");
if (origin && origin !== "*" && window.parent !== window) {
  try {
    window.parent.postMessage({ type: "cm-turnstile", token: "fake-turnstile-token" }, origin);
    status.textContent = "Verified";
  } catch (error) {
    status.textContent = "Verified, but the origin is not valid";
  }
} else {
  status.textContent = "Verified";
}
"#;

pub(super) fn page() -> Reply {
    let hash = STANDARD.encode(Sha256::digest(SCRIPT.as_bytes()));
    Reply::Html {
        body: format!(
            "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width\"><title>Verification</title>\
             </head><body><p id=\"status\">Verifying</p><script>{SCRIPT}</script></body></html>\n"
        ),
        policy: format!(
            "default-src 'none'; script-src 'sha256-{hash}'; base-uri 'none'; form-action 'none'"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_hands_out_the_token() {
        assert!(SCRIPT.contains(super::super::TURNSTILE_TOKEN));
    }
}
