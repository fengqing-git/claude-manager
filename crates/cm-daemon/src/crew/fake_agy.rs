//! The accounts' Antigravity for the crew's tests, each as the test says it stands.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use cm_model::{Instance, InstanceId, Provider};
use cm_proto::{
    ApiError, BrowserStatus, ProviderChatLimit, ProviderModels, ProviderProblem, ProviderQuota,
    ProviderQuotaGroup, ProviderQuotaWindow, ProviderSetup, ProviderSignIn, ProviderSignInWay,
    ProviderStatus, QuotaWindowKind,
};
use jiff::Timestamp;
use tokio::sync::broadcast;

use crate::providers::accounts::{ProviderAccounts, ProviderNews, Removed};

pub(super) const GEMINI: &str = "gemini";
pub(super) const OTHER: &str = "other";

pub(super) fn signed_in() -> ProviderSignIn {
    ProviderSignIn::Account {
        email: Some("me@example.com".into()),
        plan: None,
    }
}

pub(super) fn with_key() -> ProviderSignIn {
    ProviderSignIn::ApiKey { host: None }
}

pub(super) fn status(sign_in: ProviderSignIn) -> ProviderStatus {
    ProviderStatus {
        setup: ProviderSetup::Ready,
        sign_in,
        chat_limit: Some(ProviderChatLimit { limit: 2, usual: 2 }),
        ..ProviderStatus::unread(Provider::Antigravity)
    }
}

/// One group's five hours, `percent` used until `resets_at`.
pub(super) fn group(id: &str, percent: u8, resets_at: Option<Timestamp>) -> ProviderQuotaGroup {
    ProviderQuotaGroup {
        id: id.into(),
        name: None,
        windows: vec![ProviderQuotaWindow {
            kind: QuotaWindowKind::FiveHour,
            percent,
            resets_at,
            minutes: Some(300),
        }],
        is_reached: percent >= 100,
    }
}

pub(super) fn quota(groups: Vec<ProviderQuotaGroup>) -> ProviderQuota {
    ProviderQuota {
        provider: Provider::Antigravity,
        groups,
        plan: None,
        read_at: Some(Timestamp::now()),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An account it says nothing of has none.
pub(super) struct Agys {
    states: Mutex<HashMap<InstanceId, ProviderStatus>>,
    quotas: Mutex<HashMap<InstanceId, ProviderQuota>>,
    default_model: Mutex<Option<String>>,
    /// Why none gets ready, if a test says so.
    refusal: Mutex<Option<ApiError>>,
    sign_ins: Mutex<HashMap<InstanceId, u64>>,
    /// Whose quota was to be read.
    needed: Mutex<HashSet<InstanceId>>,
    /// Who was to get ready, in order.
    readied: Mutex<Vec<InstanceId>>,
    changes: broadcast::Sender<InstanceId>,
}

impl Agys {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            states: Mutex::default(),
            quotas: Mutex::default(),
            default_model: Mutex::default(),
            refusal: Mutex::default(),
            sign_ins: Mutex::default(),
            needed: Mutex::default(),
            readied: Mutex::default(),
            changes: broadcast::channel(16).0,
        })
    }

    pub(super) fn stands(&self, account: InstanceId, status: ProviderStatus) {
        lock(&self.states).insert(account, status);
        let _ = self.changes.send(account);
    }

    /// Somebody signs in to it, or out.
    pub(super) fn sign(&self, account: InstanceId, sign_in: ProviderSignIn) {
        *lock(&self.sign_ins).entry(account).or_default() += 1;
        self.stands(account, status(sign_in));
    }

    /// The account heard of `problem`, or that it is over.
    pub(super) fn has(&self, account: InstanceId, problem: Option<ProviderProblem>) {
        let known = lock(&self.states).get(&account).cloned();
        let known = known.expect("it stands somehow");
        self.stands(account, ProviderStatus { problem, ..known });
    }

    pub(super) fn reads(&self, account: InstanceId, quota: ProviderQuota) {
        lock(&self.quotas).insert(account, quota);
        let _ = self.changes.send(account);
    }

    pub(super) fn picks(&self, model: &str) {
        *lock(&self.default_model) = Some(model.into());
    }

    pub(super) fn refuses(&self, error: ApiError) {
        *lock(&self.refusal) = Some(error);
    }

    /// Whose quota was asked for since this was last asked.
    pub(super) fn needed(&self) -> HashSet<InstanceId> {
        std::mem::take(&mut *lock(&self.needed))
    }

    pub(super) fn readied(&self) -> Vec<InstanceId> {
        lock(&self.readied).clone()
    }
}

#[async_trait]
impl ProviderAccounts for Agys {
    fn status(&self, account: InstanceId) -> Option<ProviderStatus> {
        lock(&self.states).get(&account).cloned()
    }

    fn models(&self, account: InstanceId) -> ProviderModels {
        ProviderModels {
            default_model: lock(&self.default_model).clone(),
            instance: account,
            provider: Provider::Antigravity,
            models: Vec::new(),
            read_at: None,
        }
    }

    fn quota(&self, account: InstanceId) -> Option<ProviderQuota> {
        lock(&self.quotas).get(&account).cloned()
    }

    fn is_up(&self, _: InstanceId) -> bool {
        true
    }

    fn sign_ins(&self, account: InstanceId) -> u64 {
        let sign_ins = lock(&self.sign_ins);
        sign_ins.get(&account).copied().unwrap_or_default()
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    async fn ready(&self, account: InstanceId) -> Result<(), ApiError> {
        lock(&self.readied).push(account);
        lock(&self.refusal).clone().map_or(Ok(()), Err)
    }

    fn need_quota(&self, account: InstanceId) {
        lock(&self.needed).insert(account);
    }

    fn heard(&self, _: InstanceId, _: ProviderNews) {}

    async fn sign_in(
        &self,
        _: &Instance,
        _: ProviderSignInWay,
    ) -> Result<ProviderStatus, ApiError> {
        Err(persons())
    }

    async fn open_sign_in_page(&self, _: &Instance) -> Result<BrowserStatus, ApiError> {
        Err(persons())
    }

    async fn submit_code(&self, _: &Instance, _: String) -> Result<ProviderStatus, ApiError> {
        Err(persons())
    }

    async fn cancel_sign_in(&self, _: &Instance) -> Result<(), ApiError> {
        Err(persons())
    }

    async fn sign_out(&self, _: &Instance) -> Result<ProviderStatus, ApiError> {
        Err(persons())
    }

    async fn refresh(&self, _: &Instance) -> Result<ProviderStatus, ApiError> {
        Err(persons())
    }

    async fn try_again(&self, _: &Instance) -> Result<ProviderStatus, ApiError> {
        Err(persons())
    }

    async fn set_chat_limit(
        &self,
        _: &Instance,
        _: Option<u32>,
    ) -> Result<ProviderStatus, ApiError> {
        Err(persons())
    }

    async fn add(&self, _: InstanceId) -> Result<Instance, ApiError> {
        Err(persons())
    }

    async fn remove(&self, _: &Instance, _: bool) -> Result<Removed, ApiError> {
        Err(persons())
    }
}

/// What the crew never does itself.
fn persons() -> ApiError {
    ApiError::invalid_request("only a person does that")
}
