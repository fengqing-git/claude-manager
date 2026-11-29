//! The `--link` of `cm proxy add`: a share link or Xray outbound JSON, secrets included.
//! `-` reads it from stdin so that it never lands in shell history; it is never shown.

use std::io::{self, IsTerminal, Read};

use cm_proto::{ApiError, ErrorCode};
use serde::de::IgnoredAny;
use zeroize::Zeroizing;

use crate::app::Failure;
use crate::i18n::Texts;
use crate::terminal::read_secret_lines;

/// The longest link the daemon accepts.
const MAX_LINK_BYTES: usize = 16 * 1024;
/// Room for blank lines and indentation around a link of the longest length.
const MAX_INPUT_BYTES: usize = MAX_LINK_BYTES + 1024;

/// The link `argument` stands for: itself, or with `-`, what stdin holds.
pub(crate) async fn read_link(
    texts: Texts,
    argument: String,
) -> Result<Zeroizing<String>, Failure> {
    let argument = Zeroizing::new(argument.into_bytes());
    if argument.as_slice() != b"-" {
        return checked(texts, &argument);
    }
    let input = if io::stdin().is_terminal() {
        let question = texts.get("proxy.link_prompt").to_owned();
        read_secret_lines(question, MAX_INPUT_BYTES, is_unfinished_json)
            .await
            .map_err(reading_failed)?
            .ok_or(Failure::Exit(130))?
    } else {
        tokio::task::spawn_blocking(read_piped)
            .await
            .map_err(|error| Failure::Message(error.to_string()))?
            .map_err(reading_failed)?
    };
    checked(texts, &input)
}

/// Everything piped in, up to one byte past the limit so that longer input is noticed.
fn read_piped() -> io::Result<Zeroizing<Vec<u8>>> {
    // Room for everything read, so the text is never moved and copied.
    let mut input = Zeroizing::new(Vec::with_capacity(MAX_INPUT_BYTES + 1));
    io::stdin()
        .lock()
        .take(MAX_INPUT_BYTES as u64 + 1)
        .read_to_end(&mut input)?;
    Ok(input)
}

/// Whether `text` begins JSON that more lines would complete, such as a lone `{`.
fn is_unfinished_json(text: &[u8]) -> bool {
    let text = text.trim_ascii_start();
    matches!(text.first(), Some(b'{' | b'['))
        && serde_json::from_slice::<IgnoredAny>(text).is_err_and(|error| error.is_eof())
}

fn checked(texts: Texts, input: &[u8]) -> Result<Zeroizing<String>, Failure> {
    let too_long = || {
        let limit = format!("{} KB", MAX_LINK_BYTES / 1024);
        Failure::Message(texts.format("proxy.link_too_long", &[("limit", &limit)]))
    };
    if input.len() > MAX_INPUT_BYTES {
        return Err(too_long());
    }
    let text = std::str::from_utf8(input).map_err(|_| {
        Failure::Api(ApiError::new(
            ErrorCode::ProxyLinkInvalid,
            "the link is not UTF-8 text",
        ))
    })?;
    let link = text.trim();
    if link.is_empty() {
        return Err(Failure::Message(texts.get("proxy.link_empty").to_owned()));
    }
    if link.len() > MAX_LINK_BYTES {
        return Err(too_long());
    }
    Ok(Zeroizing::new(link.to_owned()))
}

fn reading_failed(error: io::Error) -> Failure {
    Failure::Message(error.to_string())
}

#[cfg(test)]
mod tests {
    use cm_model::Language;

    use super::*;

    fn link(input: &[u8]) -> Result<String, String> {
        checked(Texts::new(Language::En), input)
            .map(|link| link.as_str().to_owned())
            .map_err(|failure| match failure {
                Failure::Message(message) => message,
                Failure::Api(error) => error.code.to_string(),
                Failure::Exit(status) => format!("exit {status}"),
            })
    }

    #[test]
    fn a_link_is_trimmed_and_kept_whole() {
        assert_eq!(
            link(b"  vless://id@example.com:443?security=reality#Tokyo\n").as_deref(),
            Ok("vless://id@example.com:443?security=reality#Tokyo")
        );
        let json = b"{\n  \"type\": \"trojan\",\n  \"server\": \"example.com\"\n}\n";
        assert_eq!(
            link(json).as_deref(),
            Ok("{\n  \"type\": \"trojan\",\n  \"server\": \"example.com\"\n}")
        );
    }

    #[test]
    fn an_empty_link_is_refused() {
        let error = link(b" \n\t\n").unwrap_err();
        assert!(error.contains("No proxy link"), "{error}");
    }

    #[test]
    fn a_link_past_the_daemons_limit_is_refused_without_showing_it() {
        let longest = format!("ss://{}", "a".repeat(MAX_LINK_BYTES - 5));
        assert_eq!(
            link(longest.as_bytes()).map(|link| link.len()),
            Ok(16 * 1024)
        );
        let padded = format!("\n\n{longest}\n\n");
        assert!(link(padded.as_bytes()).is_ok());

        let secret = "S3cr3t";
        for input in [
            format!("ss://{secret}{}", "a".repeat(MAX_LINK_BYTES)),
            format!("ss://{secret}{}", "a".repeat(MAX_INPUT_BYTES * 2)),
        ] {
            let error = link(input.as_bytes()).unwrap_err();
            assert!(error.contains("16 KB"), "{error}");
            assert!(!error.contains(secret), "{error}");
        }
    }

    #[test]
    fn text_that_is_not_utf8_is_an_invalid_link() {
        assert_eq!(
            link(b"ss://\xff\xfe").unwrap_err(),
            ErrorCode::ProxyLinkInvalid.to_string()
        );
    }

    #[test]
    fn json_spread_over_lines_is_read_to_its_end() {
        assert!(is_unfinished_json(b"{\n"));
        assert!(is_unfinished_json(b"  {\n  \"type\": \"vless\",\n"));
        assert!(is_unfinished_json(b"[{\"type\": \"vless\"}\n"));
        assert!(!is_unfinished_json(b"{\"type\": \"vless\"}\n"));
        assert!(!is_unfinished_json(b"{\n  \"type\": \"vless\"\n}\n"));
        // Broken JSON ends the input; the daemon explains what is wrong.
        assert!(!is_unfinished_json(b"{ type: vless\n"));
        assert!(!is_unfinished_json(b"vless://id@example.com:443\n"));
        assert!(!is_unfinished_json(b""));
    }
}
