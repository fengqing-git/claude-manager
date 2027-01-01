//! What a phone given `antigravity` reads and may ask of Google's Antigravity, pinned to JSON, and
//! what each older phone is told in its place: one that knows Codex hears of the accounts byte for
//! byte as if nobody had Antigravity.
#![allow(clippy::unwrap_used)]

mod api_support;

use api_support::{AT, INSTANCE, account, from_json, instance, pins, summary};
use cm_chat_proto::{Capability, Provider, ProviderBlock, ProviderTrouble};
use cm_remote::ErrorCode;
use cm_remote::api::{
    ANTIGRAVITY_WINDOW, Account, AccountCodex, AccountIdentity, AccountProvider, AccountQuota,
    AccountSummary, ApiError, ApiRequest, BusyReason, CodexStanding, CrewQuotaSource,
    CrewWorkerKind, CrewWorkerRef, EndCrewRest, Granted, KnownProviders, Method, PhoneFeature,
    ProviderStanding, ProviderSummary, QuotaSpan, QuotaState, QuotaWindow, is_quota_kind,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const GEMINI_FIVE_HOUR: &str = "antigravity_gemini_five_hour";

fn given(features: &[PhoneFeature]) -> Granted {
    Granted::new(&[], &[], features, PhoneFeature::ALL)
}

/// The three phones there are: from before there was a choice, with Codex, and with both.
fn phones() -> [Granted; 3] {
    [
        given(&[]),
        given(&[PhoneFeature::Codex]),
        given(&[PhoneFeature::Codex, PhoneFeature::Antigravity]),
    ]
}

fn antigravity() -> ProviderSummary {
    ProviderSummary {
        provider: Provider::Antigravity,
        standing: ProviderStanding::Ready,
        identity: Some(AccountIdentity {
            masked: "w•••@example.com".to_owned(),
        }),
        plan: Some("Google AI Pro".to_owned()),
        is_key: false,
        quota: AccountQuota {
            state: QuotaState::Available,
            windows: vec![QuotaWindow {
                kind: GEMINI_FIVE_HOUR.to_owned(),
                span: QuotaSpan::of_kind(GEMINI_FIVE_HOUR),
                model: None,
                used_percent: Some(25),
                resets_at: None,
                is_limited: false,
                observed_at: AT.parse().unwrap(),
            }],
            window: None,
            until: None,
        },
    }
}

#[test]
fn an_account_lists_the_agents_that_have_no_fields_of_their_own() {
    let mut written = serde_json::to_value(account()).unwrap();
    assert_eq!(written.get("providers"), None, "nothing new without any");
    written["providers"] = json!([{ "provider": "antigravity", "standing": "signInEnded" }]);
    let with = Account {
        providers: vec![AccountProvider {
            provider: Provider::Antigravity,
            standing: ProviderStanding::SignInEnded,
        }],
        ..account()
    };
    pins(&with, written);
    let newer: AccountProvider = from_json(json!({ "provider": "later", "standing": "dreaming" }));
    assert_eq!(newer.provider, Provider::Unknown);
    assert_eq!(newer.standing, ProviderStanding::Unknown);
    for (standing, word) in [
        (ProviderStanding::SettingUp, "settingUp"),
        (ProviderStanding::Ready, "ready"),
        (ProviderStanding::Unread, "unread"),
        (ProviderStanding::SignedOut, "signedOut"),
        (ProviderStanding::KeyRefused, "keyRefused"),
        (ProviderStanding::Failed, "failed"),
        (ProviderStanding::Suspended, "suspended"),
    ] {
        pins(&standing, json!(word));
    }
}

#[test]
fn an_overview_keeps_each_agent_apart() {
    let mut written = serde_json::to_value(summary()).unwrap();
    written["providers"] = json!([{
        "provider": "antigravity",
        "standing": "ready",
        "identity": { "masked": "w•••@example.com" },
        "plan": "Google AI Pro",
        "quota": {
            "state": "available",
            "windows": [{
                "kind": GEMINI_FIVE_HOUR, "span": "fiveHour", "usedPercent": 25,
                "isLimited": false, "observedAt": AT,
            }],
        },
    }]);
    let with = AccountSummary {
        providers: vec![antigravity()],
        ..summary()
    };
    pins(&with, written);
}

#[test]
fn its_windows_say_their_length() {
    for (rest, span) in [
        ("gemini_five_hour", QuotaSpan::FiveHour),
        ("gemini_weekly", QuotaSpan::Weekly),
        ("other_five_hour", QuotaSpan::FiveHour),
        ("other_weekly", QuotaSpan::Weekly),
        ("later", QuotaSpan::Unknown),
    ] {
        let kind = format!("{ANTIGRAVITY_WINDOW}{rest}");
        assert!(is_quota_kind(&kind), "{kind}");
        assert_eq!(QuotaSpan::of_kind(&kind), span, "{kind}");
    }
}

/// Every account there can be, each as the three phones are told of it.
#[test]
fn each_phone_is_told_of_the_agents_it_knows() {
    let both = [(false, false), (false, true), (true, false), (true, true)];
    for (has_claude, has_codex) in both {
        for has_antigravity in [false, true] {
            let whole = AccountSummary {
                has_claude,
                codex: has_codex.then(|| AccountCodex {
                    standing: CodexStanding::Ready,
                    ..AccountCodex::default()
                }),
                providers: has_antigravity.then(antigravity).into_iter().collect(),
                ..summary()
            };
            let without = AccountSummary {
                providers: Vec::new(),
                ..whole.clone()
            };
            let told = phones().map(|phone| whole.clone().told_to(phone.known()));
            let what = format!("{has_claude} {has_codex} {has_antigravity}");

            let claude_alone = has_claude.then(|| AccountSummary {
                codex: None,
                ..without.clone()
            });
            assert_eq!(told[0], claude_alone, "before Codex: {what}");
            let antigravity_alone = has_antigravity && !has_claude && !has_codex;
            let as_before = (!antigravity_alone).then_some(without);
            assert_eq!(told[1], as_before, "with Codex: {what}");
            assert_eq!(told[2], Some(whole), "with both: {what}");
        }
    }
}

/// The names of the accounts go by the same rule.
#[test]
fn an_account_with_antigravity_alone_is_told_only_to_a_phone_that_knows_it() {
    let alone = Account {
        has_claude: false,
        providers: vec![AccountProvider {
            provider: Provider::Antigravity,
            standing: ProviderStanding::Unread,
        }],
        ..account()
    };
    let told = phones().map(|phone| alone.clone().told_to(phone.known()));
    assert_eq!(told, [None, None, Some(alone)]);
}

fn refused(method: Method, body: &Value, granted: &Granted) -> Option<ApiError> {
    ApiRequest::decode_granted(method, body.to_string().as_bytes(), granted)
        .err()
        .map(|error| error.to_api_error())
}

fn member(worker: &Value) -> Value {
    json!({ "name": "後端", "worker": worker, "isLead": false, "seats": 1 })
}

#[test]
fn what_names_it_is_read_only_from_a_phone_given_it() {
    let worker = json!({ "antigravity": INSTANCE });
    let asked = [
        (
            Method::AccountOptions,
            json!({ "account": INSTANCE, "provider": "antigravity" }),
        ),
        (
            Method::StartChat,
            json!({
                "account": INSTANCE, "key": "k-1", "text": "hi", "folder": "f1",
                "provider": "antigravity",
            }),
        ),
        (
            Method::StartInProject,
            json!({
                "account": INSTANCE, "key": "k-1", "text": "hi",
                "project": "j0123456789abcdef01234567", "provider": "antigravity",
            }),
        ),
        (Method::CrewChoices, json!({ "worker": worker })),
        (Method::EndCrewRest, json!({ "worker": worker })),
        (
            Method::AddCrewMember,
            json!({ "key": "k-3", "project": "g1a2b3", "member": member(&worker) }),
        ),
        (
            Method::ApplyCrewLineup,
            json!({ "lineup": "l1a2b3", "members": [
                member(&json!({ "agent": "a7k2" })), member(&worker),
            ] }),
        ),
        (
            Method::CreateCrewProject,
            json!({
                "key": "k-4", "folders": ["f1"], "lead": INSTANCE,
                "leadProvider": "antigravity",
            }),
        ),
    ];
    for (method, body) in asked {
        let no = Some(ApiError::Unsupported {
            what: "antigravity".to_owned(),
        });
        let answers = phones().map(|phone| refused(method, &body, &phone));
        assert_eq!(answers, [no.clone(), no, None], "{method:?}");
    }
}

/// The capability of the same name in a phone's hello gives nothing, as Codex's does not.
#[test]
fn a_session_talks_with_it_by_the_feature_alone() {
    let hello = [Capability::Antigravity];
    let rights = |features: &[PhoneFeature]| {
        Granted::new(&hello, &hello, features, PhoneFeature::ALL)
            .chat_rights()
            .contains(&Capability::Antigravity)
    };
    assert!(!rights(&[]));
    assert!(!rights(&[PhoneFeature::Codex]));
    assert!(!rights(&[PhoneFeature::Antigravity]), "only beside Codex");
    assert!(rights(&[PhoneFeature::Codex, PhoneFeature::Antigravity]));
}

#[test]
fn what_blocks_it_is_told_to_a_phone_that_can_name_it() {
    let blocked = ApiError::ProviderBlocked {
        block: ProviderBlock {
            account: instance(),
            provider: Provider::Antigravity,
            problem: ProviderTrouble::Suspended,
        },
    };
    assert_eq!(blocked.category(), ErrorCode::Unavailable);
    pins(
        &blocked,
        json!({
            "code": "providerBlocked",
            "params": { "block": {
                "account": INSTANCE, "provider": "antigravity", "problem": "suspended",
            } },
        }),
    );
    let remote = blocked.to_remote();
    assert_eq!(ApiError::from_remote(&remote), blocked);
    let at_the_computer = ApiError::Busy {
        reason: BusyReason::InTerminal,
    };
    let told = phones().map(|phone| blocked.clone().for_known(phone.known()));
    assert_eq!(told, [at_the_computer.clone(), at_the_computer, blocked]);
    let other = ApiError::ChatArchived;
    assert_eq!(other.clone().for_known(KnownProviders::default()), other);
}

#[test]
fn an_accounts_antigravity_is_a_worker_of_its_own() {
    pins(
        &CrewWorkerRef::Antigravity(instance()),
        json!({ "antigravity": INSTANCE }),
    );
    pins(
        &CrewWorkerKind::AccountAntigravity,
        json!("account_antigravity"),
    );
    pins(
        &CrewQuotaSource::AccountAntigravity,
        json!("account_antigravity"),
    );
    let end: EndCrewRest = from_json(json!({ "worker": { "antigravity": INSTANCE } }));
    assert_eq!(end.worker, CrewWorkerRef::Antigravity(instance()));
    for (worker, provider) in [
        (CrewWorkerRef::Account(instance()), Some(Provider::Claude)),
        (CrewWorkerRef::Codex(instance()), Some(Provider::Codex)),
        (
            CrewWorkerRef::Antigravity(instance()),
            Some(Provider::Antigravity),
        ),
        (CrewWorkerRef::Agent("a7k2".to_owned()), None),
        (CrewWorkerRef::Unknown, None),
    ] {
        assert_eq!(worker.provider(), provider, "{worker:?}");
    }
}
