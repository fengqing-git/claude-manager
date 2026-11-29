//! Masks what must not leave this computer in text attached to a bug report or copied as
//! diagnostics. The logs are written not to hold secrets; this is the second line of defence,
//! applied to every text file before it goes anywhere.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

use regex::{Captures, Regex};

/// Lines longer than this keep their start only: long lines tend to be content, not events.
pub const LOG_LINE_CHARS: usize = 2000;
/// Crash reports keep long lines (stack frames, JSON) whole up to here.
pub const REPORT_LINE_CHARS: usize = 64 * 1024;
/// Literal secrets shorter than this would mask ordinary words.
const MIN_LITERAL: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mask {
    HiddenProxy,
    ProxyLink,
    PrivateKey,
    Token,
    Secret,
    Credentials,
    Query,
    Email,
    Address,
    CardKey,
    UserPath,
}

impl Mask {
    pub fn name(self) -> &'static str {
        match self {
            Self::HiddenProxy => "hiddenProxy",
            Self::ProxyLink => "proxyLink",
            Self::PrivateKey => "privateKey",
            Self::Token => "token",
            Self::Secret => "secret",
            Self::Credentials => "credentials",
            Self::Query => "query",
            Self::Email => "email",
            Self::Address => "ipAddress",
            Self::CardKey => "cardKey",
            Self::UserPath => "userPath",
        }
    }
}

/// How many of each kind were masked.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Counts(pub BTreeMap<Mask, u32>);

impl Counts {
    fn add(&mut self, mask: Mask) {
        *self.0.entry(mask).or_default() += 1;
    }

    pub fn total(&self) -> u32 {
        self.0.values().sum()
    }

    pub fn merge(&mut self, other: &Self) {
        for (mask, count) in &other.0 {
            *self.0.entry(*mask).or_default() += count;
        }
    }
}

/// What this computer knows to be secret, besides the patterns every text is checked for.
#[derive(Debug, Default, Clone)]
pub struct Known {
    /// The signed-in person's own email: it stays, so support can answer.
    pub own_email: Option<String>,
    /// Home folders, written as `~`.
    pub homes: Vec<String>,
    /// Hidden proxies' addresses, credentials and node settings.
    pub hidden: Vec<String>,
}

pub struct Scrubber {
    own_email: Option<String>,
    homes: Vec<String>,
    hidden: Option<Regex>,
    line_chars: usize,
}

static PROXY_LINK: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(?:vless|vmess|trojan|ssr?|hysteria2?|hy2|tuic|anytls|wireguard|wg|socks5h?|socks4a?|socks)://[^\s<>]+",
    )
});
static URL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?i)\b(?P<scheme>[a-z][a-z0-9+.-]{1,15})://(?P<user>[^\s/?#@"'<>]*@)?(?P<host>[^\s/?#"'<>]+)(?P<path>/[^\s?#"'<>]*)?(?P<query>\?[^\s#"'<>]*)?(?P<fragment>#[^\s"'<>]*)?"#,
    )
});
static AUTH_SCHEME: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\b(bearer|basic|digest)\s+[A-Za-z0-9._~+/=-]{8,}"));
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"\bsk-ant-[A-Za-z0-9_-]{8,}",
        r"|\bsk-[A-Za-z0-9_-]{20,}",
        r"|\bgh[pousr]_[A-Za-z0-9]{20,}",
        r"|\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"|\bxox[abeprs]-[A-Za-z0-9-]{10,}",
        r"|\bAKIA[0-9A-Z]{16}\b",
        r"|\bAIza[0-9A-Za-z_-]{30,}",
        r"|\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
    ))
});
static KEY_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r#"(?i)(?P<key>["']?\b(?:password|passwd|passphrase|pwd|secret|client_?secret|secret_?key|"#,
        r"token|access_?token|refresh_?token|id_?token|session_?token|api_?key|apikey|x-api-key|",
        r"authorization|proxy-authorization|cookie|set-cookie|private_?key|psk|pre_?shared_?key|",
        r#"credentials?|card_?keys?|otp)\b["']?\s*[:=]\s*)"#,
        r#"(?P<value>"[^"]*"|'[^']*'|[^\s,;&}\])]+)"#,
    ))
});
static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,24}\b")
});
static CARD_KEY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\b[0-9A-HJKMNP-TV-Z]{5}(?:-[0-9A-HJKMNP-TV-Z]{5}){3}\b"));
static IPV4: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b(?:\d{1,3}\.){3}\d{1,3}\b"));
static IPV6: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\b(?:[0-9a-f]{1,4}:){2,7}(?::|[0-9a-f]{1,4})(?:[0-9a-f:]*)"));
static OTHER_HOME: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)(?P<root>/Users/|/home/|[a-z]:\\Users\\|[a-z]:/Users/)(?P<name>[^/\\\s:]+)")
});
/// A path segment that reads like a key rather than a name: long, with digits and letters.
static TOKEN_SEGMENT: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z0-9_-]{20,}$"));

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the masking patterns are valid")
}

impl Scrubber {
    pub fn new(known: &Known, line_chars: usize) -> Self {
        let mut literals: Vec<String> = known
            .hidden
            .iter()
            .map(|value| value.trim().to_owned())
            .filter(|value| value.chars().count() >= MIN_LITERAL)
            .collect();
        literals.sort_by_key(|value| std::cmp::Reverse(value.len()));
        literals.dedup();
        let hidden = (!literals.is_empty()).then(|| {
            let alternatives: Vec<String> =
                literals.iter().map(|value| regex::escape(value)).collect();
            Regex::new(&format!("(?i){}", alternatives.join("|")))
                .expect("escaped literals form a valid pattern")
        });
        let mut homes: Vec<String> = known
            .homes
            .iter()
            .flat_map(|home| {
                let home = home.trim_end_matches(['/', '\\']).to_owned();
                [home.replace('\\', "/"), home]
            })
            .filter(|home| home.len() > 1)
            .collect();
        homes.sort_by_key(|home| std::cmp::Reverse(home.len()));
        homes.dedup();
        Self {
            own_email: known.own_email.as_ref().map(|email| email.to_lowercase()),
            homes,
            hidden,
            line_chars,
        }
    }

    /// Masks one line (without its line ending).
    pub fn line(&self, line: &str, counts: &mut Counts) -> String {
        let line = line.replace('\0', "");
        let mut text = Cow::Borrowed(line.as_str());
        if let Some(hidden) = &self.hidden {
            text = replace(text, hidden, counts, |_, counts| {
                counts.add(Mask::HiddenProxy);
                "<hidden-proxy>".to_owned()
            });
        }
        text = replace(text, &PROXY_LINK, counts, |_, counts| {
            counts.add(Mask::ProxyLink);
            "<proxy-link>".to_owned()
        });
        text = replace(text, &URL, counts, url);
        text = replace(text, &AUTH_SCHEME, counts, |captures, counts| {
            counts.add(Mask::Token);
            format!("{} <redacted>", &captures[1])
        });
        text = replace(text, &TOKEN, counts, |_, counts| {
            counts.add(Mask::Token);
            "<token>".to_owned()
        });
        text = replace(text, &KEY_VALUE, counts, |captures, counts| {
            counts.add(Mask::Secret);
            format!("{}<redacted>", &captures["key"])
        });
        text = replace(text, &EMAIL, counts, |captures, counts| {
            let email = &captures[0];
            if self.own_email.as_deref() == Some(email.to_lowercase().as_str()) {
                email.to_owned()
            } else {
                counts.add(Mask::Email);
                "<email>".to_owned()
            }
        });
        text = replace(text, &CARD_KEY, counts, |_, counts| {
            counts.add(Mask::CardKey);
            "<card-key>".to_owned()
        });
        text = replace(text, &IPV4, counts, |captures, counts| {
            mask_address(&captures[0], counts)
        });
        text = replace(text, &IPV6, counts, |captures, counts| {
            mask_address(&captures[0], counts)
        });
        let mut text = text.into_owned();
        for home in &self.homes {
            if text.contains(home.as_str()) {
                text = text.replace(home.as_str(), "~");
            }
        }
        let text = replace(Cow::Owned(text), &OTHER_HOME, counts, |captures, counts| {
            counts.add(Mask::UserPath);
            format!("{}<user>", &captures["root"])
        });
        shorten(&text, self.line_chars)
    }
}

fn replace<'a>(
    text: Cow<'a, str>,
    pattern: &Regex,
    counts: &mut Counts,
    mut with: impl FnMut(&Captures<'_>, &mut Counts) -> String,
) -> Cow<'a, str> {
    if !pattern.is_match(&text) {
        return text;
    }
    let replaced = pattern
        .replace_all(&text, |captures: &Captures<'_>| with(captures, counts))
        .into_owned();
    Cow::Owned(replaced)
}

/// Keeps where a link points (scheme, host, path), never who signs in or what it asks.
fn url(captures: &Captures<'_>, counts: &mut Counts) -> String {
    let mut out = format!("{}://", &captures["scheme"]);
    if captures.name("user").is_some() {
        counts.add(Mask::Credentials);
        out.push_str("<redacted>@");
    }
    out.push_str(&captures["host"]);
    if let Some(path) = captures.name("path") {
        let segments: Vec<&str> = path.as_str().split('/').collect();
        let mut masked = false;
        let path: Vec<&str> = segments
            .iter()
            .map(|segment| {
                if is_token_segment(segment) {
                    masked = true;
                    "<redacted>"
                } else {
                    segment
                }
            })
            .collect();
        if masked {
            counts.add(Mask::Token);
        }
        out.push_str(&path.join("/"));
    }
    if captures.name("query").is_some_and(|query| query.len() > 1) {
        counts.add(Mask::Query);
        out.push_str("?<redacted>");
    }
    if captures
        .name("fragment")
        .is_some_and(|fragment| fragment.len() > 1)
    {
        counts.add(Mask::Query);
        out.push_str("#<redacted>");
    }
    out
}

/// UUIDs and hashes stay (they name accounts and files); long mixed tokens do not.
fn is_token_segment(segment: &str) -> bool {
    let is_hex = segment
        .bytes()
        .filter(|byte| *byte != b'-')
        .all(|byte| byte.is_ascii_hexdigit());
    if !TOKEN_SEGMENT.is_match(segment) || is_hex {
        return false;
    }
    let has_digit = segment.bytes().any(|byte| byte.is_ascii_digit());
    let has_upper = segment.bytes().any(|byte| byte.is_ascii_uppercase());
    let has_lower = segment.bytes().any(|byte| byte.is_ascii_lowercase());
    has_digit && (has_upper || has_lower) && !segment.contains("--")
}

fn mask_address(text: &str, counts: &mut Counts) -> String {
    let address = text
        .parse::<Ipv4Addr>()
        .map(IpAddr::V4)
        .or_else(|_| text.parse::<Ipv6Addr>().map(IpAddr::V6));
    match address {
        Ok(address) if is_public(address) => {
            counts.add(Mask::Address);
            "<ip>".to_owned()
        }
        _ => text.to_owned(),
    }
}

/// Addresses on the internet; this computer's, its accounts' and local networks' stay.
fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [first, second, ..] = address.octets();
            !(address.is_private()
                || address.is_loopback()
                || address.is_link_local()
                || address.is_unspecified()
                || address.is_broadcast()
                || address.is_documentation()
                || first == 0
                || (first == 100 && (64..128).contains(&second))
                || first >= 224)
        }
        IpAddr::V6(address) => {
            let first = address.segments()[0];
            // Global unicast only (2000::/3), and not the documentation range.
            (first & 0xe000) == 0x2000 && first != 0x2001 || {
                first == 0x2001 && address.segments()[1] != 0x0db8
            }
        }
    }
}

fn shorten(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().take(limit).collect();
    format!("{kept} … [{} more characters]", count - limit)
}

/// Masks a whole text, line by line; private key blocks go whole.
pub fn text(scrubber: &Scrubber, input: &str, counts: &mut Counts) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_key = false;
    for line in input.split_inclusive('\n') {
        let (body, ending) = match line.strip_suffix('\n') {
            Some(body) => match body.strip_suffix('\r') {
                Some(body) => (body, "\r\n"),
                None => (body, "\n"),
            },
            None => (line, ""),
        };
        if in_key || (body.contains("-----BEGIN") && body.contains("PRIVATE KEY")) {
            if !in_key {
                counts.add(Mask::PrivateKey);
                out.push_str("<private-key>");
                out.push_str(ending);
            }
            in_key = !(body.contains("-----END") && body.contains("PRIVATE KEY"));
            continue;
        }
        out.push_str(&scrubber.line(body, counts));
        out.push_str(ending);
    }
    out
}

#[cfg(test)]
#[path = "redact_tests.rs"]
mod tests;
