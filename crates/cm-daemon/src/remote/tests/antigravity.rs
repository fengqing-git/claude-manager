//! An account's Antigravity and the phone apps that are out, none of which knows it (remote.md,
//! Codex): what each hears of the computer's accounts is what it would hear if nobody had it,
//! and whatever a phone sends, none of it goes to Antigravity.

use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::{
    ChatListEntry, ConversationState, InstanceId, PermissionModeId, Provider as Named,
};
use cm_model::Provider;
use cm_remote::api::{
    Account, AccountCodex, AccountProvider, AccountSummary, ApiError, CodexStanding, ComputerEvent,
    Missing, ProviderStanding, ProviderSummary,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::accounts::alert_of;
use super::api::{Api, chat_json, command, connected, connected_with, permission};
use super::codex::{TOKENS, asks_for_a_token, at_the_computer, start, unsupported};
use crate::remote::accounts::AlertEvent;
use crate::remote::api::ChatChange;
use crate::remote::testing::accounts::{FakeAccounts, summary};
use crate::remote::testing::chats::{account, chat, entry, live};
use crate::remote::testing::lists::parts;
use crate::remote::testing::machine::work;

/// An app that is out, what it asks for, and whether that is Codex too.
pub(super) struct App {
    pub(super) version: &'static str,
    pub(super) features: &'static [&'static str],
    pub(super) knows_codex: bool,
}

pub(super) const APPS: [App; 3] = [
    App {
        version: "an older one",
        features: &["crew2", "crew3", "chatTerminal"],
        knows_codex: false,
    },
    App {
        version: "a later one",
        features: &["crew2", "crew3", "crew4", "chatTerminal", "chatTerminalFit"],
        knows_codex: false,
    },
    App {
        version: "one with Codex",
        features: &[
            "crew2",
            "crew3",
            "crew4",
            "chatTerminal",
            "chatTerminalFit",
            "codex",
            "quickApprove",
        ],
        knows_codex: true,
    },
];

impl App {
    /// Whom a conversation it starts in `account` without a word of whom is with; `None` in one it
    /// does not hear of.
    fn starts_with(&self, account: &Account) -> Option<Provider> {
        match (account.has_claude, account.codex) {
            (true, _) => Some(Provider::Claude),
            (false, Some(_)) if self.knows_codex => Some(Provider::Codex),
            (false, _) => None,
        }
    }
}

/// The account number `n`, running, with Antigravity beside what is said of it.
fn with_antigravity(n: u8, has_claude: bool, has_codex: bool) -> Account {
    let mut id = account().as_uuid().into_bytes();
    id[15] = id[15].wrapping_add(n);
    Account {
        id: InstanceId::from(uuid::Uuid::from_bytes(id)),
        name: format!("Work {n}"),
        has_claude,
        codex: has_codex.then_some(CodexStanding::Ready),
        providers: vec![AccountProvider {
            provider: Named::Antigravity,
            standing: ProviderStanding::Ready,
        }],
        ..work()
    }
}

/// The computers there may be.
pub(super) fn computers() -> [(&'static str, Vec<Account>); 4] {
    let alone = || with_antigravity(1, false, false);
    let beside_claude = || with_antigravity(2, true, false);
    let beside_codex = || with_antigravity(3, false, true);
    let all_three = || with_antigravity(4, true, true);
    [
        ("Antigravity alone", vec![alone()]),
        ("Claude and Antigravity", vec![beside_claude()]),
        ("all three", vec![all_three()]),
        (
            "one of each",
            vec![beside_claude(), alone(), beside_codex(), all_three()],
        ),
    ]
}

/// The same computer before there was Antigravity: whoever had nothing else was not there.
fn before(accounts: &[Account]) -> Vec<Account> {
    let accounts = accounts.iter().cloned();
    accounts
        .filter(|account| account.has_claude || account.codex.is_some())
        .map(|account| Account {
            providers: Vec::new(),
            ..account
        })
        .collect()
}

/// `account` as the accounts' overview has it.
fn summary_of(account: &Account) -> AccountSummary {
    AccountSummary {
        id: account.id,
        name: account.name.clone(),
        has_claude: account.has_claude,
        codex: account.codex.map(|standing| AccountCodex {
            standing,
            ..AccountCodex::default()
        }),
        providers: account
            .providers
            .iter()
            .map(|one| ProviderSummary {
                provider: one.provider,
                standing: one.standing,
                identity: None,
                plan: Some("Google AI Pro".to_owned()),
                is_key: false,
                quota: summary().quota,
            })
            .collect(),
        ..summary()
    }
}

/// A phone with `app` and every switch, of a computer with these accounts, and what
/// `computer.get` told it. The overview has the first of them.
pub(super) async fn phone(app: &App, accounts: Vec<Account>) -> (Api, Value) {
    let overview = Arc::new(FakeAccounts::default());
    // One that no app that is out hears of stands for there being none.
    let none = with_antigravity(0, false, false);
    let first = summary_of(accounts.first().unwrap_or(&none));
    overview.change(|summary| *summary = first);
    let mut api = connected_with(overview).await;
    api.switches(true, true).await;
    api.machine.have(accounts);
    let hello = json!({"chat": {"protocol": 1}, "features": app.features});
    let info = api.call("computer.get", hello).await.unwrap();
    assert_eq!(info["features"], json!(app.features), "{}", app.version);
    (api, info)
}

fn no_account() -> Result<Value, ApiError> {
    Err(ApiError::NotFound {
        what: Missing::Account,
    })
}

/// What of `account` a phone can ask for.
fn asked_of(account: InstanceId) -> [(&'static str, Value); 6] {
    let of_it = || json!({ "account": account });
    [
        ("account.detail", of_it()),
        ("account.options", of_it()),
        ("account.avatar", of_it()),
        ("folder.list", of_it()),
        ("list.get", of_it()),
        ("list.watch", of_it()),
    ]
}

/// All a phone with `app` reads of a computer's accounts, with what it asked.
pub(super) async fn read_of(
    app: &App,
    have: &[Account],
    ask_of: &[Account],
) -> Vec<(String, Result<Value, ApiError>)> {
    let (mut api, mut info) = phone(app, have.to_vec()).await;
    for account in have {
        let mut list = parts(account.id);
        list.index.read_at = jiff::Timestamp::UNIX_EPOCH;
        api.lists.set(account.id, list);
    }
    // Who asks is another phone each time.
    info["chat"].as_object_mut().unwrap().remove("viewer");
    let mut read = vec![("computer.get".to_owned(), Ok(info))];
    let overview = api.call("accounts.overview", json!({})).await;
    read.push(("accounts.overview".to_owned(), overview));
    for account in ask_of {
        for (method, body) in asked_of(account.id) {
            let mut answer = api.call(method, body).await;
            // How far its list came is counted from the clock.
            if let Some(revision) = answer.as_mut().ok().and_then(|it| it.get_mut("revision")) {
                *revision = json!(1);
            }
            read.push((format!("{method} {}", account.name), answer));
        }
    }
    read
}

/// To the letter, so there is nothing an app could trip over, nor an account with nobody in it.
#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_reads_the_accounts_as_if_nobody_had_antigravity() {
    for app in &APPS {
        for (computer, accounts) in computers() {
            let known = before(&accounts);
            let read = read_of(app, &accounts, &known).await;
            for (asked, answer) in &read {
                let said = format!("{answer:?}");
                let is_silent = !said.contains("ntigravity") && !said.contains("providers");
                assert!(is_silent, "{}, {computer}, {asked}: {said}", app.version);
            }
            let expected = read_of(app, &known, &known).await;
            assert_eq!(read, expected, "{}, {computer}", app.version);
            let told = read[0].1.as_ref().unwrap()["accounts"].as_array().unwrap();
            for account in told {
                let has_codex = account.get("codex").is_some();
                let has_claude = account.get("hasClaude").is_none();
                assert!(has_claude || has_codex, "nobody is in {account}");
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_account_with_antigravity_alone_is_none_to_an_app_that_is_out() {
    let alone = with_antigravity(1, false, false);
    let beside_claude = with_antigravity(2, true, false);
    for app in &APPS {
        let accounts = vec![alone.clone(), beside_claude.clone()];
        let (mut api, info) = phone(app, accounts).await;
        assert_eq!(info["accounts"].as_array().unwrap().len(), 1);
        for (method, body) in asked_of(alone.id) {
            assert_eq!(api.call(method, body).await, no_account(), "{method}");
        }
        let of = |account: &Account, state| ChatListEntry {
            provider: Named::Antigravity,
            ..entry_of(account, state)
        };
        api.chats.list_these(vec![
            of(&alone, ConversationState::Idle),
            of(&beside_claude, ConversationState::Idle),
        ]);
        let page = api.call("chat.list", json!({})).await.unwrap();
        let listed = page["live"].as_array().unwrap();
        assert_eq!(listed.len(), 1, "{page}");
        assert_eq!(listed[0]["chat"]["instance"], json!(beside_claude.id));

        // Nor is there anything of it in what is told as it happens.
        api.call("computer.watch", json!({})).await.unwrap();
        for account in [&alone, &beside_claude] {
            let account = Account {
                name: "Renamed".to_owned(),
                ..account.clone()
            };
            api.machine.tell(ComputerEvent::AccountChanged { account });
        }
        let (_, body) = api.next_event().await;
        let mut told = serde_json::to_value(&beside_claude).unwrap();
        told["name"] = json!("Renamed");
        told.as_object_mut().unwrap().remove("providers");
        let expected = json!({"kind": "accountChanged", "account": told});
        assert_eq!(body, expected, "{}", app.version);
        for account in [&alone, &beside_claude] {
            let waits = of(account, ConversationState::NeedsApproval);
            api.chats.tell(ChatChange::Listed(Box::new(waits)));
        }
        let (_, body) = api.next_event().await;
        assert_eq!(body["kind"], "chatListChanged");
        let chat = &body["entry"]["chat"];
        assert_eq!(chat["instance"], json!(beside_claude.id));
    }
}

fn entry_of(account: &Account, state: ConversationState) -> ChatListEntry {
    let mut listed = entry(state, false);
    listed.chat.instance = account.id;
    listed
}

/// Whom it is with is whom the app told the person: Claude, or Codex where the app knows it and
/// the account has no Claude.
#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_starts_no_conversation_with_antigravity() {
    for app in &APPS {
        for (computer, accounts) in computers() {
            let (mut api, _) = phone(app, accounts.clone()).await;
            let mut begun = 0;
            for (n, account) in accounts.iter().enumerate() {
                let what = format!("{}, {computer}, {}", app.version, account.name);
                let begins = start(account.id, &format!("s-{n}"), json!({}));
                let answer = api.call("chat.start", begins).await;
                let Some(with) = app.starts_with(account) else {
                    assert_eq!(answer, no_account(), "{what}");
                    continue;
                };
                answer.unwrap_or_else(|error| panic!("{what}: {error:?}"));
                begun += 1;
                let started = api.chats.starts().pop().unwrap();
                assert_eq!(started.instance, account.id, "{what}");
                // Unsaid it is the account's Claude, which it has.
                let named = (!with.is_claude()).then(|| cm_proto::provider::wire(with));
                assert_eq!(started.provider, named, "{what}");
            }
            let provider = json!({"provider": "antigravity"});
            let named = start(accounts[0].id, "named", provider);
            let refused = api.call("chat.start", named).await;
            assert_eq!(refused, unsupported("antigravity"));
            assert_eq!(
                api.chats.starts().len(),
                begun,
                "{}, {computer}",
                app.version
            );
        }
    }
}

impl Api {
    /// The conversation every stand-in has is with Antigravity, in an account that has Claude too,
    /// and waits on a command and a question.
    fn is_with_antigravity(&self) {
        let mut account = with_antigravity(0, true, false);
        account.name = work().name;
        self.machine.have(vec![account]);
        let mut state = live(PermissionModeId::Default);
        state.provider = Provider::Antigravity;
        let mut question = asks_for_a_token(false, &TOKENS);
        question.id = "request-2".to_owned();
        state.cards = vec![permission("request-1", "pnpm test"), question];
        self.chats.set(chat(), state);
    }
}

/// Neither words nor pictures, whichever way they are sent.
#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_sends_nothing_a_person_wrote_to_antigravity() {
    for app in &APPS {
        let (mut api, _) = phone(app, vec![work()]).await;
        api.is_with_antigravity();
        for (n, action) in [
            json!({"kind": "send", "text": "go on"}),
            json!({"kind": "send", "text": "go on", "when": "now"}),
            json!({"kind": "send", "text": "go on", "when": "nextStep"}),
            json!({"kind": "send", "text": "", "images": ["img-1"]}),
        ]
        .into_iter()
        .enumerate()
        {
            let sent = command(&format!("k{n}"), action.clone());
            let told = api.call("chat.command", sent).await;
            assert_eq!(told, at_the_computer(), "{}: {action}", app.version);
        }
        let resume = json!({"chat": chat_json(), "key": "r1", "text": "go on"});
        let taken = api.call("chat.resume", resume).await;
        assert_eq!(taken, at_the_computer(), "{}", app.version);
        for copy in [
            json!({"key": "b1", "kind": "rewind", "from": "u1"}),
            json!({"key": "b2", "kind": "fork", "from": "a1"}),
            json!({"key": "b3", "kind": "duplicate"}),
        ] {
            let mut asked = copy.clone();
            asked["chat"] = chat_json();
            let told = api.call("chat.branch", asked).await;
            assert_eq!(told, at_the_computer(), "{}: {copy}", app.version);
        }
        let answer =
            |card: &str, answer: Value| json!({"kind": "answer", "card": card, "answer": answer});
        for (n, action) in [
            answer(
                "request-1",
                json!({"kind": "permission", "decision": "deny", "note": "use the other branch"}),
            ),
            answer(
                "request-2",
                json!({"kind": "question", "answers": [{"labels": [], "other": "neither"}]}),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let told = api.call("chat.command", command(&format!("w{n}"), action.clone()));
            assert_eq!(told.await, unsupported("card"), "{}: {action}", app.version);
        }
        assert!(api.chats.commands().is_empty(), "{}", app.version);
        assert!(api.chats.doing.branches().is_empty(), "{}", app.version);
    }
}

/// It is on its list like any other, and what needs no words of the person's goes on as before.
#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_opens_decides_and_stops_a_conversation_with_antigravity() {
    for app in &APPS {
        let (mut api, _) = phone(app, vec![work()]).await;
        api.is_with_antigravity();
        let open = api.call("chat.open", json!({"chat": chat_json()})).await;
        assert!(open.is_ok(), "{}: {open:?}", app.version);
        let goes = [
            json!({"kind": "answer", "card": "request-1",
                   "answer": {"kind": "permission", "decision": "allow"}}),
            json!({"kind": "answer", "card": "request-1",
                   "answer": {"kind": "permission", "decision": "deny"}}),
            json!({"kind": "answer", "card": "request-2",
                   "answer": {"kind": "question", "answers": [{"labels": [TOKENS[0]]}]}}),
            json!({"kind": "stop"}),
        ];
        for (n, action) in goes.iter().enumerate() {
            let sent = command(&format!("g{n}"), action.clone());
            let told = api.call("chat.command", sent).await;
            assert!(told.is_ok(), "{}: {action}: {told:?}", app.version);
        }
        assert_eq!(api.chats.commands().len(), goes.len());
    }
}

/// An app from before there was a choice reads all of them as Claude's, and any later one this as
/// somebody's it does not know; where the computer's own sentence says who asks, it says who does.
#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_is_notified_of_what_it_hears_of_and_can_read() {
    for app in &APPS {
        for (has_claude, times) in [(false, 0), (true, 1)] {
            let whose = with_antigravity(1, has_claude, false);
            for (card, begins) in [
                (asks_for_a_token(false, &TOKENS), "Antigravity "),
                (permission("request-1", "pnpm test"), "Approve: pnpm test"),
            ] {
                let (mut api, _) = phone(app, vec![whose.clone()]).await;
                let told = api
                    .notified_of_one_with(Provider::Antigravity, whose.id, card)
                    .await;
                assert_eq!(told.len(), times, "{}", app.version);
                for message in told {
                    let named = if app.knows_codex {
                        Named::Antigravity
                    } else {
                        Named::Claude
                    };
                    assert_eq!(message.provider, named, "{}", app.version);
                    let said = &message.fallback;
                    assert!(
                        said.starts_with(begins) && !said.contains("Claude"),
                        "{said}"
                    );
                    assert_eq!(message.words, Vec::new(), "{}", app.version);
                }
            }
        }
    }
}

/// The very command that may be allowed on a notification where Claude asks.
#[tokio::test(start_paused = true)]
async fn a_notification_never_allows_what_antigravity_asks() {
    for app in &APPS {
        let whose = with_antigravity(1, true, false);
        for (provider, allows) in [(Provider::Claude, true), (Provider::Antigravity, false)] {
            let (mut api, _) = phone(app, vec![whose.clone()]).await;
            let card = permission("request-1", "pnpm test");
            let told = api.notified_of_one_with(provider, whose.id, card).await;
            let [message] = &told[..] else {
                panic!("{}: {told:?}", app.version);
            };
            let actions = &message.actions;
            assert_eq!(
                (actions.allow, actions.deny),
                (allows, true),
                "{provider:?}"
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_hears_nothing_of_antigravitys_limits() {
    let until = "2026-11-22T06:20:00Z".parse().unwrap();
    for app in &APPS {
        let accounts = Arc::new(FakeAccounts::default());
        let mut api = connected_with(Arc::clone(&accounts) as Arc<_>).await;
        let features = app.features.iter().map(|word| (*word).to_owned());
        api.notes.set_features(api.id, features.collect());
        let kinds = json!({"language": "en", "isDetailed": true,
                           "kinds": ["quotaReached", "quotaRestored"]});
        api.call("push.setPrefs", kinds).await.unwrap();
        for group in ["gemini", "other"] {
            for window in ["five_hour", "weekly"] {
                let window = format!("antigravity_{group}_{window}");
                for event in [
                    AlertEvent::Reached { until },
                    AlertEvent::ReachedUndated,
                    AlertEvent::Restored,
                ] {
                    accounts.alert(alert_of(&window, event));
                }
            }
        }
        api.idle(Duration::from_millis(200)).await;
        assert!(api.harness.server.pushes().is_empty(), "{}", app.version);
        accounts.alert(alert_of("five_hour", AlertEvent::Reached { until }));
        api.idle(Duration::from_millis(200)).await;
        assert_eq!(api.harness.server.pushes().len(), 1, "Claude's it does");
    }
}

/// Until the app for it is out (`api::served`), one that asks is told it is not to be had, as is
/// one that names it all the same.
#[tokio::test(start_paused = true)]
async fn a_phone_that_asks_for_antigravity_is_not_given_it_yet() {
    let mut api = connected().await;
    let accounts = vec![
        with_antigravity(1, false, false),
        with_antigravity(4, true, true),
    ];
    let both = accounts[1].id;
    api.machine.have(accounts);
    let hello = json!({"chat": {"protocol": 1}, "features": ["codex", "antigravity"]});
    let info = api.call("computer.get", hello).await.unwrap();
    assert_eq!(info["features"], json!(["codex"]));
    let told = info["accounts"].as_array().unwrap();
    assert_eq!(told.len(), 1, "{info}");
    assert!(told[0].get("providers").is_none(), "{info}");
    let provider = json!({"provider": "antigravity"});
    let named = start(both, "s1", provider);
    let refused = api.call("chat.start", named).await;
    assert_eq!(refused, unsupported("antigravity"));
    let options = json!({"account": both, "provider": "antigravity"});
    let refused = api.call("account.options", options).await;
    assert_eq!(refused, unsupported("antigravity"));
    assert!(api.chats.starts().is_empty());
}
