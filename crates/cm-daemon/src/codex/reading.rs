//! What the official Codex answers about an account, as the daemon's own types: who is signed in
//! (`account/read`, `config/read`, `getAuthStatus`), the models it offers (`model/list`) and its quota
//! ([`Limits`]). It asks nothing itself.
//!
//! The answers come from another company's program, which changes often: what is missing, new or
//! of another kind is passed over, and the rest still counts. They name the account, so nothing
//! here logs them.

mod limits;

use std::collections::BTreeMap;

use cm_chat_proto::{ModelChoice, ModelTier, STANDARD_TIER};
use cm_model::plain_text::{hides_characters, is_blank, plain_line};
use cm_proto::CodexSignIn;
use serde_json::Value;
use url::Url;

pub(crate) use self::limits::Limits;

const MAX_EMAIL: usize = 254;
const MAX_WORD: usize = 64;
/// The longest name of a model.
const MAX_ID: usize = 128;
const MAX_LABEL_CHARS: usize = 80;
const MAX_DESCRIPTION_CHARS: usize = 400;
/// Codex offers a dozen.
const MAX_MODELS: usize = 200;
/// Speeds of one model; Codex offers one beside the standard one.
const MAX_TIERS: usize = 8;

/// Codex goes on by itself for hours with it: none to pick for an ordinary turn.
const LONG_RUNNING: &str = "persistent";

/// OpenAI's own service among those that the settings can name.
const OPENAI: &str = "openai";
/// Codex 0.180.0 itself goes to `api.openai.com`, `chatgpt.com` and `gov.` of either.
const OPENAI_DOMAINS: [&str; 2] = ["openai.com", "chatgpt.com"];

/// The headers that a service takes its key in.
const KEY_HEADERS: [&str; 3] = ["authorization", "api-key", "x-api-key"];

/// Codex works with a service its settings name.
pub(crate) const OWN_SERVICE: CodexSignIn = CodexSignIn::SignedIn {
    email: None,
    plan: None,
    is_key: true,
    is_own_service: true,
};

/// Who is signed in, by the answer to `account/read`; `None` when it does not say.
///
/// Codex that works with a service its settings name (`model_provider`, as a gateway) says so by
/// asking for no sign-in of OpenAI's: that counts as one with an API. It says it for whatever the
/// settings name, and not whether the service takes the key. Of a service set to take OpenAI's
/// sign-in it does not say so, nor of another address in the place of OpenAI's:
/// [`is_own_service`] tells.
///
/// A sign-in OpenAI would not renew reads as [`CodexSignIn::SignedOut`] too, for Codex answers
/// the same: [`holds_sign_in`] tells the two apart.
pub(crate) fn sign_in(answer: &Value) -> Option<CodexSignIn> {
    let needs_openai = answer.get("requiresOpenaiAuth").and_then(Value::as_bool);
    match answer.get("account") {
        Some(Value::Object(account)) => {
            let text = |key: &str| account.get(key).and_then(Value::as_str);
            let is_key = match text("type") {
                Some("apiKey") => true,
                Some("chatgpt") => false,
                Some("amazonBedrock") => return Some(OWN_SERVICE),
                _ if needs_openai == Some(false) => return Some(OWN_SERVICE),
                _ => false,
            };
            Some(CodexSignIn::SignedIn {
                email: text("email").and_then(email),
                plan: text("planType").and_then(plan),
                is_key,
                is_own_service: false,
            })
        }
        // What is empty may be left out one day.
        Some(Value::Null) | None => match needs_openai {
            Some(false) => Some(OWN_SERVICE),
            Some(true) => Some(CodexSignIn::SignedOut),
            None => answer.get("account").map(|_| CodexSignIn::SignedOut),
        },
        _ => None,
    }
}

/// What Codex holds to sign in with, as far as that decides whose service it works with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    Nothing,
    Key,
    /// Somebody's ChatGPT account, which may have ended, or nobody knows.
    Other,
}

/// Whether Codex works with a key at a service of its settings' own, by the answer to
/// `config/read`, though `account/read` asks for a sign-in of OpenAI's (`requires_openai_auth`).
/// A key of the service's own goes before any sign-in; without one it gets what Codex was signed
/// in with, where that is a key. One among the headers of each request (`http_headers`) counts
/// only while Codex holds nothing: whatever it holds goes in its place. With none of them,
/// somebody has to sign in.
///
/// Another address that the settings give for OpenAI's own service (`openai_base_url`) counts too
/// where Codex holds a key, for it gets that key.
///
/// The answer has the key itself: nothing of it is kept.
pub(crate) fn is_own_service(settings: &Value, held: Held) -> bool {
    let config = &settings["config"];
    let name = config["model_provider"].as_str().unwrap_or(OPENAI);
    if name == OPENAI {
        return held == Held::Key && is_sent_elsewhere(settings);
    }
    let service = &config["model_providers"][name];
    let is_set = |value: &Value| value.as_str().is_some_and(|value| !is_blank(value));
    let has_header = |headers: &str| {
        let mut headers = service[headers].as_object().into_iter().flatten();
        headers.any(|(name, value)| {
            let mut known = KEY_HEADERS.into_iter();
            known.any(|key| name.eq_ignore_ascii_case(key)) && is_set(value)
        })
    };
    service.is_object()
        && (is_set(&service["env_key"])
            || is_set(&service["experimental_bearer_token"])
            || match held {
                Held::Key => true,
                Held::Nothing => has_header("http_headers") || has_header("env_http_headers"),
                Held::Other => false,
            })
}

/// Whether what Codex is signed in with goes to another address than OpenAI's, by the answer to
/// `config/read`: the settings give one for OpenAI's own service, or the service of theirs that is
/// in use asks for OpenAI's sign-in.
pub(crate) fn is_sent_elsewhere(settings: &Value) -> bool {
    let config = &settings["config"];
    let name = config["model_provider"].as_str().unwrap_or(OPENAI);
    let service = &config["model_providers"][name];
    let address = if name == OPENAI {
        &config["openai_base_url"]
    } else if service["requires_openai_auth"] == true {
        &service["base_url"]
    } else {
        return false;
    };
    let address = address.as_str();
    address.is_some_and(|address| !is_openais(address))
}

/// Whether what the settings give as OpenAI's address leads to OpenAI, as one left empty does.
fn is_openais(address: &str) -> bool {
    let is_theirs = |url: Url| {
        let host = url.host_str().unwrap_or_default();
        let is_of = |domain: &str| {
            let before = host.strip_suffix(domain);
            before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
        };
        url.scheme() == "https" && OPENAI_DOMAINS.into_iter().any(is_of)
    };
    is_blank(address) || Url::parse(address).is_ok_and(is_theirs)
}

/// Whether Codex still keeps a sign-in, by the answer to `getAuthStatus`; `None` when it does
/// not say. One it keeps while `account/read` names nobody is one that OpenAI would not renew.
///
/// To be asked with `includeToken` and `refreshToken` both `false`: the answer has no token then.
pub(crate) fn holds_sign_in(answer: &Value) -> Option<bool> {
    match answer.get("authMethod")? {
        Value::Null => Some(false),
        Value::String(_) => Some(true),
        _ => None,
    }
}

/// The models a person may pick, as [`models`] read them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Models {
    /// In Codex's order.
    pub(crate) models: Vec<ModelChoice>,
    /// The one Codex takes when a conversation names none.
    pub(crate) default_model: Option<String>,
    /// The effort Codex takes with each of them when a conversation names none, by the model's
    /// id.
    pub(crate) default_efforts: BTreeMap<String, String>,
}

/// The models in the answers to `model/list`, one for each page of it; `None` when none of them
/// holds a list. A model that cannot be read is left out, and so is one Codex keeps out of its
/// own menu.
pub(crate) fn models(pages: &[Value]) -> Option<Models> {
    let mut lists = pages
        .iter()
        .filter_map(|page| page.get("data")?.as_array())
        .peekable();
    lists.peek()?;
    let mut read = Models::default();
    for said in lists.flatten() {
        let Some(model) = model(said) else {
            continue;
        };
        if read.models.len() == MAX_MODELS {
            break;
        }
        if read.models.iter().any(|known| known.id == model.id) {
            continue;
        }
        if read.default_model.is_none() && is_true(said, "isDefault") {
            read.default_model = Some(model.id.clone());
        }
        if let Some(effort) = &model.default_effort {
            read.default_efforts
                .insert(model.id.clone(), effort.clone());
        }
        read.models.push(model);
    }
    Some(read)
}

/// Where the next page of `model/list` begins; `None` after the last one.
pub(crate) fn next_cursor(page: &Value) -> Option<&str> {
    let cursor = page.get("nextCursor")?.as_str()?;
    (!cursor.is_empty()).then_some(cursor)
}

fn model(said: &Value) -> Option<ModelChoice> {
    if is_true(said, "hidden") {
        return None;
    }
    let id = ["model", "id"]
        .into_iter()
        .find_map(|key| word(said.get(key)?.as_str()?, MAX_ID))?;
    let default_effort = said.get("defaultReasoningEffort").and_then(effort);
    Some(ModelChoice {
        label: line(said, "displayName", MAX_LABEL_CHARS).unwrap_or_else(|| id.clone()),
        description: line(said, "description", MAX_DESCRIPTION_CHARS),
        efforts: efforts(said),
        default_effort: default_effort.filter(|effort| effort != LONG_RUNNING),
        tiers: tiers(said),
        id,
        ..ModelChoice::default()
    })
}

/// The speeds beside the standard one, in Codex's order.
fn tiers(said: &Value) -> Vec<ModelTier> {
    let listed = said.get("serviceTiers").and_then(Value::as_array);
    let mut read: Vec<ModelTier> = Vec::new();
    for said in listed.into_iter().flatten() {
        let id = said.get("id").and_then(Value::as_str);
        let Some(id) = id.and_then(|id| word(id, MAX_WORD)) else {
            continue;
        };
        if read.len() == MAX_TIERS {
            break;
        }
        if id == STANDARD_TIER || read.iter().any(|known| known.id == id) {
            continue;
        }
        read.push(ModelTier {
            label: line(said, "name", MAX_LABEL_CHARS).unwrap_or_else(|| id.clone()),
            description: line(said, "description", MAX_DESCRIPTION_CHARS),
            id,
        });
    }
    read
}

/// What it says under `key` for people to read.
fn line(said: &Value, key: &str, max_chars: usize) -> Option<String> {
    let text = plain_line(said.get(key)?.as_str()?, max_chars);
    (!is_blank(&text)).then_some(text)
}

/// The efforts a person may pick with the model, lowest first as Codex lists them; `None` when it
/// did not say.
fn efforts(said: &Value) -> Option<Vec<String>> {
    let listed = said.get("supportedReasoningEfforts")?.as_array()?;
    let mut read: Vec<String> = listed
        .iter()
        .filter_map(|said| effort(said.get("reasoningEffort")?))
        .collect();
    if read.is_empty() && !listed.is_empty() {
        return None;
    }
    read.retain(|effort| effort != LONG_RUNNING);
    Some(read)
}

fn effort(said: &Value) -> Option<String> {
    word(said.as_str()?, MAX_WORD)
}

/// The plan in OpenAI's own word, unless that says it does not know.
fn plan(text: &str) -> Option<String> {
    word(text, MAX_WORD).filter(|plan| plan != "unknown")
}

/// One of OpenAI's own words; whole or not at all.
fn word(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    let is_word =
        !text.is_empty() && text.len() <= max && text.bytes().all(|byte| byte.is_ascii_graphic());
    is_word.then(|| text.to_owned())
}

/// An address, if it looks like one and shows every character it has: a part of one would name
/// somebody else.
fn email(text: &str) -> Option<String> {
    let text = text.trim();
    let is_shown = text.len() <= MAX_EMAIL
        && text.contains('@')
        && !text.contains(char::is_whitespace)
        && !hides_characters(text);
    is_shown.then(|| text.to_owned())
}

fn is_true(said: &Value, key: &str) -> bool {
    said.get(key) == Some(&Value::Bool(true))
}

#[cfg(test)]
#[path = "reading_tests.rs"]
mod tests;
