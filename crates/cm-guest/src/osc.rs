//! Terminal sequences from the guest that are meant for the host, picked out of the session
//! output before any terminal sees the bytes:
//!
//! - Login links: `ESC ] 7701 ; open-url ; t=<token> ; u=<base64url URL> BEL` (ST also
//!   accepted). Recognised sequences are always removed; only a matching token, an http or
//!   https URL and a sane length turn one into an event.
//! - Clipboard writes (OSC 52): `ESC ] 52 ; <selections> ; <base64> BEL` (or ST), also inside
//!   tmux's DCS passthrough. See [`clipboard`].

mod clipboard;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use url::Url;

pub use self::clipboard::{ClipboardWrite, MAX_CLIPBOARD_TEXT};
use crate::error::GuestError;

const PREFIX: &[u8] = b"\x1b]7701;";
const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// Longest login link sequence we hold back; anything longer is passed through untouched.
const MAX_SEQUENCE: usize = 8 * 1024;
const MAX_URL: usize = 4 * 1024;
const TOKEN_BYTES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filtered {
    Output(Bytes),
    OpenUrl(Url),
    Clipboard(ClipboardWrite),
}

/// A fresh per-session token: 16 random bytes, base64url without padding.
pub fn new_token() -> Result<String, GuestError> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(GuestError::Random)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub struct OscInterceptor {
    token: String,
    /// Bytes of a possibly incomplete sequence carried over from the last chunk.
    pending: Vec<u8>,
}

impl OscInterceptor {
    pub fn new(token: String) -> Self {
        Self {
            token,
            pending: Vec::new(),
        }
    }

    /// Filters one chunk of terminal output, appending results to `out` in order.
    pub fn feed(&mut self, chunk: &[u8], out: &mut Vec<Filtered>) {
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(chunk);
        let mut emitted = 0;
        let mut cursor = 0;
        while let Some(offset) = memchr::memchr(ESC, &data[cursor..]) {
            let start = cursor + offset;
            match self.scan(&data[start..]) {
                Scan::NotOurs => cursor = start + 1,
                Scan::Incomplete => {
                    push_output(out, &data[emitted..start]);
                    self.pending = data[start..].to_vec();
                    return;
                }
                // Too long, or not something we act on: the terminal gets it as-is.
                Scan::Pass { length } => cursor = start + length,
                Scan::Sequence { length, url } => {
                    push_output(out, &data[emitted..start]);
                    if let Some(url) = url {
                        out.push(Filtered::OpenUrl(url));
                    }
                    cursor = start + length;
                    emitted = cursor;
                }
                Scan::Clipboard { length, text } => {
                    push_output(out, &data[emitted..start]);
                    let raw = Bytes::copy_from_slice(&data[start..start + length]);
                    out.push(Filtered::Clipboard(ClipboardWrite { text, raw }));
                    cursor = start + length;
                    emitted = cursor;
                }
            }
        }
        push_output(out, &data[emitted..]);
    }

    /// Releases bytes held back at the end of the stream.
    pub fn finish(&mut self, out: &mut Vec<Filtered>) {
        let pending = std::mem::take(&mut self.pending);
        push_output(out, &pending);
    }

    /// Classifies the bytes starting at an ESC.
    fn scan(&self, data: &[u8]) -> Scan {
        match starts_with(data, PREFIX) {
            Prefix::Whole => return self.scan_login(data),
            Prefix::Partial => return Scan::Incomplete,
            Prefix::Different => {}
        }
        clipboard::scan(data)
    }

    fn scan_login(&self, data: &[u8]) -> Scan {
        let body = &data[PREFIX.len()..];
        for (index, &byte) in body.iter().enumerate() {
            let terminator = match byte {
                BEL => Some(1),
                ESC => match body.get(index + 1) {
                    Some(b'\\') => Some(2),
                    Some(_) => {
                        // Aborted sequence: drop what we recognised, keep the new ESC.
                        tracing::warn!("discarded an unterminated login link sequence");
                        return Scan::Sequence {
                            length: PREFIX.len() + index,
                            url: None,
                        };
                    }
                    None if PREFIX.len() + index + 2 > MAX_SEQUENCE => {
                        return Scan::Pass {
                            length: MAX_SEQUENCE,
                        };
                    }
                    None => return Scan::Incomplete,
                },
                _ => None,
            };
            if let Some(terminator_len) = terminator {
                return Scan::Sequence {
                    length: PREFIX.len() + index + terminator_len,
                    url: self.parse_body(&body[..index]),
                };
            }
            if PREFIX.len() + index + 1 >= MAX_SEQUENCE {
                return Scan::Pass {
                    length: MAX_SEQUENCE,
                };
            }
        }
        Scan::Incomplete
    }

    fn parse_body(&self, body: &[u8]) -> Option<Url> {
        let reject = |reason: &str| {
            tracing::warn!(reason, "ignored a login link from the guest");
            None
        };
        let Ok(body) = std::str::from_utf8(body) else {
            return reject("not UTF-8");
        };
        let mut fields = body.split(';');
        if fields.next() != Some("open-url") {
            return reject("unknown command");
        }
        let (Some(token), Some(encoded), None) = (
            fields.next().and_then(|field| field.strip_prefix("t=")),
            fields.next().and_then(|field| field.strip_prefix("u=")),
            fields.next(),
        ) else {
            return reject("malformed fields");
        };
        if !constant_time_eq(token.as_bytes(), self.token.as_bytes()) {
            return reject("token mismatch");
        }
        let Ok(decoded) = URL_SAFE_NO_PAD.decode(encoded) else {
            return reject("bad encoding");
        };
        if decoded.len() > MAX_URL {
            return reject("too long");
        }
        let Some(url) = String::from_utf8(decoded)
            .ok()
            .and_then(|text| Url::parse(&text).ok())
        else {
            return reject("not a URL");
        };
        // Plain http reaches an account whose browser is in Linux; what it is for is the
        // host's to decide (sign-in pages are https only).
        if !matches!(url.scheme(), "https" | "http") {
            return reject("not a web page");
        }
        Some(url)
    }
}

enum Scan {
    NotOurs,
    Incomplete,
    /// Leave this many bytes as they are and carry on after them.
    Pass {
        length: usize,
    },
    /// Removed from the output; a login link if it was valid.
    Sequence {
        length: usize,
        url: Option<Url>,
    },
    Clipboard {
        length: usize,
        text: String,
    },
}

enum Prefix {
    Whole,
    /// The data ends before the prefix does, but matches so far.
    Partial,
    Different,
}

fn starts_with(data: &[u8], prefix: &[u8]) -> Prefix {
    let compared = data.len().min(prefix.len());
    if data[..compared] != prefix[..compared] {
        Prefix::Different
    } else if data.len() < prefix.len() {
        Prefix::Partial
    } else {
        Prefix::Whole
    }
}

fn push_output(out: &mut Vec<Filtered>, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    // Merge with a directly preceding output chunk to keep events coarse.
    if let Some(Filtered::Output(previous)) = out.last_mut() {
        let mut merged = previous.to_vec();
        merged.extend_from_slice(bytes);
        *previous = Bytes::from(merged);
    } else {
        out.push(Filtered::Output(Bytes::copy_from_slice(bytes)));
    }
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
mod tests;
