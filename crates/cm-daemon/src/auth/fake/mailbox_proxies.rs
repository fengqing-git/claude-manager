//! The company's proxies for mailboxes (`docs/monitoring.md`, 「公司管理的代理」), as the backend
//! serves them: the admin sets a mailbox's proxy (SOCKS5 fields or a share link), which bumps
//! its revision. To Apps from [`PROXY_FLOOR`] on, the answer to `POST /v1/monitoring/events`
//! always ends with `proxies` (`[]` when there is nothing): one entry, sorted by address, for
//! each seat in `present` that is listed, bound to the caller and has a revision the caller
//! hasn't acknowledged. `POST /v1/monitoring/proxy-applied` acknowledges one, only ever
//! moving forward; a mailbox that isn't listed or bound to the caller is `not_found`. A
//! mailbox is bound to the first user that reports it.

use serde::Deserialize;
use serde_json::{Value, json};

use super::failure::Failure;
use super::http::{Call, Reply};
use super::session::Caller;
use super::state::{State, normalize_email};
use crate::update::version::Version;

/// The first App version the server offers proxies to.
pub(super) const PROXY_FLOOR: &str = "0.1.32";

/// A mailbox's proxy as the admin set it last.
pub(super) struct MailboxProxy {
    revision: u64,
    proxy: Option<Value>,
    link: Option<String>,
    applied: u64,
}

/// What a test sees of a mailbox's proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FakeMailboxProxy {
    pub revision: u64,
    /// The last revision the App acknowledged.
    pub applied: u64,
}

/// The offers for an answer to a report with `present`, from an App of `version`.
pub(super) fn offers(
    state: &mut State,
    caller: &Caller,
    present: &[String],
    version: Option<&str>,
) -> Option<Vec<Value>> {
    let monitoring = &mut state.monitoring;
    for email in present.iter().map(|email| normalize_email(email)) {
        if monitoring.mailboxes.contains(&email) {
            monitoring
                .bound
                .entry(email)
                .or_insert_with(|| caller.user_id.clone());
        }
    }
    let floor = Version::parse(&monitoring.proxy_floor)?;
    if version
        .and_then(Version::parse)
        .is_none_or(|version| version < floor)
    {
        return None;
    }
    let mut seats: Vec<String> = present
        .iter()
        .map(|email| normalize_email(email))
        .filter(|email| {
            monitoring.mailboxes.contains(email)
                && monitoring.bound.get(email) == Some(&caller.user_id)
        })
        .collect();
    seats.sort();
    seats.dedup();
    let offers = seats
        .into_iter()
        .filter_map(|email| {
            let proxy = monitoring.proxies.get(&email)?;
            (proxy.revision > proxy.applied).then(|| {
                json!({
                    "email": email,
                    "revision": proxy.revision,
                    "proxy": proxy.proxy,
                    "proxyLink": proxy.link,
                })
            })
        })
        .collect();
    Some(offers)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppliedBody {
    email: Value,
    revision: Value,
}

/// `POST /v1/monitoring/proxy-applied`.
pub(super) fn applied(state: &mut State, caller: &Caller, call: &Call) -> Result<Reply, Failure> {
    let body: AppliedBody = call.json()?;
    let email = body
        .email
        .as_str()
        .filter(|email| (1..=320).contains(&email.len()))
        .map(normalize_email)
        .ok_or_else(|| Failure::invalid("email must be an address").with_param("field", "email"))?;
    let revision = body
        .revision
        .as_u64()
        .filter(|revision| i64::try_from(*revision).is_ok())
        .ok_or_else(|| {
            Failure::invalid("revision must be a whole number").with_param("field", "revision")
        })?;
    let monitoring = &mut state.monitoring;
    if !monitoring.mailboxes.contains(&email)
        || monitoring.bound.get(&email) != Some(&caller.user_id)
    {
        return Err(Failure::not_found());
    }
    let proxy = monitoring
        .proxies
        .get_mut(&email)
        .ok_or_else(Failure::not_found)?;
    if revision > proxy.revision {
        return Err(Failure::invalid("no such revision").with_param("field", "revision"));
    }
    proxy.applied = proxy.applied.max(revision);
    monitoring.acknowledgments.push((email, revision));
    Reply::json(&json!({}))
}

impl super::FakeAccountServer {
    /// The admin sets the mailbox's proxy to a SOCKS5 server, which bumps its revision.
    pub fn set_mailbox_proxy(
        &self,
        email: &str,
        host: &str,
        port: u16,
        credentials: Option<(&str, &str)>,
    ) {
        let (username, password) = credentials.unzip();
        let proxy = json!({
            "host": host,
            "port": port,
            "username": username,
            "password": password,
        });
        self.set_mailbox(email, Some(proxy), None);
    }

    /// The admin sets the mailbox's proxy as a share link or Xray outbound JSON.
    pub fn set_mailbox_proxy_link(&self, email: &str, link: &str) {
        self.set_mailbox(email, None, Some(link.to_owned()));
    }

    fn set_mailbox(&self, email: &str, proxy: Option<Value>, link: Option<String>) {
        let mut state = self.lock();
        let entry = state
            .monitoring
            .proxies
            .entry(normalize_email(email))
            .or_insert(MailboxProxy {
                revision: 0,
                proxy: None,
                link: None,
                applied: 0,
            });
        entry.revision += 1;
        entry.proxy = proxy;
        entry.link = link;
    }

    pub fn mailbox_proxy(&self, email: &str) -> Option<FakeMailboxProxy> {
        self.lock()
            .monitoring
            .proxies
            .get(&normalize_email(email))
            .map(|proxy| FakeMailboxProxy {
                revision: proxy.revision,
                applied: proxy.applied,
            })
    }

    /// Every acknowledgment taken, `(mailbox, revision)`, oldest first; repeats included.
    pub fn mailbox_acknowledgments(&self) -> Vec<(String, u64)> {
        self.lock().monitoring.acknowledgments.clone()
    }

    /// The App lost track of the mailbox's acknowledgment, so its revision is offered again.
    pub fn forget_mailbox_acknowledgment(&self, email: &str) {
        if let Some(proxy) = self
            .lock()
            .monitoring
            .proxies
            .get_mut(&normalize_email(email))
        {
            proxy.applied = 0;
        }
    }

    /// The first App version offered proxies (the backend's is [`PROXY_FLOOR`]).
    pub fn set_mailbox_proxy_floor(&self, version: &str) {
        self.lock().monitoring.proxy_floor = version.to_owned();
    }
}
