//! One look at an account's Codex: who is signed in, how much of the quota is used, and which
//! models there are, each as the official program says. What it says names somebody, so nothing
//! of it is logged.

use std::time::Duration;

use cm_proto::{ApiError, CodexSignIn, ErrorCode};
use serde_json::{Value, json};
use tokio::time::timeout;

use super::line::said;
use super::link::{Link, Unanswered};
use super::reading::{self, Held, Limits, Models};

/// `model/list` has a dozen models on one page.
const MAX_PAGES: usize = 10;
/// Codex answers from its own files in milliseconds, unless it asks OpenAI first: somebody who
/// wants to sign in does not wait for that.
const AT_ONCE: Duration = Duration::from_secs(3);

/// How Codex begins when its settings are what is wrong.
const UNREADABLE: [&str; 3] = [
    "failed to read configuration layers",
    "invalid configuration",
    "failed to resolve feature override precedence",
];

/// Why somebody looks, which decides how far an answer is believed and what is asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Cause {
    /// OpenAI just refused the sign-in: it is to be renewed, which tells whether it ended.
    pub(super) is_doubted: bool,
    /// Somebody just signed in: one that had ended before has not any more.
    pub(super) is_fresh: bool,
    /// The quota was used, or is only to be read again: the models are left out.
    pub(super) is_brief: bool,
}

impl Cause {
    /// Of one look that does for both.
    pub(super) fn and(self, other: Self) -> Self {
        Self {
            is_doubted: self.is_doubted || other.is_doubted,
            is_fresh: self.is_fresh || other.is_fresh,
            is_brief: self.is_brief && other.is_brief,
        }
    }
}

/// What one look came to.
#[derive(Default)]
pub(super) struct Found {
    /// `None` when Codex cannot tell now, as without a network: what was seen before stays.
    pub(super) sign_in: Option<CodexSignIn>,
    /// Whether Codex can read its settings, without which it opens no conversation; `None` where
    /// it did not say.
    pub(super) settings: Option<Result<(), ApiError>>,
    /// `None` unless OpenAI said it.
    pub(super) limits: Option<Limits>,
    pub(super) models: Option<Models>,
}

/// Looks at everything; `before` is who was signed in as last seen.
pub(super) async fn look(link: &Link, before: &CodexSignIn, cause: Cause) -> Found {
    let offered = async {
        if cause.is_brief {
            None
        } else {
            models(link).await
        }
    };
    let (mut found, models) = tokio::join!(sign_in_and_limits(link, cause), offered);
    found.models = models;
    // A service that has just begun may still name somebody whose sign-in ended: only that
    // OpenAI answers to it says that it works again.
    let is_believed = cause.is_fresh || found.limits.is_some();
    if !is_believed && has_ended_for(before, found.sign_in.as_ref()) {
        found.sign_in = None;
    }
    found
}

async fn sign_in_and_limits(link: &Link, cause: Cause) -> Found {
    let settings = settings(link).await;
    let mut sign_in = who_by(link, cause.is_doubted, &settings).await;
    let mut limits = None;
    if is_on_a_plan(sign_in.as_ref()) {
        let mut read = read_limits(link).await;
        if matches!(read, Err(NoLimits::Refused)) {
            if !cause.is_doubted {
                sign_in = who_by(link, true, &settings).await;
            }
            if is_on_a_plan(sign_in.as_ref()) {
                read = read_limits(link).await;
            }
        }
        limits = read.unwrap_or_default();
    }
    Found {
        sign_in,
        settings: match settings {
            Ok(_) => Some(Ok(())),
            Err(why) => why.map(Err),
        },
        limits,
        models: None,
    }
}

/// Who is signed in, or was until OpenAI would not renew it; `None` when Codex cannot tell now.
/// With `renews`, Codex has the sign-in renewed first.
pub(super) async fn who(link: &Link, renews: bool) -> Option<CodexSignIn> {
    who_by(link, renews, &settings(link).await).await
}

/// Where what somebody signs in with would go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Destination {
    /// Or nobody knows.
    OpenAi,
    /// To another address, by the settings.
    Elsewhere,
    /// To a service of the settings' own, which works without any sign-in.
    OwnService,
}

/// As things are now, where Codex says so at once.
pub(super) async fn destination(link: &Link) -> Destination {
    let account = link.ask("account/read", json!({ "refreshToken": false }));
    let (settings, account, holds) = tokio::join!(
        timeout(AT_ONCE, settings(link)),
        timeout(AT_ONCE, account),
        timeout(AT_ONCE, holds_sign_in(link)),
    );
    let account = account.ok().and_then(Result::ok);
    let sign_in = account.as_ref().and_then(reading::sign_in);
    let held = match held(sign_in.as_ref()) {
        Held::Other if holds == Ok(Some(false)) => Held::Nothing,
        held => held,
    };
    // Settings that nobody could read name nothing.
    let settings = settings.ok().and_then(Result::ok).unwrap_or_default();
    if sign_in == Some(reading::OWN_SERVICE) || reading::is_own_service(&settings, held) {
        Destination::OwnService
    } else if reading::is_sent_elsewhere(&settings) {
        Destination::Elsewhere
    } else {
        Destination::OpenAi
    }
}

/// By who is signed in, which does not say that nobody ever was.
fn held(sign_in: Option<&CodexSignIn>) -> Held {
    match sign_in {
        Some(CodexSignIn::SignedIn { is_key: true, .. }) => Held::Key,
        _ => Held::Other,
    }
}

/// Whether Codex keeps a sign-in, ended or not; `None` when it does not say.
async fn holds_sign_in(link: &Link) -> Option<bool> {
    // Without these two it would answer with a token.
    let asked = json!({ "includeToken": false, "refreshToken": false });
    let status = link.ask("getAuthStatus", asked).await.ok()?;
    reading::holds_sign_in(&status)
}

/// What Codex's settings say; where it cannot read them, why, as far as it says so.
type Settings = Result<Value, Option<ApiError>>;

async fn settings(link: &Link) -> Settings {
    let asked = json!({ "includeLayers": false });
    let answer = link.ask("config/read", asked).await;
    answer.map_err(|unanswered| match unanswered {
        Unanswered::Refused(error) => broken(&error),
        Unanswered::Gone => None,
    })
}

/// What a workspace sets for its members comes over the network: no file is broken without it.
fn broken(error: &Value) -> Option<ApiError> {
    let said = said(error);
    let is_unreadable = UNREADABLE.iter().any(|words| said.starts_with(words));
    (is_unreadable && !said.contains("cloud config")).then(|| {
        let words = "Codex could not read its settings";
        ApiError::new(ErrorCode::CodexSettingsBroken, words).with_param("reason", said)
    })
}

async fn who_by(link: &Link, renews: bool, settings: &Settings) -> Option<CodexSignIn> {
    let mut answer = link
        .ask("account/read", json!({ "refreshToken": renews }))
        .await;
    if matches!(answer, Err(Unanswered::Refused(_))) {
        // One that has just begun finds out by this that the sign-in ended, and says so only
        // the next time.
        answer = link.ask("account/read", json!({})).await;
    }
    let sign_in = reading::sign_in(&answer.ok()?)?;
    let is_own_service =
        |held| matches!(settings, Ok(settings) if reading::is_own_service(settings, held));
    match settings {
        _ if is_own_service(held(Some(&sign_in))) => return Some(reading::OWN_SERVICE),
        _ if sign_in != CodexSignIn::SignedOut => return Some(sign_in),
        // It goes by none of them then, and they may well name a service that needs no sign-in.
        Err(Some(_)) => return None,
        _ => {}
    }
    Some(if holds_sign_in(link).await? {
        CodexSignIn::Ended { email: None }
    } else if is_own_service(Held::Nothing) {
        reading::OWN_SERVICE
    } else {
        CodexSignIn::SignedOut
    })
}

/// Why the quota was not read.
pub(super) enum NoLimits {
    /// OpenAI does not take the sign-in.
    Refused,
    /// Nobody said.
    Unsaid,
}

/// How much of the quota is used; `None` where the answer has no limits of the account's own.
pub(super) async fn read_limits(link: &Link) -> Result<Option<Limits>, NoLimits> {
    let asked = json!({ "excludeResetCreditDetails": true });
    match link.ask("account/rateLimits/read", asked).await {
        Ok(answer) => Ok(Limits::read(&answer)),
        Err(Unanswered::Refused(error)) if says_unauthorized(&error) => Err(NoLimits::Refused),
        Err(_) => Err(NoLimits::Unsaid),
    }
}

async fn models(link: &Link) -> Option<Models> {
    let mut pages: Vec<Value> = Vec::new();
    loop {
        let cursor = pages.last().and_then(reading::next_cursor);
        if pages.len() == MAX_PAGES || (cursor.is_none() && !pages.is_empty()) {
            break;
        }
        let asked = cursor.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        // A part of them would read as if the others were gone.
        pages.push(link.ask("model/list", asked).await.ok()?);
    }
    reading::models(&pages)
}

/// Whether an error of the official program passes on that OpenAI knows no such sign-in.
fn says_unauthorized(error: &Value) -> bool {
    let words = error["message"].as_str().unwrap_or_default();
    words.contains("401 Unauthorized")
}

fn is_on_a_plan(sign_in: Option<&CodexSignIn>) -> bool {
    matches!(sign_in, Some(CodexSignIn::SignedIn { is_key: false, .. }))
}

/// Whether `now` names whom `before` says has ended.
fn has_ended_for(before: &CodexSignIn, now: Option<&CodexSignIn>) -> bool {
    match (before, now) {
        (
            CodexSignIn::Ended { email: before },
            Some(CodexSignIn::SignedIn {
                email,
                is_key: false,
                ..
            }),
        ) => before == email,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use tokio::sync::{broadcast, mpsc};
    use tokio::time::Instant;

    use super::super::link::testing::{Asked, scripted};
    use super::*;
    use crate::mcp::GuestPipe;

    const UNREAD: CodexSignIn = CodexSignIn::Unread;

    /// The answers of the official program 0.180.0, with a made-up person.
    fn signed_in() -> Value {
        json!({
            "account": {
                "type": "chatgpt", "email": "zoe@example.com", "planType": "plus",
                "workspaceName": null,
            },
            "userId": "user-made-up",
            "requiresOpenaiAuth": true,
            "workspaceRouting": null,
        })
    }

    fn nobody() -> Value {
        json!({
            "account": null, "userId": null, "requiresOpenaiAuth": true, "workspaceRouting": null,
        })
    }

    fn keeps(what: Value) -> Value {
        json!({ "authMethod": what, "authToken": null, "requiresOpenaiAuth": true })
    }

    fn limits() -> Value {
        json!({ "rateLimits": {
            "limitId": "codex", "limitName": null, "secondary": null, "credits": null,
            "primary": { "usedPercent": 44, "windowDurationMins": 300, "resetsAt": 1_798_049_730 },
            "planType": "plus", "rateLimitReachedType": null,
        }})
    }

    fn page(models: &[&str], next: Option<&str>) -> Value {
        let models: Vec<Value> = models
            .iter()
            .map(|model| json!({ "id": model, "model": model, "displayName": model, "hidden": false }))
            .collect();
        json!({ "data": models, "nextCursor": next })
    }

    fn refusal(message: &str) -> Result<Value, Value> {
        Err(json!({ "code": -32603, "message": message }))
    }

    fn unauthorized() -> Result<Value, Value> {
        refusal(
            "failed to fetch codex rate limits: GET https://example.com/usage failed: \
             401 Unauthorized; content-type=application/json; body={}",
        )
    }

    fn zoe() -> CodexSignIn {
        CodexSignIn::SignedIn {
            email: Some("zoe@example.com".into()),
            plan: Some("plus".into()),
            is_key: false,
            is_own_service: false,
        }
    }

    fn ended() -> CodexSignIn {
        CodexSignIn::Ended {
            email: Some("zoe@example.com".into()),
        }
    }

    /// The settings of an account that nobody touched.
    fn plain() -> Value {
        json!({ "config": { "model": null, "model_provider": null, "model_providers": {} } })
    }

    /// Those that name a gateway, which asks for a sign-in of OpenAI's, and `more` of it.
    fn relay(more: &Value) -> Value {
        let mut relay = json!({
            "name": "relay", "base_url": "https://gateway.example/v1",
            "requires_openai_auth": true, "env_key": null, "experimental_bearer_token": null,
        });
        let fields = relay.as_object_mut().unwrap();
        fields.extend(more.as_object().unwrap().clone());
        json!({ "config": { "model_provider": "relay", "model_providers": { "relay": relay } } })
    }

    /// What a brief look finds, and what it asked, where each answer is given in turn.
    async fn find(
        before: &CodexSignIn,
        cause: Cause,
        answers: Vec<(&'static str, Result<Value, Value>)>,
    ) -> (Found, Vec<Asked>) {
        find_by(Ok(plain()), before, cause, answers).await
    }

    /// The same by what Codex says of its settings, which it is asked once.
    async fn find_by(
        settings: Result<Value, Value>,
        before: &CodexSignIn,
        cause: Cause,
        mut answers: Vec<(&'static str, Result<Value, Value>)>,
    ) -> (Found, Vec<Asked>) {
        answers.push(("config/read", settings));
        let (link, asked) = scripted(answers).await;
        let cause = Cause {
            is_brief: true,
            ..cause
        };
        let found = look(&link, before, cause).await;
        let mut asked = asked.lock().unwrap().clone();
        asked.retain(|asked| asked.0 != "config/read");
        (found, asked)
    }

    #[tokio::test]
    async fn a_look_reads_who_it_is_the_quota_and_the_models() {
        let (link, asked) = scripted(vec![
            ("config/read", Ok(plain())),
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", Ok(limits())),
            ("model/list", Ok(page(&["one", "two"], Some("2")))),
            ("model/list", Ok(page(&["three"], None))),
        ])
        .await;
        let found = look(&link, &UNREAD, Cause::default()).await;
        assert_eq!(found.sign_in, Some(zoe()));
        assert!(found.limits.is_some());
        let models = found.models.unwrap().models;
        let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["one", "two", "three"]);
        let asked = asked.lock().unwrap();
        let of = |method: &str| -> Vec<Value> {
            let asked = asked.iter().filter(|asked| asked.0 == method);
            asked.map(|asked| asked.1.clone()).collect()
        };
        assert_eq!(of("account/read"), [json!({ "refreshToken": false })]);
        assert_eq!(of("model/list"), [json!({}), json!({ "cursor": "2" })]);
    }

    #[tokio::test]
    async fn a_part_of_the_models_is_none() {
        let (link, _) = scripted(vec![
            ("model/list", Ok(page(&["one"], Some("2")))),
            ("model/list", refusal("no")),
        ])
        .await;
        assert!(models(&link).await.is_none());
    }

    #[tokio::test]
    async fn nobody_signed_in_is_not_one_that_ended() {
        for (kept, expected) in [
            (Value::Null, CodexSignIn::SignedOut),
            (json!("chatgpt"), CodexSignIn::Ended { email: None }),
        ] {
            let answers = vec![
                ("account/read", Ok(nobody())),
                ("getAuthStatus", Ok(keeps(kept))),
            ];
            let (found, asked) = find(&zoe(), Cause::default(), answers).await;
            assert_eq!(found.sign_in, Some(expected));
            assert!(found.limits.is_none());
            assert_eq!(
                asked[1].1,
                json!({ "includeToken": false, "refreshToken": false }),
                "no answer has a token"
            );
        }
    }

    #[tokio::test]
    async fn a_service_that_has_just_begun_says_only_later_that_it_ended() {
        let answers = vec![
            ("account/read", refusal("the refresh token has expired")),
            ("account/read", Ok(nobody())),
            ("getAuthStatus", Ok(keeps(json!("chatgpt")))),
        ];
        let (found, _) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(CodexSignIn::Ended { email: None }));
    }

    #[tokio::test]
    async fn without_a_network_nothing_is_known_and_nobody_is_signed_out() {
        let offline = || refusal("workspace routing discovery failed");
        let answers = vec![("account/read", offline()), ("account/read", offline())];
        let (found, _) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, None);
        // Nor does a quota that cannot be read say anything.
        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", refusal("error sending request")),
        ];
        let (found, asked) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!((found.sign_in, asked.len()), (Some(zoe()), 2));
        assert!(found.limits.is_none());
    }

    #[tokio::test]
    async fn one_that_openai_refuses_is_renewed_and_read_again() {
        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", unauthorized()),
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", Ok(limits())),
        ];
        let (found, asked) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(zoe()));
        assert!(found.limits.is_some());
        assert_eq!(asked[2].1, json!({ "refreshToken": true }));

        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", unauthorized()),
            ("account/read", Ok(nobody())),
            ("getAuthStatus", Ok(keeps(json!("chatgpt")))),
        ];
        let (found, _) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(CodexSignIn::Ended { email: None }));
        assert!(found.limits.is_none());
    }

    #[tokio::test]
    async fn a_doubted_one_is_renewed_at_once_and_only_once() {
        let cause = Cause {
            is_doubted: true,
            ..Cause::default()
        };
        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", unauthorized()),
            ("account/rateLimits/read", unauthorized()),
        ];
        let (found, asked) = find(&zoe(), cause, answers).await;
        assert_eq!(found.sign_in, Some(zoe()), "Codex still counts it as good");
        assert_eq!(asked[0].1, json!({ "refreshToken": true }));
        assert_eq!(asked.len(), 3);
    }

    #[tokio::test]
    async fn one_that_ended_is_back_only_when_openai_answers_to_it() {
        let named = || ("account/read", Ok(signed_in()));
        let offline = ("account/rateLimits/read", refusal("error sending request"));
        let answers = vec![named(), offline.clone()];
        let (found, _) = find(&ended(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, None, "its file still names them");

        let answers = vec![named(), ("account/rateLimits/read", Ok(limits()))];
        let (found, _) = find(&ended(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(zoe()));

        let fresh = Cause {
            is_fresh: true,
            ..Cause::default()
        };
        let answers = vec![named(), offline.clone()];
        let (found, _) = find(&ended(), fresh, answers).await;
        assert_eq!(found.sign_in, Some(zoe()));

        let another = CodexSignIn::Ended {
            email: Some("ann@example.com".into()),
        };
        let (found, _) = find(&another, Cause::default(), vec![named(), offline]).await;
        assert_eq!(found.sign_in, Some(zoe()));
    }

    #[tokio::test]
    async fn a_key_has_no_quota() {
        let answers = vec![("account/read", Ok(api_key()))];
        let (found, asked) = find(&UNREAD, Cause::default(), answers).await;
        let expected = CodexSignIn::SignedIn {
            email: None,
            plan: None,
            is_key: true,
            is_own_service: false,
        };
        assert_eq!((found.sign_in, asked.len()), (Some(expected), 1));
    }

    /// Nor is Codex asked whether it holds a sign-in that ended.
    #[tokio::test]
    async fn a_gateway_the_settings_name_has_no_quota_either() {
        let gateway = json!({ "account": null, "userId": null, "requiresOpenaiAuth": false });
        let answers = vec![("account/read", Ok(gateway))];
        let (found, asked) = find(&UNREAD, Cause::default(), answers).await;
        let expected = CodexSignIn::SignedIn {
            email: None,
            plan: None,
            is_key: true,
            is_own_service: true,
        };
        assert_eq!((found.sign_in, asked.len()), (Some(expected), 1));
    }

    /// Such a gateway asks for OpenAI's sign-in, but the key it has goes before any.
    #[tokio::test]
    async fn a_gateway_with_a_key_needs_no_sign_in_even_where_it_asks_for_one() {
        let by_name = || relay(&json!({ "env_key": "RELAY_KEY" }));
        for (settings, answer) in [
            (by_name(), nobody()),
            (by_name(), signed_in()),
            (
                relay(&json!({ "experimental_bearer_token": "made-up" })),
                nobody(),
            ),
            // The gateway gets the key Codex was signed in with.
            (relay(&json!({})), api_key()),
        ] {
            let answers = vec![("account/read", Ok(answer.clone()))];
            let (found, asked) = find_by(Ok(settings), &UNREAD, Cause::default(), answers).await;
            let own_service = Some(reading::OWN_SERVICE);
            assert_eq!((found.sign_in, asked.len()), (own_service, 1), "{answer}");
            assert_eq!(found.settings, Some(Ok(())));
        }
    }

    fn api_key() -> Value {
        json!({ "account": { "type": "apiKey" }, "requiresOpenaiAuth": true })
    }

    /// Those that send what is for OpenAI to `address`.
    fn sent_to(address: &str) -> Value {
        json!({ "config": {
            "model_provider": null, "model_providers": {}, "openai_base_url": address,
        }})
    }

    #[tokio::test]
    async fn a_key_the_settings_send_elsewhere_is_not_openais_to_replace() {
        for (address, is_own_service) in [
            ("https://gateway.example/v1", true),
            ("https://api.openai.com/v1/", false),
        ] {
            let answers = vec![("account/read", Ok(api_key()))];
            let settings = Ok(sent_to(address));
            let (found, asked) = find_by(settings, &UNREAD, Cause::default(), answers).await;
            let expected = CodexSignIn::SignedIn {
                email: None,
                plan: None,
                is_key: true,
                is_own_service,
            };
            assert_eq!((found.sign_in, asked.len()), (Some(expected), 1));
        }
        // Of somebody's ChatGPT account it says as much as before.
        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", Ok(limits())),
        ];
        let settings = Ok(sent_to("https://gateway.example/v1"));
        let (found, _) = find_by(settings, &UNREAD, Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(zoe()));
    }

    #[tokio::test]
    async fn before_a_sign_in_codex_is_asked_once_whether_it_would_go_to_another_service() {
        use Destination::{Elsewhere, OpenAi, OwnService};
        let gateway = || json!({ "account": null, "requiresOpenaiAuth": false });
        let by_name = || Ok(relay(&json!({ "env_key": "RELAY_KEY" })));
        let elsewhere = || Ok(sent_to("https://gateway.example/v1"));
        let by_header = || {
            Ok(relay(
                &json!({ "http_headers": { "Authorization": "Bearer made-up" } }),
            ))
        };
        let keyless = || Ok(relay(&json!({})));
        let at_openai = || Ok(relay(&json!({ "base_url": "https://api.openai.com/v1" })));
        let unread = || refusal("unknown method");
        for (settings, account, holds, expected) in [
            (elsewhere(), Ok(api_key()), Some("apikey"), OwnService),
            (by_name(), Ok(nobody()), None, OwnService),
            (by_name(), refusal("no"), None, OwnService),
            (by_header(), Ok(nobody()), None, OwnService),
            // It is asked to sign in again, and that is sent there.
            (by_header(), Ok(nobody()), Some("chatgpt"), Elsewhere),
            (by_header(), Ok(signed_in()), Some("chatgpt"), Elsewhere),
            (keyless(), Ok(nobody()), None, Elsewhere),
            (keyless(), Ok(signed_in()), Some("chatgpt"), Elsewhere),
            (keyless(), refusal("no"), None, Elsewhere),
            (keyless(), Ok(api_key()), Some("apikey"), OwnService),
            (at_openai(), Ok(nobody()), None, OpenAi),
            (unread(), Ok(gateway()), None, OwnService),
            (elsewhere(), Ok(signed_in()), Some("chatgpt"), Elsewhere),
            (elsewhere(), Ok(nobody()), None, Elsewhere),
            (elsewhere(), refusal("no"), None, Elsewhere),
            (Ok(plain()), Ok(api_key()), Some("apikey"), OpenAi),
            (Ok(plain()), Ok(nobody()), None, OpenAi),
            // Nobody knows: signing in goes on as ever.
            (unread(), Ok(api_key()), Some("apikey"), OpenAi),
        ] {
            let case = format!("{settings:?} {account:?}");
            let answers = vec![
                ("config/read", settings),
                ("account/read", account),
                ("getAuthStatus", Ok(keeps(json!(holds)))),
            ];
            let (link, asked) = scripted(answers).await;
            assert_eq!(destination(&link).await, expected, "{case}");
            assert_eq!(asked.lock().unwrap().len(), 3, "{case}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_to_sign_in_for_a_codex_that_does_not_answer() {
        let (input, _inputs) = mpsc::channel(16);
        let (outputs, output) = mpsc::channel(16);
        let ready = Bytes::from_static(b"{\"type\":\"ready\"}\n");
        outputs.send(ready).await.unwrap();
        let heard = broadcast::channel(8).0;
        let link = Link::open(GuestPipe { input, output }, heard).await;
        let link = link.ok().unwrap();
        let began = Instant::now();
        assert_eq!(destination(&link).await, Destination::OpenAi);
        assert_eq!(began.elapsed(), AT_ONCE);
    }

    #[tokio::test]
    async fn a_gateway_without_a_key_needs_the_sign_in_it_asks_for() {
        for (kept, expected) in [
            (Value::Null, CodexSignIn::SignedOut),
            (json!("chatgpt"), CodexSignIn::Ended { email: None }),
        ] {
            let answers = vec![
                ("account/read", Ok(nobody())),
                ("getAuthStatus", Ok(keeps(kept))),
            ];
            let settings = Ok(relay(&json!({})));
            let (found, _) = find_by(settings, &UNREAD, Cause::default(), answers).await;
            assert_eq!(found.sign_in, Some(expected));
        }
    }

    #[tokio::test]
    async fn a_key_among_the_headers_works_until_somebody_signs_in() {
        for (kept, expected) in [
            (Value::Null, reading::OWN_SERVICE),
            (json!("chatgpt"), CodexSignIn::Ended { email: None }),
        ] {
            let answers = vec![
                ("account/read", Ok(nobody())),
                ("getAuthStatus", Ok(keeps(kept))),
            ];
            let headers = json!({ "env_http_headers": { "api-key": "RELAY_KEY" } });
            let settings = Ok(relay(&headers));
            let (found, _) = find_by(settings, &UNREAD, Cause::default(), answers).await;
            assert_eq!(found.sign_in, Some(expected));
        }
    }

    #[tokio::test]
    async fn settings_that_cannot_be_read_sign_nobody_out_and_say_why() {
        for words in [
            "failed to read configuration layers: /home/lab/.codex/config.toml:1:6: key with no value, expected `=`",
            "invalid configuration: invalid type: integer `5`, expected a string",
            "failed to resolve feature override precedence: Model provider `relay` not found",
        ] {
            let answers = vec![("account/read", Ok(nobody()))];
            let settings = refusal(words);
            let (found, _) = find_by(settings, &UNREAD, Cause::default(), answers).await;
            assert_eq!(found.sign_in, None, "it goes by none of them");
            let error = found.settings.unwrap().unwrap_err();
            assert_eq!(error.code, ErrorCode::CodexSettingsBroken);
            assert_eq!(error.param("reason"), Some(words));
            assert!(!error.message.contains("config.toml"), "it may be logged");
        }
    }

    #[tokio::test]
    async fn settings_that_are_not_told_change_nothing() {
        for words in [
            "unknown method",
            "failed to read configuration layers: Failed to load cloud config bundle (workspace-managed policies).",
        ] {
            let answers = vec![
                ("account/read", Ok(nobody())),
                ("getAuthStatus", Ok(keeps(Value::Null))),
            ];
            let settings = refusal(words);
            let (found, _) = find_by(settings, &zoe(), Cause::default(), answers).await;
            assert_eq!(found.sign_in, Some(CodexSignIn::SignedOut), "{words}");
            assert_eq!(found.settings, None, "{words}");
        }
    }
}
