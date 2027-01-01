//! What the official Codex says goes wrong names the address of the service it asked. Where that
//! is a gateway of the person's own, the address can hold a name, a password or a key.

use std::collections::BTreeSet;
use std::iter;
use std::ops::Range;

use super::elicited::pages_in;

/// What stands for an address inside a sentence.
const LEFT_OUT: &str = "…";
const SCHEMES: [&str; 8] = [
    "https", "http", "wss", "ws", "socks5h", "socks5", "socks4a", "socks4",
];
/// As they are, and as some gateways write them in JSON, or in JSON within it.
const SLASHES: [&str; 3] = ["//", r"\/\/", r"\\/\\/"];
const ENDS_OF_PART: [char; 4] = ['/', '\\', '?', '#'];
/// Around the address that was asked, where it is no part of the sentence: all of it goes.
const PHRASES: [(&str, &str); 4] = [
    (" for url (", ")"),
    (" for URL (", ")"),
    (", url: \"", "\""),
    (OF_ERROR, ""),
];
const OF_ERROR: &str = ", url: ";
/// Before the address that was asked, where the sentence needs something there: in whichever case,
/// and as the end of a longer word, such as `baseUrl`.
const ENDS_OF_LABEL: [&str; 5] = ["url: ", "url=", "url = ", "connect to ", "connecting to "];
/// None of them: it sends a person to a page.
const TO_A_PAGE: &str = "Connect to ";
/// More of them, as they are written and as words of their own, with whatever stands between them
/// and the address.
const LABELS: [&str; 9] = [
    "url",
    "URL",
    "uri",
    "URI",
    "endpoint",
    "GET",
    "POST",
    "connect to",
    "connecting to",
];
/// Which of the labels say only that an address comes.
const OF_ANY: [&str; 2] = ["url", "uri"];
/// Before one of those, they say more: that a service's comes, or one that was asked.
const OF_SERVICE: [&str; 7] = ["base", "for", "request", "req", "upstream", "请求", "上游"];
/// Between a label and its address, in a sentence, in JSON and in what Rust prints.
const AFTER_LABEL: [char; 7] = [' ', ':', '=', '"', '\'', '`', '\\'];
/// The last part of the name of what a query lets somebody in with.
const KEYS: [&str; 4] = ["key", "token", "secret", "password"];
/// Before each name in the complaint that a certificate is another host's.
const NAMED: [&str; 3] = ["valid for name \"", "DnsName(\"", "IpAddress("];
/// Whose pages help, and are no gateway of anybody's.
const OFFICIAL: [&str; 2] = ["openai.com", "chatgpt.com"];

/// No domain has a longer name, in whatever script.
const MAX_NAME_BYTES: usize = 512;
/// So many hosts are looked for by their names alone. An error names one or two, and each is
/// looked for in all of the words.
const MAX_NAMES: usize = 32;
/// What is left once something went can look like an address itself.
const MAX_PASSES: usize = 8;

/// Who said the words.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Teller {
    /// Or the service that it asked.
    Codex,
    Tool,
}

/// An address in a text.
struct Address<'a> {
    at: Range<usize>,
    /// In lower case, without its port; one of numbers with colons keeps its brackets.
    host: String,
    path: &'a str,
    has_sign_in: bool,
    /// No page that somebody could open.
    is_socket: bool,
}

/// The hosts that go wherever they are named.
struct Names {
    /// Themselves, and what is below them.
    hosts: BTreeSet<String>,
    /// The domains that they are in.
    above: BTreeSet<String>,
}

/// `words` without the address of the service that was asked, which Codex says with an error, nor
/// its host's name: a gateway of the person's own is neither shown nor kept. For the program's own
/// words, before they are cut to a length; the pages of OpenAI's it sends people to stay.
pub fn without_address(words: &str) -> String {
    without_any(words, |words| without(words, Teller::Codex, Vec::new()))
}

/// The same for what a tool answered with: it knows of no gateway, and may name a page that a
/// person has to open, to sign in for one. Only an address goes that it could not reach, or that
/// holds a key or looks like a service's; the pages it asks for in so many words stay as they are.
pub fn without_address_in_answer(words: &str) -> String {
    without_any(words, |words| without(words, Teller::Tool, pages_in(words)))
}

/// `words` once `pass` finds nothing more in them, so that they stay as they are from then on.
fn without_any(words: &str, pass: impl Fn(&str) -> String) -> String {
    let mut left = pass(words);
    let mut is_changed = left != words;
    for _ in 1..MAX_PASSES {
        if !is_changed {
            break;
        }
        let next = pass(&left);
        is_changed = next != left;
        left = next;
    }
    left
}

/// `pages`, in turn, stay whole.
fn without(words: &str, teller: Teller, mut pages: Vec<Range<usize>>) -> String {
    let mut addresses = addresses_in(words);
    // What no address of the web begins is as any other word.
    pages.retain(|page| {
        let found = addresses.binary_search_by_key(&page.start, |address| address.at.start);
        found.is_ok_and(|at| !addresses[at].is_socket)
    });
    addresses.retain(|address| !pages.iter().any(|page| page.contains(&address.at.start)));
    let is_asked = |address: &Address<'_>| address.is_asked(words, teller);
    let asked = addresses.iter().filter(|address| is_asked(address));
    let names = Names::new(asked.map(|address| address.host.clone()), names_in(words));
    let mut left = String::with_capacity(words.len());
    let mut done = 0;
    let mut addresses = addresses.iter().peekable();
    let end = iter::once(words.len()..words.len());
    for page in pages.into_iter().chain(end) {
        let mut part = String::new();
        while let Some(address) = addresses.next_if(|address| address.at.start < page.start) {
            let (cut, instead) = if let Some(phrase) = address.phrase(words) {
                (phrase, "")
            } else if is_asked(address) || names.hosts.contains(&address.host) {
                (address.at.clone(), LEFT_OUT)
            } else {
                continue;
            };
            push_nameless(&mut part, &words[done..cut.start.max(done)], &names);
            part.push_str(instead);
            done = cut.end.max(done);
        }
        // Whatever was cut before it, or stayed, is not said again.
        let (start, end) = (page.start.max(done), page.end.max(done));
        push_nameless(&mut part, &words[done..start], &names);
        left.push_str(&names.not_plain().fold(part, without_name));
        left.push_str(&words[start..end]);
        done = end;
    }
    left
}

impl Names {
    /// The first of the hosts that were `asked`, and of those that a complaint `named`.
    fn new(asked: impl Iterator<Item = String>, named: impl Iterator<Item = String>) -> Self {
        let mut hosts = first_of(asked);
        hosts.append(&mut first_of(named));
        let is_number =
            |name: &str| name.ends_with(|last: char| last.is_ascii_digit() || last == ']');
        let above = hosts
            .iter()
            .filter(|name| !is_number(name))
            .flat_map(|name| above(name))
            .filter(|domain| domain.contains('.'))
            .map(str::to_owned)
            .collect();
        Self { hosts, above }
    }

    /// Whether `name`, which `rest` follows, is one of them. One without a dot may be any word,
    /// unless a port follows.
    fn has(&self, name: &str, rest: &str) -> bool {
        let name = name.to_ascii_lowercase();
        if !name.contains('.') {
            let port = rest.strip_prefix(':').unwrap_or_default();
            return port.starts_with(|one: char| one.is_ascii_digit())
                && self.hosts.contains(&name);
        }
        self.hosts.contains(&name)
            || self.above.contains(&name)
            || above(&name).any(|domain| domain.contains('.') && self.hosts.contains(domain))
    }

    /// Those that [`push_nameless`] does not find by the letters they are of: numbers with colons,
    /// without their brackets, and names in other scripts.
    fn not_plain(&self) -> impl Iterator<Item = &str> {
        self.hosts.iter().filter_map(|name| {
            let numbers = name
                .strip_prefix('[')
                .and_then(|name| name.strip_suffix(']'));
            match numbers {
                Some(numbers) => Some(numbers).filter(|numbers| numbers.matches(':').count() > 1),
                None => Some(name.as_str()).filter(|name| name.contains('.') && !name.is_ascii()),
            }
        })
    }
}

fn first_of(names: impl Iterator<Item = String>) -> BTreeSet<String> {
    let mut first = BTreeSet::new();
    let is_one = |name: &String| (1..=MAX_NAME_BYTES).contains(&name.len()) && !is_official(name);
    for name in names.filter(is_one) {
        first.insert(name);
        if first.len() == MAX_NAMES {
            break;
        }
    }
    first
}

/// The domains that `name` is in, the nearest first.
fn above(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices('.').map(|(dot, _)| &name[dot + 1..])
}

impl<'a> Address<'a> {
    /// `place`: all of it behind its scheme.
    fn new(at: Range<usize>, place: &'a str) -> Self {
        let end = place.find(ENDS_OF_PART).unwrap_or(place.len());
        let (place, path) = place.split_at(end);
        let sign_in = place.rsplit_once('@');
        let host = sign_in.map_or(place, |(_, host)| host);
        // One of numbers in brackets has colons of its own.
        let end = match host.find(']') {
            Some(closing) if host.starts_with('[') => closing + 1,
            _ => host.find(':').unwrap_or(host.len()),
        };
        Self {
            at,
            host: host[..end].trim_end_matches('.').to_lowercase(),
            path,
            has_sign_in: sign_in.is_some(),
            is_socket: false,
        }
    }

    /// Where it stands with all that is said only for it.
    fn phrase(&self, words: &str) -> Option<Range<usize>> {
        let (before, after) = (&words[..self.at.start], &words[self.at.end..]);
        let (opening, closing) = PHRASES
            .into_iter()
            .find(|(opening, _)| before.ends_with(*opening))?;
        let is_closed = after.starts_with(closing);
        let end = self.at.end + if is_closed { closing.len() } else { 0 };
        Some(self.at.start - opening.len()..end)
    }

    /// Whether it is where Codex asked, by what stands around it or in it.
    fn is_asked(&self, words: &str, teller: Teller) -> bool {
        if self.has_sign_in || self.phrase(words).is_some() {
            return true;
        }
        if self.is_help() {
            return false;
        }
        let mut parts = self.path.split(ENDS_OF_PART);
        self.is_socket
            || is_labelled(&words[..self.at.start], teller)
            || self.has_key()
            || parts.any(|part| matches!(part, "v1" | "responses" | "completions"))
    }

    fn has_key(&self) -> bool {
        let query = self.path.split_once('?').map_or("", |(_, query)| query);
        let mut names = query.split('&').filter_map(|part| part.split_once('='));
        names.any(|(name, _)| KEYS.into_iter().any(|key| ends_with(name, key)))
    }

    fn is_help(&self) -> bool {
        let is_service = self.host == "api.openai.com" || self.path.starts_with("/backend-api");
        is_official(&self.host) && !is_service
    }
}

/// In one pass: each is read once, and nothing within it again.
fn addresses_in(words: &str) -> Vec<Address<'_>> {
    let mut found: Vec<Address<'_>> = Vec::new();
    for (colon, _) in words.match_indices(':') {
        if found.last().is_none_or(|last| last.at.end <= colon) {
            found.extend(address_at(words, colon).or_else(|| bare_address_at(words, colon)));
        }
    }
    found
}

/// The one whose scheme ends at `colon`.
fn address_at(words: &str, colon: usize) -> Option<Address<'_>> {
    let (before, after) = (&words[..colon], &words[colon + 1..]);
    let slashes = SLASHES.into_iter().find(|one| after.starts_with(*one))?;
    let scheme = SCHEMES.into_iter().find(|one| ends_with(before, one))?;
    let place = &after[slashes.len()..];
    if place.starts_with(ENDS_OF_PART) {
        return None;
    }
    let start = colon - scheme.len();
    let place = &place[..length_of(place, words[..start].ends_with(OF_ERROR))];
    let end = colon + 1 + slashes.len() + place.len();
    (!place.is_empty()).then(|| Address {
        is_socket: !scheme.starts_with("http"),
        ..Address::new(start..end, place)
    })
}

/// Whether `before` ends by saying that the address which was asked comes.
fn is_labelled(before: &str, teller: Teller) -> bool {
    let is_enough = |label: &str, rest: &str| {
        let is_any = || OF_ANY.into_iter().any(|any| starts_with(label, any));
        let is_service = || {
            let rest = rest.trim_end_matches(['_', '-', ' ']);
            OF_SERVICE.into_iter().any(|word| ends_with(rest, word))
        };
        teller == Teller::Codex || !is_any() || is_service()
    };
    let bare = before.strip_suffix('"').unwrap_or(before);
    let mut ends = ENDS_OF_LABEL.into_iter();
    if !bare.ends_with(TO_A_PAGE)
        && ends.any(|end| without_end(bare, end).is_some_and(|rest| is_enough(end, rest)))
    {
        return true;
    }
    let before = before.trim_end_matches(AFTER_LABEL);
    let before = before.strip_suffix("Some(").unwrap_or(before);
    let before = before.trim_end_matches(AFTER_LABEL);
    let mut found = LABELS
        .into_iter()
        .filter_map(|label| Some((label, before.strip_suffix(label)?)));
    // Not the end of another word, such as `curl`.
    found.any(|(label, rest)| !rest.ends_with(char::is_alphanumeric) && is_enough(label, rest))
}

/// One without a scheme, where `colon` says that it comes.
fn bare_address_at(words: &str, colon: usize) -> Option<Address<'_>> {
    let start = colon + ": ".len();
    let place = words.get(start..)?;
    if !words[..start].ends_with(OF_ERROR) {
        return None;
    }
    let place = &place[..length_of(place, true)];
    let has_scheme = SLASHES.into_iter().any(|one| place.contains(one));
    let is_one = !has_scheme && place.contains(['.', ':', '/']);
    is_one.then(|| Address::new(start..start + place.len(), place))
}

/// How much of `rest`, which an address begins, is of it; what closes the sentence around it is
/// not. An error of Codex's (`is_told`) gives it as the settings do: whatever comes before a space.
fn length_of(rest: &str, is_told: bool) -> usize {
    let mut end = 0;
    // Where the part of the host begins that is read, until the host is over.
    let mut label = Some(0);
    for (at, character) in rest.char_indices() {
        let is_escape = || {
            [r"\/", r"\\/"]
                .into_iter()
                .any(|one| rest[at..].starts_with(one))
        };
        // A name in another script, and not the words around one that has none.
        let is_named = || {
            let first = label.and_then(|label| rest[label..].chars().next());
            character.is_alphanumeric() && first.is_some_and(|first| !first.is_ascii())
        };
        let is_over = match character {
            _ if is_told => character.is_whitespace(),
            '\\' => !is_escape(),
            '"' | '<' | '>' => true,
            _ => !character.is_ascii_graphic() && !is_named(),
        };
        if is_over {
            break;
        }
        end = at + character.len_utf8();
        label = match character {
            '.' | '@' => label.map(|_| end),
            ':' | '/' | '\\' | '?' | '#' => None,
            _ => label,
        };
    }
    let own = &rest[..end];
    let (has_round, has_square) = (own.contains('('), own.contains('['));
    own.trim_end_matches(|last: char| match last {
        ')' => !has_round,
        ']' => !has_square,
        _ => matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '`'),
    })
    .len()
}

/// The hosts that a complaint about a certificate names.
fn names_in(words: &str) -> impl Iterator<Item = String> {
    let named = NAMED.into_iter().flat_map(move |opening| {
        let found = words.match_indices(opening);
        found.map(move |(at, _)| &words[at + opening.len()..])
    });
    named.map(|rest| {
        let rest = rest.strip_prefix("*.").unwrap_or(rest);
        rest[..name_length(rest)].to_ascii_lowercase()
    })
}

/// Adds `words` to `left`, but for those of `names` that stand there by themselves.
fn push_nameless(left: &mut String, words: &str, names: &Names) {
    let mut rest = words;
    while !names.hosts.is_empty()
        && let Some(start) = rest.find(|one: char| one.is_ascii_alphanumeric())
    {
        let (before, from) = rest.split_at(start);
        left.push_str(before);
        // In the query of another address, one follows such a sign.
        let is_sign = before.ends_with('%')
            && from.len() > 2
            && from.as_bytes()[..2].iter().all(u8::is_ascii_hexdigit);
        let from = if is_sign {
            left.push_str(&from[..2]);
            &from[2..]
        } else {
            from
        };
        let end = name_length(from);
        let name = from[..end].trim_end_matches(['.', '-']);
        if names.has(name, &from[name.len()..]) {
            left.push_str(LEFT_OUT);
            // Its port and what follows are of the same address.
            let goes_on = from[name.len()..].starts_with([':', '/', '%']);
            let length = if goes_on {
                length_of(from, false)
            } else {
                name.len()
            };
            rest = &from[length..];
        } else {
            left.push_str(&from[..end]);
            rest = &from[end..];
        }
    }
    left.push_str(rest);
}

/// `words` without `name`, one of [`Names::not_plain`], and the port behind it.
fn without_name(words: String, name: &str) -> String {
    let has_colons = name.contains(':');
    let is_more = |one: char| has_colons && (one.is_alphanumeric() || one == ':');
    let lower = words.to_ascii_lowercase();
    let mut left = String::with_capacity(words.len());
    let mut done = 0;
    for (at, _) in lower.match_indices(name) {
        let end = at + name.len();
        if at < done || words[end..].starts_with(is_more) || words[..at].ends_with(is_more) {
            continue;
        }
        let before = &words[done..at];
        let bare = before
            .strip_suffix('[')
            .filter(|_| words[end..].starts_with(']'));
        left.push_str(bare.unwrap_or(before));
        left.push_str(LEFT_OUT);
        done = end + usize::from(bare.is_some());
        if let Some(port) = words[done..].strip_prefix(':') {
            let after = port.trim_start_matches(|one: char| one.is_ascii_digit());
            if after.len() < port.len() {
                done = words.len() - after.len();
            }
        }
    }
    left.push_str(&words[done..]);
    left
}

fn name_length(rest: &str) -> usize {
    let is_other = |one: char| !one.is_ascii_alphanumeric() && !matches!(one, '.' | '-' | '_');
    rest.find(is_other).unwrap_or(rest.len())
}

fn is_official(host: &str) -> bool {
    OFFICIAL.into_iter().any(|own| {
        let sub = host.strip_suffix(own);
        sub.is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

/// `words` before `end`, in whatever case, where they end with it.
fn without_end<'a>(words: &'a str, end: &str) -> Option<&'a str> {
    let (rest, last) = words.split_at_checked(words.len().checked_sub(end.len())?)?;
    last.eq_ignore_ascii_case(end).then_some(rest)
}

fn ends_with(words: &str, end: &str) -> bool {
    without_end(words, end).is_some()
}

/// Whether `words` start with `start`, in whatever case.
fn starts_with(words: &str, start: &str) -> bool {
    let first = words.get(..start.len());
    first.is_some_and(|first| first.eq_ignore_ascii_case(start))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn all_say(told: &[(&str, &str)]) {
        all_leave(told, without_address);
    }

    fn all_leave(told: &[(&str, &str)], without: fn(&str) -> String) {
        for (words, left) in told {
            assert_eq!(without(words), *left, "{words}");
            assert_eq!(without(left), *left, "said once more");
        }
    }

    /// With what Codex 0.180.0 tells of a tool that needs somebody to sign in.
    #[test]
    fn a_page_that_a_tool_sends_somebody_to_stays() {
        for words in [
            "tool call error: tool call failed for `forms/sign_in_first`\n\nCaused by:\n    Mcp error: -32042: Sign in first({\"elicitations\":[{\"mode\":\"url\",\"message\":\"Please sign in\",\"url\":\"https://example.com/sign-in\",\"elicitationId\":\"link-1\"}]})",
            r#"{"error": "sign in", "verification_url": "https:\/\/example.com\/device"}"#,
            "Sign in first, then try again. URL: https://example.com/sign-in",
            "Open this url: https://example.com/sign-in?state=8a1",
            "authorization_url=https://example.com/oauth",
            "no such page: uri: 'https://example.com/pages/7'",
            "Connect to https://example.com/device",
        ] {
            assert_eq!(without_address_in_answer(words), words);
        }
    }

    /// Whatever it holds, for nobody gets in without it; and nothing else stays for that.
    #[test]
    fn the_page_a_tool_asks_somebody_to_open_stays_whole() {
        let page = "https://login.example/v1/sign-in?token=made-up&key=7";
        let asks = |url: &str| {
            format!(r#"-32042: Sign in first({{"elicitations":[{{"mode":"url","url":"{url}"}}]}})"#)
        };
        let failed = "error sending request for url (https://login.example/SECRET)";
        let elsewhere = r#"{"url":"https://login.example/page?token=SECRET"}"#;
        let words = format!("{failed}: {}: {elsewhere}: {failed}", asks(page));
        let left = format!(
            r#"error sending request: {}: {{"url":"…"}}: error sending request"#,
            asks(page)
        );
        all_leave(&[(&words, &left)], without_address_in_answer);
        // No page: not all of it is there, or nobody could open it.
        let cut = format!("Sign in first({{\"elicitations\":[{{\"url\":\"{page}\"}}");
        let cut_left = r#"Sign in first({"elicitations":[{"url":"…"}"#;
        let socket = asks("wss://login.example/SECRET");
        let socket_left = asks("…");
        all_leave(
            &[(&cut, cut_left), (&socket, &socket_left)],
            without_address_in_answer,
        );
        // What Codex says itself has no such page.
        assert_eq!(without_address(&asks(page)), asks("…"));
    }

    #[test]
    fn a_service_that_a_tool_names_goes_as_ever() {
        all_leave(
            &[
                (
                    "Mcp error: -32603: error sending request for url (https://gateway.example/SECRET)",
                    "Mcp error: -32603: error sending request",
                ),
                (
                    r#"Error { kind: Connect, url: "https://gateway.example/SECRET" }"#,
                    "Error { kind: Connect }",
                ),
                (
                    "unexpected status 502 Bad Gateway: no, url: https://gateway.example/SECRET, cf-ray: 8a1",
                    "unexpected status 502 Bad Gateway: no, cf-ray: 8a1",
                ),
                (
                    r#"{"url":"https://gateway.example/page?api_key=SECRET"}"#,
                    r#"{"url":"…"}"#,
                ),
                (
                    r#"{"url":"https://me:SECRET@gateway.example/page"}"#,
                    r#"{"url":"…"}"#,
                ),
                (
                    r#"{"url":"https://gateway.example/v1/models"}"#,
                    r#"{"url":"…"}"#,
                ),
                (
                    "error connecting to https://gateway.example/SECRET",
                    "error connecting to …",
                ),
                (
                    "POST https://gateway.example/SECRET failed",
                    "POST … failed",
                ),
                ("endpoint: https://gateway.example/SECRET", "endpoint: …"),
                ("baseUrl: https://gateway.example/SECRET", "baseUrl: …"),
                (
                    r#"{"base_url":"https://gateway.example/SECRET"}"#,
                    r#"{"base_url":"…"}"#,
                ),
                ("base URL: https://gateway.example/SECRET", "base URL: …"),
                (
                    "404 Client Error: Not Found for url: https://gateway.example/SECRET",
                    "404 Client Error: Not Found for url: …",
                ),
                (
                    "requestUrl: https://gateway.example/SECRET",
                    "requestUrl: …",
                ),
                ("请求url: https://gateway.example/SECRET", "请求url: …"),
                ("上游url=https://gateway.example/SECRET", "上游url=…"),
                (
                    r#"invalid peer certificate: certificate not valid for name "gateway.example""#,
                    r#"invalid peer certificate: certificate not valid for name "…""#,
                ),
            ],
            without_address_in_answer,
        );
    }

    /// Of the same words, those of the service that was asked name itself.
    #[test]
    fn what_the_service_itself_answers_with_loses_its_address() {
        all_say(&[(
            r#"unexpected status 402 Payment Required: {"error":"no credit","url":"https://gateway.example/SECRET"}"#,
            r#"unexpected status 402 Payment Required: {"error":"no credit","url":"…"}"#,
        )]);
    }

    #[test]
    fn an_error_loses_the_address_that_was_asked() {
        all_say(&[
            (
                "unexpected status 401 Unauthorized: no such key, url: http://127.0.0.1:8123/v1/responses",
                "unexpected status 401 Unauthorized: no such key",
            ),
            (
                "unexpected status 502 Bad Gateway: no, url: https://gateway.example/v1/responses, cf-ray: 8a1, request id: 7",
                "unexpected status 502 Bad Gateway: no, cf-ray: 8a1, request id: 7",
            ),
            (
                "Falling back from WebSockets to HTTPS transport. unexpected status 404 Not Found: no, url: ws://127.0.0.1:8123/v1/responses",
                "Falling back from WebSockets to HTTPS transport. unexpected status 404 Not Found: no",
            ),
            (
                "unexpected status 403 Forbidden: no, url: https://chatgpt.com/backend-api/codex/responses, cf-ray: 8a1",
                "unexpected status 403 Forbidden: no, cf-ray: 8a1",
            ),
            (
                "no, url: gateway.example/v1, request id: 7",
                "no, request id: 7",
            ),
        ]);
    }

    #[test]
    fn a_request_that_failed_loses_where_it_went() {
        all_say(&[
            (
                "error sending request for url (https://gateway.example/v1/responses)",
                "error sending request",
            ),
            (
                "error sending request for url (https://gateway.example/a)b/SECRET/v1/responses): connection refused",
                "error sending request: connection refused",
            ),
            (
                "error sending request for url (https://gateway.example/v1/resp",
                "error sending request",
            ),
            (
                r#"Error { kind: Request, url: "http://127.0.0.1:8123/v1/responses", source: TimedOut }"#,
                "Error { kind: Request, source: TimedOut }",
            ),
        ]);
    }

    /// As `codex exec` joins what it says with what is behind it.
    #[test]
    fn the_bracket_around_an_error_is_no_part_of_the_address() {
        all_say(&[
            (
                "Reconnecting... 2/5 (unexpected status 401 Unauthorized: no, url: http://127.0.0.1:8123/v1/responses)",
                "Reconnecting... 2/5 (unexpected status 401 Unauthorized: no)",
            ),
            (
                "Reconnecting... 2/5 (error sending request for url (http://127.0.0.1:8123/v1/responses))",
                "Reconnecting... 2/5 (error sending request)",
            ),
        ]);
    }

    #[test]
    fn an_address_inside_a_sentence_leaves_a_mark() {
        all_say(&[
            (
                "IO error: Unable to connect to wss://gateway.example/SECRET",
                "IO error: Unable to connect to …",
            ),
            ("http://127.0.0.1:8123/v1/responses is gone", "… is gone"),
            ("no route to http://127.0.0.1:8123/v1", "no route to …"),
            (
                "http://127.0.0.1:8123/v1, then http://[::1]:8123/v1?key=SECRET.",
                "…, then ….",
            ),
            ("HTTPS://Gateway.example/V2/responses", "…"),
            ("(see http://me:SECRET@gateway.example)", "(see …)"),
            (
                r#"{"error":"no route","url":"http:\/\/gateway.example\/v1\/responses"}"#,
                r#"{"error":"no route","url":"…"}"#,
            ),
        ]);
    }

    /// A gateway's own answer, which Codex puts before the address, names it as well.
    #[test]
    fn a_service_known_by_its_address_is_named_nowhere_else() {
        all_say(&[
            (
                "unexpected status 404 Not Found: no route http://127.0.0.1:8123/v1/responses, url: http://127.0.0.1:8123/v1/responses",
                "unexpected status 404 Not Found: no route …",
            ),
            (
                "<title>gateway.example | 502: Bad gateway</title> at Gateway.Example:443/SECRET. Ask https://gateway.example/help, url: https://gateway.example/v1/responses",
                "<title>… | 502: Bad gateway</title> at …. Ask …",
            ),
            (
                "no key for other.example nor localhost, url: http://localhost:8123/v1/responses",
                "no key for other.example nor localhost",
            ),
        ]);
    }

    #[test]
    fn a_certificate_of_another_host_names_neither() {
        all_say(&[
            (
                r#"IO error: invalid peer certificate: certificate not valid for name "gateway.example"; certificate is only valid for DnsName("*.other.example") or IpAddress(127.0.0.1)"#,
                r#"IO error: invalid peer certificate: certificate not valid for name "…"; certificate is only valid for DnsName("*.…") or IpAddress(…)"#,
            ),
            (
                r#"certificate not valid for name "chatgpt.com""#,
                r#"certificate not valid for name "chatgpt.com""#,
            ),
        ]);
    }

    #[test]
    fn letters_of_any_script_may_stand_around_it() {
        all_say(&[
            (
                "连接http://gateway.example/v1/responses。失败, url: http://gateway.example/v1/responses\n完",
                "连接…。失败\n完",
            ),
            (
                "é, url: http://gateway.example/é/SECRET/v1, request id: 7",
                "é, request id: 7",
            ),
            ("字 for url (https://gateway.example/v1)字", "字字"),
        ]);
    }

    /// The official program was never heard to say these; a gateway, or what stands in between,
    /// may.
    #[test]
    fn other_ways_to_say_that_it_was_asked_count_too() {
        all_say(&[
            (
                "failed to refresh models: GET https://gateway.example/SECRET/models?client_version=1 failed",
                "failed to refresh models: GET … failed",
            ),
            (
                "error for URL (https://gateway.example/SECRET/x): no",
                "error: no",
            ),
            (
                "builder error for url https://gateway.example/SECRET/x",
                "builder error for url …",
            ),
            ("bad uri: https://gateway.example/SECRET", "bad uri: …"),
            (
                r#"{ status: 401, url: Some("https://gateway.example/SECRET/x"), cf_ray: None }"#,
                r#"{ status: 401, url: Some("…"), cf_ray: None }"#,
            ),
            (
                r#"{"url": "https://gateway.example/SECRET/x", "endpoint":"https:\/\/gateway.example\/SECRET"}"#,
                r#"{"url": "…", "endpoint":"…"}"#,
            ),
            (r#""https:\\/\\/gateway.example\\/v1\\/SECRET""#, r#""…""#),
            (
                "POST to https://gateway.example/openai/chat?api_key=SECRET failed",
                "POST to … failed",
            ),
            (
                "https://gateway.example/SECRET/chat/completions failed",
                "… failed",
            ),
            (
                "IO error: wss://gateway.example/SECRET closed",
                "IO error: … closed",
            ),
            (
                "proxy socks5h://me:SECRET@proxy.example:1080 refused, not proxy.example",
                "proxy … refused, not …",
            ),
        ]);
    }

    /// None of these addresses says by itself that it is one that was asked.
    #[test]
    fn a_label_counts_in_whichever_case_and_as_the_end_of_a_word() {
        all_say(&[
            (
                "stream error: Connecting to https://gateway.example/SECRET",
                "stream error: Connecting to …",
            ),
            (
                "Reconnecting to https://gateway.example/SECRET, 2 of 5",
                "Reconnecting to …, 2 of 5",
            ),
            (
                "cannot reconnect to https://gateway.example/SECRET",
                "cannot reconnect to …",
            ),
            ("Url: https://gateway.example/SECRET", "Url: …"),
            ("baseUrl: https://gateway.example/SECRET", "baseUrl: …"),
            (
                r#"baseurl: "https://gateway.example/SECRET""#,
                r#"baseurl: "…""#,
            ),
            ("BASE_URL = https://gateway.example/SECRET", "BASE_URL = …"),
            ("请求url: https://gateway.example/SECRET", "请求url: …"),
            (
                "地址url=https://gateway.example/SECRET，请重试",
                "地址url=…，请重试",
            ),
        ]);
    }

    #[test]
    fn a_service_is_known_in_whatever_way_it_is_named() {
        all_say(&[
            (
                "no route [FD00::1]:8443 nor fd00::1, not fd00::12, url: http://[fd00::1]:8443/v1/responses",
                "no route … nor …, not fd00::12",
            ),
            ("a bad banana, url: http://[a]/v1", "a bad banana"),
            (
                "relay:8443 refused, a relay: no, url: http://relay:8443/v1/responses",
                "… refused, a relay: no",
            ),
            (
                "ask api.gateway.example, url: https://gateway.example./v1/responses",
                "ask …",
            ),
            (
                "ask gateway.example or example, url: https://api.gateway.example/v1/responses",
                "ask … or example",
            ),
            (
                "version 0.0.1 at 7.0.0.1, url: http://127.0.0.1:8123/v1/responses",
                "version 0.0.1 at 7.0.0.1",
            ),
            (
                "https://login.example/?next=https%3A%2F%2Fgateway.example%2Fv1%2FSECRET, url: https://gateway.example/v1",
                "https://login.example/?next=https%3A%2F%2F…",
            ),
        ]);
    }

    #[test]
    fn a_host_may_be_named_in_any_script() {
        all_say(&[
            (
                "连不上https://网关.example:8443/v1/responses，请重试",
                "连不上…，请重试",
            ),
            (
                "cannot reach https://api.网关.example/v1/SECRET now: api.网关.example:443",
                "cannot reach … now: …",
            ),
            (
                "error connecting to https://网关.example: refused",
                "error connecting to …: refused",
            ),
            (
                "http://gateway.example:8443连接失败, url: http://gateway.example:8443/v1",
                "…连接失败",
            ),
            // One without a dot may be any word.
            ("网关连接失败, url: http://网关/v1", "网关连接失败"),
        ]);
    }

    #[test]
    fn everything_else_stays_as_it_is() {
        for words in [
            "",
            "stream disconnected before completion: 字 é …\n",
            "failed to start login server: Port 127.0.0.1:1457 is already in use",
            "a colon: and, url: nothing",
            ", url: ",
            " for url (missing close",
            "http:// and https:///v1",
            "Visit https://chatgpt.com/codex/settings/usage to purchase more credits.",
            "See https://platform.openai.com/docs/api-reference/responses, or https://help.openai.com.",
            "Learn more: https://developers.openai.com/codex/concepts/cyber-safety",
            "Create a token at https://github.com/settings/personal-access-tokens",
            "Connect to https://github.com/login/device and enter ABCD-1234",
            "hook failed: curl https://ci.example/check?id=5 returned 500",
        ] {
            assert_eq!(without_address(words), words);
        }
        let helped =
            "See https://platform.openai.com/docs, url: https://api.openai.com/v1/responses";
        assert_eq!(
            without_address(helped),
            "See https://platform.openai.com/docs"
        );
    }

    /// Words of any kind, and long ones in no more than a moment.
    #[test]
    fn no_words_are_too_odd_or_too_long() {
        let parts = [
            "http://",
            ", url: ",
            " for url (",
            "字",
            "@",
            ":",
            "[",
            ")",
            "\"",
            "\\/",
            "DnsName(\"",
            "[::1]",
            "[:22:1]:22:1",
            "网.",
            "%2F",
            "\\\\/",
        ];
        for first in parts {
            for second in parts {
                for third in parts {
                    without_address(&[first, second, third, "a.b/v1", second].concat());
                }
            }
            without_address(&first.repeat(20_000));
            without_address(&format!("{first}a.b").repeat(10_000));
        }
    }

    /// Of odd words too, nothing is left that would go when they are said once more.
    #[test]
    fn odd_words_come_to_rest() {
        let parts = [
            " for url (",
            ", url: \"",
            ", url: ",
            "{\"elicitations\":[{\"url\":\"",
            "\"}]",
            ")",
            "\"",
            ".",
            " ",
            "\\/",
            "@",
            "http://",
            "https://a.b/v1?token=1",
            "a.b/v1",
            "网关.example",
            "登录。",
            "DnsName(\"",
            "[::1]",
        ];
        for first in parts {
            for second in parts {
                for third in parts {
                    let words = [first, second, "https://a.b/v1", third, second, first].concat();
                    for without in [without_address, without_address_in_answer] {
                        let left = without(&words);
                        assert_eq!(without(&left), left, "{words}");
                    }
                }
            }
        }
    }

    #[test]
    fn pages_that_overlap_are_said_once() {
        let words = "https://a.example https://b.example, url: https://c.example";
        let second = words.find("https://b").unwrap();
        let pages = vec![0..second + 5, second..second + 17];
        assert_eq!(
            without(words, Teller::Tool, pages),
            "https://a.example https://b.example"
        );
    }

    #[test]
    fn no_more_names_are_looked_for_than_an_error_says() {
        let hosts = |before: &str, after: &str| {
            let all = (0..=MAX_NAMES).map(|at| format!("{before}a{at:02}.example{after} "));
            all.collect::<String>()
        };
        let words = hosts("http://", "/v1") + &hosts("", "");
        let left = "… ".repeat(2 * MAX_NAMES + 1) + &format!("a{MAX_NAMES}.example ");
        assert_eq!(without_address(&words), left);
        let too_long = "a.".repeat(MAX_NAME_BYTES);
        assert!(first_of([too_long].into_iter()).is_empty());
    }

    /// As long as a line of the relay's or of the program's gets, from a server that means harm.
    #[test]
    fn long_answers_take_no_more_than_a_moment() {
        let many = |one: &dyn Fn(usize) -> String| {
            let mut words = String::new();
            for at in 0.. {
                if words.len() > 2 * 1024 * 1024 {
                    break;
                }
                words += &one(at);
            }
            words
        };
        let asks = |pages: String| format!(r#"{{"elicitations":[{pages}{{}}]}}"#);
        let same = asks(many(&|_| r#"{"url":"https://a.b/?token=1"},"#.to_owned()));
        let other = asks(many(&|at| {
            format!(r#"{{"url":"https://a.b/{at}?token=1"}},"#)
        }));
        for words in [&same, &other] {
            let left = without_address_in_answer(words);
            assert_eq!(left.matches("?token=1").count(), 32);
        }
        for words in [
            many(&|_| r#"{"elicitations":["#.to_owned()),
            many(&|at| format!("http://a{at}.b/v1 ")),
            many(&|at| format!("http://网{at}.b/v1 ")),
            many(&|at| format!("http://[::{at:x}]/v1 ")),
            format!("http://{}/v1", many(&|_| "a.".to_owned())),
        ] {
            for without in [without_address, without_address_in_answer] {
                assert!(!without(&words).contains("/v1"));
            }
        }
    }
}
