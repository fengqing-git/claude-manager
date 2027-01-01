//! An account with Google's agy on the simulated runtime, as the app's windows see it and as a
//! test brings things about there.

use cm_client::Client;
use cm_daemon::testing::{self, AgyPerson, GuestAgy};
use cm_model::{InstanceId, Provider};
use cm_proto::method::{self, Unary};
use cm_proto::{
    ApiError, InstanceQuota, ProviderKey, ProviderModels, ProviderQuota, ProviderSetup,
    ProviderSignIn, ProviderSignInStep, ProviderSignInWay, ProviderStatus, ProviderTarget,
    RemoveProvider, SetProviderChatLimit, SignInToProvider, SubmitProviderCode,
};

use super::codex::{create_with, start, status, target, window};
use super::{TestDaemon, eventually, fast_timing};

pub const AGY: Provider = Provider::Antigravity;
/// The release the simulated runtime has.
pub const VERSION: &str = "1.6.6";
/// What the simulated Google page shows whoever is to bring a code back, and who that signs in.
pub const CODE: &str = "4/made-up-code";
pub const ZOE: &str = "zoe@example.com";
pub const KEY: &str = "made-up-key-0123456789";

/// The account `Work`, which has Claude and agy unless told otherwise, and a window that looks at
/// it.
pub struct Work {
    pub daemon: TestDaemon,
    pub window: Client,
    pub id: InstanceId,
}

impl Work {
    /// It has not started yet.
    pub async fn new() -> Self {
        Self::having(&[Provider::Claude, AGY]).await
    }

    pub async fn having(has: &[Provider]) -> Self {
        let daemon = TestDaemon::start().await;
        let window = window(&daemon).await;
        let id = create_with(&window, "Work", has).await;
        Self { daemon, window, id }
    }

    /// It runs with agy installed, and nobody is signed in.
    pub async fn installed() -> Self {
        let work = Self::new().await;
        start(&work.window, work.id).await;
        work.until(|agy| agy.setup == ProviderSetup::Ready && agy.sign_in == signed_out())
            .await;
        work
    }

    /// It runs, and agy goes by the key [`KEY`].
    pub async fn with_key() -> Self {
        let work = Self::installed().await;
        work.sign_in(with_key(KEY, None)).await.unwrap();
        work
    }

    /// It runs, and the Google account with this email is signed in to agy.
    pub async fn signed_in(email: &str) -> Self {
        let work = Self::new().await;
        work.guest().set_person(AgyPerson::Account(email.into()));
        start(&work.window, work.id).await;
        // Who it is only the program can tell, and nobody runs it before somebody looks.
        let nameless = ProviderSignIn::Account {
            email: None,
            plan: None,
        };
        work.until(|agy| agy.setup == ProviderSetup::Ready && agy.sign_in == nameless)
            .await;
        assert_eq!(work.guest().take_runs(), [""; 0]);
        let looked = work.ask::<method::ProviderRefresh>().await.unwrap();
        assert_eq!(looked.sign_in, account(email));
        work
    }

    /// What goes on in its Linux.
    pub fn guest(&self) -> GuestAgy {
        testing::guest_agy(self.daemon.paths.data_dir(), self.id).unwrap()
    }

    pub async fn agy(&self) -> ProviderStatus {
        agy(&self.window, self.id).await.unwrap()
    }

    /// Waits until its agy is as `is_so` says.
    pub async fn until(&self, is_so: impl Fn(&ProviderStatus) -> bool) {
        eventually(|| async { is_so(&self.agy().await) }).await;
    }

    /// A request about its agy that says nothing else.
    pub async fn ask<M: Unary<Params = ProviderTarget>>(&self) -> Result<M::Output, ApiError> {
        let instance = self.id.to_string();
        let provider = AGY;
        let asked = ProviderTarget { instance, provider };
        self.window.call::<M>(asked).await
    }

    pub async fn sign_in(&self, way: ProviderSignInWay) -> Result<ProviderStatus, ApiError> {
        let asked = SignInToProvider {
            instance: self.id.to_string(),
            provider: AGY,
            way,
        };
        self.window.call::<method::ProviderSignInStart>(asked).await
    }

    /// Begins to sign in with a Google account, and waits until it is the person's turn.
    pub async fn await_person(&self, way: ProviderSignInWay) {
        self.sign_in(way).await.unwrap();
        self.until(is_waiting).await;
    }

    pub async fn submit(&self, code: &str) -> Result<ProviderStatus, ApiError> {
        let asked = SubmitProviderCode {
            instance: self.id.to_string(),
            provider: AGY,
            code: code.into(),
        };
        self.window.call::<method::ProviderSubmitCode>(asked).await
    }

    pub async fn set_chat_limit(&self, limit: Option<u32>) -> Result<ProviderStatus, ApiError> {
        let asked = SetProviderChatLimit {
            instance: self.id.to_string(),
            provider: AGY,
            limit,
        };
        let set = self.window.call::<method::ProviderSetChatLimit>(asked);
        set.await
    }

    pub async fn models(&self) -> ProviderModels {
        self.ask::<method::ProviderModelsGet>().await.unwrap()
    }

    /// What of its quota is known, as every window reads it.
    pub async fn quota(&self) -> Option<ProviderQuota> {
        let asked = target(self.id);
        let quota: InstanceQuota = self
            .window
            .call::<method::InstanceQuotaGet>(asked)
            .await
            .unwrap();
        quota.providers.into_iter().next()
    }

    /// Its removal, with where it put what nobody knew.
    pub async fn remove(&self, deletes_records: bool) -> Result<Option<String>, ApiError> {
        let asked = RemoveProvider {
            instance: self.id.to_string(),
            provider: AGY,
            deletes_records,
        };
        let removed = self.window.call::<method::InstanceRemoveProvider>(asked);
        removed.await.map(|removed| removed.set_aside)
    }

    pub async fn ready(&self) -> Result<(), ApiError> {
        let data = self.daemon.paths.data_dir();
        testing::agy_ready(data, self.id).await.unwrap()
    }

    /// What it shows at once.
    pub fn hear(&self, heard: testing::AgyHeard) -> ProviderStatus {
        testing::hear_of_agy(self.daemon.paths.data_dir(), self.id, heard).unwrap()
    }

    pub fn sign_ins(&self) -> u64 {
        testing::agy_sign_ins(self.daemon.paths.data_dir(), self.id).unwrap()
    }

    /// A daemon that starts again with what this one leaves, and the same disk in its Linux.
    pub async fn restart(self) -> Self {
        let before = self.guest();
        let Self { daemon, id, .. } = self;
        let daemon = TestDaemon::start_in(daemon.stop().await, fast_timing()).await;
        let window = window(&daemon).await;
        let work = Self { daemon, window, id };
        if let Some(guest) = testing::guest_agy(work.daemon.paths.data_dir(), id) {
            before.goes_on_as(&guest);
        }
        work
    }
}

/// `None` for an account without it.
pub async fn agy(client: &Client, id: InstanceId) -> Option<ProviderStatus> {
    let shown = status(client, id).await.providers;
    shown.into_iter().find(|shown| shown.provider == AGY)
}

pub fn with_key(key: &str, base_url: Option<&str>) -> ProviderSignInWay {
    ProviderSignInWay::ApiKey {
        key: ProviderKey::new(key.to_owned()),
        base_url: base_url.map(str::to_owned),
    }
}

pub fn signed_out() -> ProviderSignIn {
    ProviderSignIn::SignedOut
}

pub fn account(email: &str) -> ProviderSignIn {
    ProviderSignIn::Account {
        email: Some(email.into()),
        plan: None,
    }
}

/// Whoever signed in here, which is when the program tells their plan.
pub fn signed_in_here(email: &str) -> ProviderSignIn {
    ProviderSignIn::Account {
        email: Some(email.into()),
        plan: Some("Antigravity Starter Quota".into()),
    }
}

pub fn by_key(host: Option<&str>) -> ProviderSignIn {
    ProviderSignIn::ApiKey {
        host: host.map(str::to_owned),
    }
}

/// How far the sign-in under way is.
pub fn step(agy: &ProviderStatus) -> Option<&ProviderSignInStep> {
    agy.signing_in.as_ref().map(|signing_in| &signing_in.step)
}

/// Whether the person is to sign in now.
pub fn is_waiting(agy: &ProviderStatus) -> bool {
    matches!(step(agy), Some(ProviderSignInStep::Waiting))
}
