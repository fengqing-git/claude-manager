//! What went wrong with a turn. `agy` has no other way to say so than as words of the model's: a
//! step of its own that begins with a sign, and then the turn ends as if it went well. Behind the
//! sign stands the error with what the service answered, or a sentence instead of it: `agy`'s own,
//! or whatever the service had it say. With an address of the account's own the service is whoever
//! is there, in any words (`docs/agy.md`).

use std::collections::BTreeMap;

use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::limits::cut_chars;
use cm_chat_proto::{ProviderTrouble, Timestamp, notice};
use serde_json::Value;

use super::AgyNews;
use crate::conversation::limit::params_of;

const SIGN: &str = "⚠ ";
const MARK: &str = "⚠ agent executor error:";
/// Before the words of a trouble that may be over in a moment. Whoever reads one of these there
/// tries again, so nothing else begins like them.
const LOST: &str = "Connection lost · ";
const BUSY: &str = "Overloaded · ";
/// Sentences of `agy`'s own, and what the desktop knows such a trouble by.
const OUT_OF_REACH: [(&str, &str); 3] = [
    (
        "There was a network issue connecting to the server, please try again.",
        LOST,
    ),
    (
        "The request timed out waiting for a response from the server. Please try again.",
        LOST,
    ),
    (
        "Unable to establish a secure connection due to a TLS certificate error. Check your \
         network proxy or system certificate settings.",
        "SSL certificate error · ",
    ),
];
/// Another, with the error itself behind it: there is no room, or too much was asked in a minute.
const HIGH_TRAFFIC: &str =
    "Our servers are experiencing high traffic right now, please try again in a minute.";
/// A limit that is over by then passes like a service without room. Nobody waits for a longer one.
const PASSING_S: u64 = 5 * 60;
/// What `agy` was doing: said before every error of the service.
const DOING: &str = "generating and executing:";
/// The service's own words, as far as they are shown.
const MAX_WORDS: usize = 2000;

const KEY_WORDS: [&str; 7] = [
    "api key not valid",
    "api_key_invalid",
    "invalid api key",
    "incorrect api key",
    "api key expired",
    "api key not found",
    "invalid token",
];
const QUOTA_WORDS: [&str; 14] = [
    "resource_exhausted",
    "insufficient_quota",
    "insufficient_user_quota",
    "exceeded your current quota",
    "insufficient balance",
    "额度不足",
    "exhausted your quota",
    "exhausted your capacity",
    "quota will reset",
    "quota reached",
    "reached your quota",
    "credits balance is too low",
    "out of prepaid ai credits",
    "prepaid balance is insufficient",
];
/// Where no status says that it is about who is signed in.
const SIGN_IN_WORDS: [&str; 7] = [
    "oauth",
    "authentication credentials",
    "not signed in",
    "not logged in",
    "sign in again",
    "log in again",
    "log back in",
];

/// Said where the answers of the service could not be read, time after time.
const UNREADABLE_WORDS: &str =
    "服务回的内容格式不对，连着几次都没能读出来。已经停下来，免得一直花额度。";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The service was switched off for whoever is signed in.
    Suspended {
        appeal_page: Option<String>,
    },
    KeyRefused,
    SignedOut,
    /// Used up; for so many seconds, where that was said.
    Quota {
        retry_after: Option<u64>,
    },
    /// `agy` asked again and again for an answer it could make nothing of.
    Unreadable,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) kind: Kind,
    /// The service's own.
    pub(crate) words: String,
    /// The models whose limit it is about, where it is about one.
    group: Option<&'static str>,
}

/// The models that share their limits with `model`, by the words the account's page has for them.
fn group_of(model: &str) -> &'static str {
    if model.starts_with("gemini") {
        "gemini"
    } else {
        "other"
    }
}

/// Whether a step's words, just as they came, may be an error instead: only what comes after them
/// tells ([`super::conversation`]), as the model may quote one. Its own do not begin with a line
/// break.
pub(crate) fn is_marked(words: &str) -> bool {
    let said = words.strip_prefix('\n').filter(|_| words.ends_with('\n'));
    said.is_some_and(|said| said.starts_with(SIGN)) || words.trim_start().starts_with(MARK)
}

/// The same, while more of the words may come.
pub(crate) fn may_be_marked(words: &str) -> bool {
    let begun = words.trim_start();
    is_marked(words) || (!begun.is_empty() && MARK.starts_with(begun))
}

/// Words that nobody here knows, as they came.
fn as_they_came(words: &str) -> String {
    let begins = |known: &str| {
        let known = known.trim_end_matches(" · ");
        let start = words.get(..known.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(known))
    };
    if begins(LOST) || begins(BUSY) {
        return format!("{SIGN}{words}");
    }
    words.to_owned()
}

impl Failure {
    pub(crate) fn read(marked: &str) -> Self {
        let whole = marked.trim();
        if let Some(said) = whole
            .strip_prefix(SIGN)
            .filter(|_| !whole.starts_with(MARK))
        {
            return Self::told(said);
        }
        let whole = whole.strip_prefix(MARK).unwrap_or(whole).trim();
        let error = ServiceError::read(whole.strip_prefix(DOING).unwrap_or(whole).trim());
        let kind = error.kind(whole);
        let words = match (&kind, error.status) {
            (Kind::Other, Some(status @ 500..=599)) => {
                // By these words the desktop knows a service that is down or overloaded.
                format!("API Error: {status} · {}", error.message)
            }
            (Kind::Other, _) if error.message.is_empty() => String::new(),
            // Nobody knows it: as it is.
            (Kind::Other, _) => as_they_came(whole),
            _ => error.message,
        };
        Self::new(kind, &words)
    }

    /// By a sentence instead of the error: there is no status, and any words may stand in it.
    fn told(said: &str) -> Self {
        let words = in_one_line(said);
        let has = |some: &[&str]| some.iter().any(|one| words.contains(one));
        if let Some(suspended) = suspended_in(said) {
            return Self::new(suspended, said);
        }
        // The error behind it may be about a limit, for a moment or for hours.
        if said.starts_with(HIGH_TRAFFIC) {
            let is_limit = has(&["exhausted your capacity", "exhausted your quota"]);
            let longest = waits_in(said).max();
            let retry_after = longest.filter(|wait| is_limit && *wait > PASSING_S);
            return match retry_after {
                Some(_) => Self::new(Kind::Quota { retry_after }, said),
                None => Self::new(Kind::Other, &format!("{BUSY}{said}")),
            };
        }
        if has(&SIGN_IN_WORDS) {
            return Self::new(Kind::SignedOut, said);
        }
        if has(&KEY_WORDS) {
            return Self::new(Kind::KeyRefused, said);
        }
        if has(&QUOTA_WORDS) {
            let retry_after = retry_after(said);
            return Self::new(Kind::Quota { retry_after }, said);
        }
        let mut known = OUT_OF_REACH.iter();
        let is_full =
            said.starts_with("No capacity available for model ") && said.contains(" on the server");
        let words = match known.find(|(whole, _)| *whole == said) {
            Some((_, before)) => format!("{before}{said}"),
            None if is_full => format!("{BUSY}{said}"),
            None => as_they_came(said),
        };
        Self::new(Kind::Other, &words)
    }

    /// `agy` answered a prompt itself with an error.
    pub(crate) fn refused(refused: super::wire::Refused<'_>) -> Self {
        if refused.is_signed_out() {
            return Self::new(Kind::SignedOut, refused.message);
        }
        Self::read(refused.message)
    }

    pub(crate) fn unreadable() -> Self {
        Self::new(Kind::Unreadable, UNREADABLE_WORDS)
    }

    /// The turn ended for a reason nobody here knows, by `agy`'s name for it.
    pub(crate) fn other(reason: &str) -> Self {
        Self::new(Kind::Other, reason)
    }

    fn new(kind: Kind, words: &str) -> Self {
        Self {
            kind,
            words: cut_chars(words, MAX_WORDS).to_owned(),
            group: None,
        }
    }

    /// The turn ran on `model`.
    pub(crate) fn on_model(mut self, model: Option<&str>) -> Self {
        if matches!(self.kind, Kind::Quota { .. }) {
            self.group = model.map(group_of);
        }
        self
    }

    /// Whatever waits would fail as well.
    pub(crate) fn holds_the_rest(&self) -> bool {
        self.kind != Kind::Other
    }

    pub(crate) fn limit(&self, now: Timestamp) -> Option<DesktopUsageLimit> {
        let Kind::Quota { retry_after } = &self.kind else {
            return None;
        };
        let millis =
            retry_after.and_then(|seconds| i64::try_from(seconds.saturating_mul(1000)).ok());
        let resets_at = millis.and_then(|millis| {
            Timestamp::from_millisecond(now.as_millisecond().saturating_add(millis)).ok()
        });
        Some(DesktopUsageLimit {
            window: None,
            resets_at,
        })
    }

    /// Of the notice that tells it ([`notice::TURN_ERROR`]).
    pub(crate) fn params(&self, now: Timestamp) -> BTreeMap<String, String> {
        let mut params = BTreeMap::from([(notice::DETAIL.to_owned(), self.words.clone())]);
        params.extend(self.limit(now).iter().flat_map(params_of));
        let group = self
            .group
            .map(|group| (notice::GROUP.to_owned(), group.to_owned()));
        params.extend(group);
        let kind = match &self.kind {
            Kind::Suspended { .. } => notice::SUSPENDED,
            Kind::KeyRefused => notice::KEY_REFUSED,
            Kind::SignedOut => notice::SIGNED_OUT,
            Kind::Unreadable => notice::KEPT_RETRYING,
            Kind::Quota { .. } | Kind::Other => return params,
        };
        params.insert(notice::KIND.to_owned(), kind.to_owned());
        if let Kind::Suspended {
            appeal_page: Some(page),
        } = &self.kind
        {
            params.insert(notice::PAGE.to_owned(), page.clone());
        }
        params
    }

    /// Why no conversation of the account would go on until the person does something. A used-up
    /// limit is over by itself, and may be one model's alone.
    pub(crate) fn trouble(&self) -> Option<ProviderTrouble> {
        match &self.kind {
            Kind::Suspended { .. } => Some(ProviderTrouble::Suspended),
            Kind::KeyRefused => Some(ProviderTrouble::KeyRefused),
            Kind::SignedOut => Some(ProviderTrouble::SignInEnded),
            Kind::Quota { .. } | Kind::Unreadable | Kind::Other => None,
        }
    }

    /// What it says of the account, for its page.
    pub(crate) fn news(&self) -> Option<AgyNews> {
        let words = self.words.clone();
        match &self.kind {
            Kind::Suspended { appeal_page } => Some(AgyNews::Suspended {
                words,
                appeal_page: appeal_page.clone(),
            }),
            Kind::KeyRefused => Some(AgyNews::KeyRefused { words }),
            Kind::SignedOut => Some(AgyNews::SignedOut),
            Kind::Quota { retry_after } => Some(AgyNews::QuotaReached {
                words,
                group: self.group.map(str::to_owned),
                retry_after: *retry_after,
            }),
            Kind::Unreadable | Kind::Other => None,
        }
    }
}

/// Google switched the service off for whoever is signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgySuspension {
    /// Its own sentence, whole.
    pub words: String,
    pub appeal_page: Option<String>,
}

/// Whether `said` is that, wherever it was heard: in a turn, as somebody signs in, or as the
/// account is looked at.
pub fn suspension_in(said: &str) -> Option<AgySuspension> {
    let Failure { kind, words, .. } = Failure::read(said);
    match kind {
        Kind::Suspended { appeal_page } => Some(AgySuspension { words, appeal_page }),
        _ => None,
    }
}

/// `Error 429, Message: …, Status: RESOURCE_EXHAUSTED, Details: […]`, as far as it is one.
#[derive(Debug)]
struct ServiceError {
    status: Option<u16>,
    message: String,
}

impl ServiceError {
    fn read(said: &str) -> Self {
        let status = said
            .strip_prefix("Error ")
            .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|digits| digits.parse().ok());
        let message = match said.split_once("Message: ") {
            Some((_, rest)) if status.is_some() => {
                let end = rest.rfind(", Status: ").unwrap_or(rest.len());
                rest[..end].trim()
            }
            _ => said,
        };
        Self {
            status,
            message: said_in(message).unwrap_or_else(|| message.to_owned()),
        }
    }

    fn kind(&self, whole: &str) -> Kind {
        let said = in_one_line(whole);
        let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
        // Google names its terms as well where too much comes from one address.
        if self.status != Some(429)
            && let Some(suspended) = suspended_in(whole)
        {
            return suspended;
        }
        let quota = Kind::Quota {
            retry_after: retry_after(whole),
        };
        match self.status {
            Some(429 | 402) => quota,
            Some(401) if has(&["oauth", "authentication credentials", "log in", "sign in"]) => {
                Kind::SignedOut
            }
            Some(401) => Kind::KeyRefused,
            Some(400..=499) if has(&KEY_WORDS) => Kind::KeyRefused,
            Some(400..=499) if has(&QUOTA_WORDS) => quota,
            _ => Kind::Other,
        }
    }
}

/// In small letters, and as a terminal breaks its lines, too.
fn in_one_line(said: &str) -> String {
    let words: Vec<_> = said.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

fn suspended_in(said: &str) -> Option<Kind> {
    let words = in_one_line(said);
    let has = |some: &[&str]| some.iter().any(|one| words.contains(one));
    let is_of_account = has(&["terms of service"]) && has(&["account"]);
    let is_off = has(&["disabled", "suspended", "violation"]) && !has(&["unusual traffic"]);
    (is_of_account && is_off).then(|| Kind::Suspended {
        appeal_page: address_in(said),
    })
}

/// The words inside a message that is the raw answer of a service.
fn said_in(message: &str) -> Option<String> {
    let answer: Value = serde_json::from_str(message).ok()?;
    let error = answer.get("error").unwrap_or(&answer);
    let said = error.get("message").or(Some(error))?.as_str()?.trim();
    (!said.is_empty()).then(|| said.to_owned())
}

fn address_in(said: &str) -> Option<String> {
    let at = said.find("https://")?;
    let is_part = |c: char| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>' | ')' | ']');
    let end = said[at..].find(|c| !is_part(c));
    let address = &said[at..end.map_or(said.len(), |end| at + end)];
    Some(address.trim_end_matches(['.', ',', ';']).to_owned())
}

fn retry_after(said: &str) -> Option<u64> {
    waits_in(said).next()
}

/// `retryDelay:34.5s`, `Please retry in 34.5s.` and `will reset after 1h0m0s.`, in whole seconds.
fn waits_in(said: &str) -> impl Iterator<Item = u64> {
    let words = ["retryDelay:", "retry in ", "reset after "].into_iter();
    words.filter_map(move |word| {
        let rest = said.split_once(word)?.1.trim_start_matches([' ', '"']);
        seconds_in(rest)
    })
}

/// Of a time at the start of `said`, as Go writes it: `1h2m3.5s`, down to the seconds.
fn seconds_in(said: &str) -> Option<u64> {
    let mut rest = said;
    let mut seconds = 0_u64;
    for (unit, worth) in [('h', 3600), ('m', 60)] {
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
        if let Some(after) = rest[end..].strip_prefix(unit)
            && let Ok(count) = rest[..end].parse::<u64>()
        {
            seconds = seconds.saturating_add(count.saturating_mul(worth));
            rest = after;
        }
    }
    let is_number = |c: char| c.is_ascii_digit() || c == '.';
    let end = rest.find(|c| !is_number(c))?;
    if !rest[end..].starts_with('s') {
        return None;
    }
    let (whole, part) = rest[..end].split_once('.').unwrap_or((&rest[..end], ""));
    let has_part = part.bytes().any(|digit| digit != b'0');
    let whole = whole.parse::<u64>().ok()?.saturating_add(has_part.into());
    Some(seconds.saturating_add(whole))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn read(said: &str) -> Failure {
        let marked = format!("\n{MARK} {DOING} {said}\n");
        assert!(is_marked(&marked));
        Failure::read(&marked)
    }

    fn failure(kind: Kind, words: &str) -> Failure {
        Failure::new(kind, words)
    }

    #[test]
    fn a_used_up_limit_names_the_models_it_is_about() {
        let said = "Error 429, Message: used up, Status: RESOURCE_EXHAUSTED, Details: []";
        let group = |model| {
            let failure = read(said).on_model(model);
            let Some(AgyNews::QuotaReached { group, .. }) = failure.news() else {
                panic!("no news");
            };
            let params = failure.params(Timestamp::UNIX_EPOCH);
            assert_eq!(params.get(notice::GROUP), group.as_ref());
            group
        };
        assert_eq!(group(Some("gemini-4-neon")).as_deref(), Some("gemini"));
        assert_eq!(group(Some("some-model")).as_deref(), Some("other"));
        assert_eq!(group(None), None);
        let other = read("Error 400, Message: no, Status: INVALID_ARGUMENT, Details: []");
        assert_eq!(other.on_model(Some("gemini-4-neon")).group, None);
    }

    #[test]
    fn the_sentence_of_a_suspended_account_stays_whole() {
        let words =
            "This service has been disabled in this account for violation of Terms of Service.";
        let said = format!("Error 403, Message: {words}, Status: PERMISSION_DENIED, Details: []");
        assert_eq!(
            read(&said),
            failure(Kind::Suspended { appeal_page: None }, words)
        );
        let words = format!("{words} To appeal: https://example.com/appeal?id=1.");
        let said = format!("Error 403, Message: {words}, Status: PERMISSION_DENIED, Details: []");
        let read = read(&said);
        assert_eq!(read.words, words);
        assert_eq!(
            read.params(Timestamp::UNIX_EPOCH),
            BTreeMap::from([
                ("detail".to_owned(), words),
                ("kind".to_owned(), "suspended".to_owned()),
                (
                    "page".to_owned(),
                    "https://example.com/appeal?id=1".to_owned()
                ),
            ])
        );
    }

    /// As people have posted it, and as a terminal shows it.
    #[test]
    fn a_suspended_account_is_known_as_somebody_signs_in() {
        let words = "Eligibility check failed: PERMISSION_DENIED (code 403): This service has been \
                     disabled in this account for violation of Terms of Service. Please submit an \
                     appeal to continue using this product.";
        let expected = AgySuspension {
            words: words.to_owned(),
            appeal_page: None,
        };
        assert_eq!(suspension_in(words), Some(expected));
        let broken = words.replace("Terms of", "Terms\nof");
        assert!(suspension_in(&broken).is_some());
    }

    /// Many behind one address, such as that of a VPN.
    #[test]
    fn too_much_from_one_address_is_no_suspended_account() {
        let page = "Our systems have detected unusual traffic from your computer network. This \
                    page appears when Google automatically detects requests coming from your \
                    computer network which appear to be in violation of the <a>Terms of \
                    Service</a>. The block will expire shortly after those requests stop.";
        for said in [
            page.to_owned(),
            format!("googleapi: got HTTP response code 429 with body: {page}"),
            format!("oauth2: cannot fetch token of the account: 429 Too Many Requests: {page}"),
        ] {
            assert_eq!(suspension_in(&said), None, "{said}");
        }
        let said =
            format!("Error 429, Message: {page}, Status: 429 Too Many Requests, Details: []");
        assert_eq!(read(&said).kind, Kind::Quota { retry_after: None });
        for said in [
            "Verify your account to continue. See the Terms of Service.",
            "This request is in violation of the Terms of Service.",
        ] {
            assert_eq!(suspension_in(said), None, "{said}");
        }
    }

    #[test]
    fn a_used_up_quota_says_when_it_is_over() {
        let words = "You exceeded your current quota, please check your plan and billing details.";
        let said = format!(
            "Error 429, Message: {words}, Status: RESOURCE_EXHAUSTED, \
             Details: [map[@type:type.googleapis.com/google.rpc.RetryInfo retryDelay:3600s]]"
        );
        let failure = read(&said);
        assert_eq!(failure.words, words);
        let limit = failure.limit(Timestamp::UNIX_EPOCH).expect("a limit");
        assert_eq!(limit.resets_at.map(|at| at.as_second()), Some(3600));
        for (said, seconds) in [
            (
                "Error 429, Message: Please retry in 34.07s., Status: X",
                Some(35),
            ),
            ("Error 429, Message: Later., Status: X", None),
            ("Error 429, Message: retry in 5 minutes, Status: X", None),
            ("Error 402, Message: Insufficient balance, Status: X", None),
            (
                "Error 403, Message: {\"error\":{\"message\":\"用户额度不足\"}}, Status: 403 Forbidden",
                None,
            ),
        ] {
            let retry_after = seconds;
            assert_eq!(read(said).kind, Kind::Quota { retry_after }, "{said}");
        }
    }

    #[test]
    fn a_key_nobody_takes_is_told_from_a_sign_in_that_ran_out() {
        for (said, words) in [
            (
                "Error 400, Message: API key not valid. Please pass a valid API key., \
                 Status: INVALID_ARGUMENT, Details: []",
                "API key not valid. Please pass a valid API key.",
            ),
            (
                "Error 401, Message: {\"error\":{\"code\":\"\",\"message\":\"Invalid token \
                 (request id: 1)\",\"type\":\"new_api_error\"}}, Status: 401 Unauthorized, Details: []",
                "Invalid token (request id: 1)",
            ),
        ] {
            assert_eq!(read(said), failure(Kind::KeyRefused, words));
        }
        let said = "Error 401, Message: Request had invalid authentication credentials. Expected \
                    OAuth 2 access token., Status: UNAUTHENTICATED, Details: []";
        assert_eq!(read(said).kind, Kind::SignedOut);
    }

    #[test]
    fn whatever_nobody_knows_is_shown_as_it_came() {
        let odd = "Error 418, Message: I am a teapot, Status: 418, Details: []";
        assert_eq!(read(odd), failure(Kind::Other, &format!("{DOING} {odd}")));
        let lines = "A response attempt was discarded\nOutput retries exhausted after 4 attempts";
        assert_eq!(
            read(lines),
            failure(Kind::Other, &format!("{DOING} {lines}"))
        );
        // What the service answered is quoted there, and says nothing of the account.
        let inside = "mapToStruct: error unmarshalling {\"text\":\"401 invalid token\"}";
        assert_eq!(read(inside).kind, Kind::Other);
        let down = "Error 503, Message: The model is overloaded., Status: UNAVAILABLE, Details: []";
        assert_eq!(
            read(down),
            failure(Kind::Other, "API Error: 503 · The model is overloaded.")
        );
        assert_eq!(read("").words, "");
    }

    #[test]
    fn only_a_step_that_agy_says_itself_may_be_an_error() {
        for words in [
            "\n⚠ Verification Required\n",
            "\n⚠ One line.\n\nAnd another.\n",
            "⚠ agent executor error: x",
        ] {
            assert!(is_marked(words) && may_be_marked(words), "{words:?}");
        }
        for words in [
            "",
            "It printed ⚠ agent executor error: x",
            "agent executor error: x",
            // As the model says it.
            "⚠ Verification Required\n",
            "⚠ Verification Required",
            "\n\n⚠ Verification Required\n",
            "\n⚠ Verification Required",
            "It says:\n⚠ Verification Required\n",
        ] {
            assert!(!is_marked(words), "{words:?}");
        }
    }

    fn told(said: &str) -> Failure {
        let marked = format!("\n⚠ {said}\n");
        assert!(is_marked(&marked), "{said}");
        Failure::read(&marked)
    }

    #[test]
    fn a_sentence_instead_of_the_error_is_known_by_its_words() {
        let used_up = |retry_after| Kind::Quota { retry_after };
        for (said, kind) in [
            (
                "You have exhausted your quota on this model.",
                used_up(None),
            ),
            (
                "You have exhausted your capacity on this model. Your quota will reset after \
                 1h0m0s.",
                used_up(Some(3600)),
            ),
            (
                "Your AI credits balance is too low to continue.",
                used_up(None),
            ),
            (
                "Your organization is out of prepaid AI credits. Contact your administrator to add \
                 more credits.",
                used_up(None),
            ),
            (
                "API key not valid. Please pass a valid API key.",
                Kind::KeyRefused,
            ),
            (
                "Request had invalid authentication credentials. Expected OAuth 2 access token.",
                Kind::SignedOut,
            ),
            ("Verification Required", Kind::Other),
            (
                "This feature is not available in your location.",
                Kind::Other,
            ),
            ("Sign in with another account to use this.", Kind::Other),
        ] {
            assert_eq!(told(said), failure(kind, said));
        }
        let suspended = "This service has been disabled in this account for violation of Terms of \
                         Service. Please submit an appeal to continue using this product.\n\n\
                         Submit Appeal: https://example.com/appeal";
        let appeal_page = Some("https://example.com/appeal".to_owned());
        assert_eq!(
            told(suspended),
            failure(Kind::Suspended { appeal_page }, suspended)
        );
    }

    /// By what stands before the words others know that they may try again.
    #[test]
    fn only_what_may_pass_begins_like_it() {
        let quota =
            "You have exhausted your capacity on this model. Your quota will reset after 5s.";
        let behind = format!("{HIGH_TRAFFIC} (agent executor error: Error 429, Message: {quota})");
        for (said, before) in [
            (OUT_OF_REACH[0].0, LOST),
            (OUT_OF_REACH[1].0, LOST),
            (OUT_OF_REACH[2].0, "SSL certificate error · "),
            (HIGH_TRAFFIC, BUSY),
            (behind.as_str(), BUSY),
            ("No capacity available for model x on the server", BUSY),
        ] {
            assert_eq!(told(said), failure(Kind::Other, &format!("{before}{said}")));
        }
        for said in [
            "Overloaded · come back later",
            "overloaded",
            "Connection lost · x",
        ] {
            let shown = format!("⚠ {said}");
            assert_eq!(told(said), failure(Kind::Other, &shown));
            let marked = Failure::read(&format!("{MARK} {said}"));
            assert_eq!(marked, failure(Kind::Other, &shown));
        }
        for said in [
            OUT_OF_REACH[0].0.trim_end_matches('.'),
            "No capacity available for models",
        ] {
            assert_eq!(told(said), failure(Kind::Other, said));
        }
    }

    #[test]
    fn a_limit_of_minutes_passes_and_one_of_hours_does_not() {
        let limited = "Error 429, Message: You have exhausted your capacity on this model.";
        let full = "Error 429, Message: No capacity available for model x on the server";
        for (error, wait, retry_after) in [
            (limited, "Your quota will reset after 30s.", None),
            (limited, "Your quota will reset after 5m0s.", None),
            (limited, "Your quota will reset after 5m1s.", Some(301)),
            (limited, "[map[retryDelay:3600.5s]]", Some(3601)),
            (limited, "Retry later, or retry in 400s.", Some(400)),
            (
                limited,
                "[map[retryDelay:2s]] It will reset after 1h0m0s.",
                Some(3600),
            ),
            (limited, "Your quota will reset some day.", None),
            (
                full,
                "[map[reason:MODEL_CAPACITY_EXHAUSTED] map[retryDelay:3600s]]",
                None,
            ),
        ] {
            let said = format!("{HIGH_TRAFFIC} (agent executor error: {error} {wait})");
            let expected = match retry_after {
                Some(_) => failure(Kind::Quota { retry_after }, &said),
                None => failure(Kind::Other, &format!("{BUSY}{said}")),
            };
            assert_eq!(told(&said), expected);
        }
    }

    #[test]
    fn a_time_is_read_as_go_writes_it() {
        for (said, seconds) in [
            ("3600s", Some(3600)),
            ("1h0m0s.", Some(3600)),
            ("167h59m59s", Some(604_799)),
            ("4m5.2s,", Some(246)),
            ("0.3s", Some(1)),
            ("300ms", None),
            ("5 minutes", None),
            ("later", None),
            ("", None),
        ] {
            assert_eq!(seconds_in(said), seconds, "{said}");
        }
    }
}
