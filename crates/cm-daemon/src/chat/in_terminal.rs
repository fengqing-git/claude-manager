//! One place at a time for a conversation whose agent runs a program for each (`docs/agy.md`):
//! the app's, or the agent's own in a terminal. Two of them know nothing of one another, and the
//! one that writes last takes away what the other wrote. So a terminal claims the conversation
//! before the app's program ends for it, and nothing here takes it up until the terminal is
//! through with it.
//!
//! What a terminal has open, the account's Linux says: also of one that somebody opened by hand,
//! and after this app started again. The claim is for the moments when Linux cannot say so yet.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use async_trait::async_trait;
use cm_model::{InstanceId, Provider};
use cm_proto::chat::ChatRef;
use cm_proto::{ApiError, ErrorCode};
use tokio::time::{Instant, sleep};

use super::agy::Elsewhere;
use super::archive::model_id;
use super::service::{ChatService, Live};
use crate::daemon::Daemon;

/// How long a terminal that is on its way out may take: about half a second, measured with agy
/// 1.6.6.
const CLOSES_WITHIN: Duration = Duration::from_secs(3);
const LOOK_AGAIN: Duration = Duration::from_millis(200);
/// How long whoever wants it next waits for a terminal that is over to give it back, which reads in
/// first what was said there.
const GIVEN_BACK_WITHIN: Duration = Duration::from_secs(20);

/// Who has a conversation open in the account's Linux.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OpenInLinux {
    /// The agent's own program in a terminal.
    pub(crate) terminal: bool,
    /// Any other program, as the one this app runs.
    pub(crate) other: bool,
}

/// Looks into an account's Linux; into one that does not run, where nothing is open, too.
#[async_trait]
pub(crate) trait LooksInLinux: Send + Sync {
    async fn open_in(&self, account: InstanceId, session: &str) -> Result<OpenInLinux, ApiError>;
}

#[async_trait]
impl Elsewhere for InTerminal {
    async fn refuse(&self, account: InstanceId, conversation: &str) -> Result<(), ApiError> {
        Self::refuse(self, account, conversation).await
    }
}

#[async_trait]
impl LooksInLinux for Weak<Daemon> {
    async fn open_in(&self, account: InstanceId, session: &str) -> Result<OpenInLinux, ApiError> {
        let account = self
            .upgrade()
            .and_then(|daemon| daemon.instances.get(account)?.account().cloned());
        let Some(account) = account else {
            return Ok(OpenInLinux::default());
        };
        match account.agy_open(session).await {
            Ok(open) => Ok(OpenInLinux {
                terminal: open.in_terminal,
                other: open.elsewhere,
            }),
            Err(error) if error.code == ErrorCode::InstanceNotRunning => Ok(OpenInLinux::default()),
            Err(error) => Err(error),
        }
    }
}

/// What a claim is for just now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Claimed {
    ForTerminal,
    /// The terminal is over.
    GivenBack,
}

type Claims = HashMap<(InstanceId, String), Claimed>;

#[derive(Default)]
pub(crate) struct InTerminal {
    claimed: Mutex<Claims>,
    looks: OnceLock<Arc<dyn LooksInLinux>>,
}

/// Held for as long as a terminal has the conversation, or is about to.
pub(crate) struct TerminalClaim {
    all: Arc<InTerminal>,
    of: (InstanceId, String),
}

impl TerminalClaim {
    /// The terminal is over: whoever wants the conversation next waits for the claim to go.
    pub(crate) fn give_back(&self) {
        let _ = self.all.lock().insert(self.of.clone(), Claimed::GivenBack);
    }
}

impl Drop for TerminalClaim {
    fn drop(&mut self) {
        self.all.lock().remove(&self.of);
    }
}

/// The conversation goes on in a terminal, where nobody but whoever sits at it can say more.
pub(crate) fn open_in_terminal(provider: Provider) -> ApiError {
    ApiError::new(
        ErrorCode::ConversationInUse,
        "the conversation goes on in a terminal",
    )
    .with_param("place", "terminal")
    .with_param("provider", provider.name())
}

impl InTerminal {
    pub(crate) fn look_with(&self, looks: Arc<dyn LooksInLinux>) {
        let _ = self.looks.set(looks);
    }

    fn lock(&self) -> MutexGuard<'_, Claims> {
        self.claimed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn claimed(&self, account: InstanceId, session: &str) -> Option<Claimed> {
        self.lock().get(&(account, session.to_owned())).copied()
    }

    pub(super) fn is_claimed(&self, account: InstanceId, session: &str) -> bool {
        self.claimed(account, session).is_some()
    }

    /// Whether whoever has wanted it since `asked` has waited long enough for it.
    fn is_given_up(&self, account: InstanceId, session: &str, asked: Instant) -> bool {
        let within = match self.claimed(account, session) {
            Some(Claimed::GivenBack) => GIVEN_BACK_WITHIN,
            Some(Claimed::ForTerminal) | None => CLOSES_WITHIN,
        };
        asked.elapsed() >= within
    }

    /// Who has it open in Linux, which no claim tells.
    pub(crate) async fn open_in_linux(
        &self,
        account: InstanceId,
        session: &str,
    ) -> Result<OpenInLinux, ApiError> {
        match self.looks.get() {
            Some(looks) => looks.open_in(account, session).await,
            None => Ok(OpenInLinux::default()),
        }
    }

    /// Whether a terminal has it, or is about to.
    pub(crate) async fn is_there(
        &self,
        account: InstanceId,
        session: &str,
    ) -> Result<bool, ApiError> {
        Ok(self.is_claimed(account, session)
            || self.open_in_linux(account, session).await?.terminal)
    }

    /// Refuses a conversation that a terminal has, before anything of this app takes it up. One
    /// that closes right now is waited for.
    pub(crate) async fn refuse(&self, account: InstanceId, session: &str) -> Result<(), ApiError> {
        let asked = Instant::now();
        while self.is_there(account, session).await? {
            if self.is_given_up(account, session, asked) {
                return Err(open_in_terminal(Provider::Antigravity));
            }
            sleep(LOOK_AGAIN).await;
        }
        Ok(())
    }

    /// Whether no terminal has it open in Linux any more, soon after the one that did is over. One
    /// that cannot be asked, as when the account stopped with it, has nothing open.
    pub(crate) async fn until_over(&self, account: InstanceId, session: &str) -> bool {
        let deadline = Instant::now() + CLOSES_WITHIN;
        while let Ok(OpenInLinux { terminal: true, .. }) =
            self.open_in_linux(account, session).await
        {
            if Instant::now() >= deadline {
                return false;
            }
            sleep(LOOK_AGAIN).await;
        }
        true
    }

    /// Claims it so that nobody takes it up here or in a terminal, unless somebody has already.
    async fn hold(
        self: &Arc<Self>,
        account: InstanceId,
        session: &str,
    ) -> Result<TerminalClaim, ApiError> {
        let asked = Instant::now();
        loop {
            if let Some(claim) = self.try_claim(account, session) {
                return Ok(claim);
            }
            if self.is_given_up(account, session, asked) {
                return Err(open_in_terminal(Provider::Antigravity));
            }
            sleep(LOOK_AGAIN).await;
        }
    }

    /// Claims it for a terminal, unless another one has it.
    pub(crate) async fn claim(
        self: &Arc<Self>,
        account: InstanceId,
        session: &str,
    ) -> Result<TerminalClaim, ApiError> {
        let asked = Instant::now();
        loop {
            if let Some(claim) = self.try_claim(account, session)
                && !self.open_in_linux(account, session).await?.terminal
            {
                return Ok(claim);
            }
            if self.is_given_up(account, session, asked) {
                return Err(open_in_terminal(Provider::Antigravity));
            }
            sleep(LOOK_AGAIN).await;
        }
    }

    fn try_claim(self: &Arc<Self>, account: InstanceId, session: &str) -> Option<TerminalClaim> {
        let of = (account, session.to_owned());
        let mut claimed = self.lock();
        if claimed.contains_key(&of) {
            return None;
        }
        claimed.insert(of.clone(), Claimed::ForTerminal);
        Some(TerminalClaim {
            all: Arc::clone(self),
            of,
        })
    }
}

impl ChatService {
    /// Refuses to take up what a terminal has. Linux takes its time to answer, so this comes
    /// before the lock of `starts`, and [`Self::refuse_what_is_claimed`] under it. One that runs
    /// here already is for whoever asks to join.
    pub(super) async fn refuse_what_is_in_terminal(
        &self,
        chat: &ChatRef,
        provider: Provider,
    ) -> Result<(), ApiError> {
        let account = model_id(chat.instance);
        let runs = |live: &Arc<Live>| live.runner.status().borrow().ended.is_none();
        match provider {
            Provider::Claude | Provider::Codex => Ok(()),
            Provider::Antigravity => match self.live_session(account, &chat.session) {
                Some(live) if runs(&live) => Ok(()),
                _ => self.in_terminal.refuse(account, &chat.session).await,
            },
        }
    }

    pub(super) fn refuse_what_is_claimed(&self, chat: &ChatRef) -> Result<(), ApiError> {
        if self
            .in_terminal
            .is_claimed(model_id(chat.instance), &chat.session)
        {
            return Err(open_in_terminal(Provider::Antigravity));
        }
        Ok(())
    }

    /// Claims `session` for a terminal. A start under way has its runner in the table, or was
    /// refused, once this returns.
    pub(crate) async fn claim_for_terminal(
        &self,
        account: InstanceId,
        session: &str,
    ) -> Result<TerminalClaim, ApiError> {
        let claim = self.in_terminal.claim(account, session).await?;
        drop(self.starts.lock().await);
        Ok(claim)
    }

    /// The same for as long as something is done to it that nobody may have it open for. Whether
    /// Linux has it open, the caller asks.
    pub(crate) async fn hold(
        &self,
        account: InstanceId,
        session: &str,
    ) -> Result<TerminalClaim, ApiError> {
        let claim = self.in_terminal.hold(account, session).await?;
        drop(self.starts.lock().await);
        Ok(claim)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    const OTHER: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    /// A Linux in which a terminal has the conversation until `until`.
    struct Linux {
        until: Instant,
        answers: bool,
    }

    #[async_trait]
    impl LooksInLinux for Linux {
        async fn open_in(&self, _: InstanceId, session: &str) -> Result<OpenInLinux, ApiError> {
            if !self.answers {
                return Err(ApiError::internal("Linux does not answer"));
            }
            Ok(OpenInLinux {
                terminal: session == SESSION && Instant::now() < self.until,
                other: false,
            })
        }
    }

    fn with(seconds: u64, answers: bool) -> Arc<InTerminal> {
        let all = Arc::new(InTerminal::default());
        let until = Instant::now() + Duration::from_secs(seconds);
        all.look_with(Arc::new(Linux { until, answers }));
        all
    }

    fn place(refused: Result<impl Sized, ApiError>) -> Option<String> {
        let error = refused.err()?;
        assert_eq!(error.code, ErrorCode::ConversationInUse);
        error.param("place").map(str::to_owned)
    }

    #[tokio::test(start_paused = true)]
    async fn what_a_terminal_has_is_taken_up_by_nothing_until_it_is_through() {
        let all = with(0, true);
        let account = InstanceId::generate();
        let claim = all.claim(account, SESSION).await.unwrap();
        assert_eq!(
            place(all.refuse(account, SESSION).await).as_deref(),
            Some("terminal")
        );
        assert_eq!(
            place(all.claim(account, SESSION).await).as_deref(),
            Some("terminal")
        );
        // Another conversation, and the same id in another account, are none of its business.
        all.refuse(account, OTHER).await.unwrap();
        all.refuse(InstanceId::generate(), SESSION).await.unwrap();
        drop(claim);
        all.refuse(account, SESSION).await.unwrap();
        all.claim(account, SESSION).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn whoever_takes_it_up_waits_for_a_terminal_that_is_over_to_give_it_back() {
        let all = with(0, true);
        let account = InstanceId::generate();
        let claim = all.claim(account, SESSION).await.unwrap();
        claim.give_back();
        let given_back = async {
            // Longer than a terminal takes to close, as what was said there is read in.
            sleep(CLOSES_WITHIN * 3).await;
            assert!(all.is_claimed(account, SESSION));
            drop(claim);
        };
        let (taken, ()) = tokio::join!(all.refuse(account, SESSION), given_back);
        taken.unwrap();
    }

    /// What a new terminal does for it, or a deletion.
    async fn next(
        all: &Arc<InTerminal>,
        account: InstanceId,
        is_terminal: bool,
    ) -> Result<TerminalClaim, ApiError> {
        if is_terminal {
            all.claim(account, SESSION).await
        } else {
            all.hold(account, SESSION).await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn so_do_the_next_terminal_and_a_deletion() {
        let all = with(0, true);
        let account = InstanceId::generate();
        for is_terminal in [true, false] {
            let claim = all.claim(account, SESSION).await.unwrap();
            claim.give_back();
            let given_back = async {
                sleep(CLOSES_WITHIN * 3).await;
                drop(claim);
            };
            let (next, ()) = tokio::join!(next(&all, account, is_terminal), given_back);
            assert!(next.is_ok(), "{is_terminal}: {:?}", next.err());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_that_long_for_one_that_goes_on() {
        let all = with(0, true);
        let account = InstanceId::generate();
        let _goes_on = all.claim(account, SESSION).await.unwrap();
        for is_terminal in [true, false] {
            let asked = Instant::now();
            let refused = next(&all, account, is_terminal).await;
            assert_eq!(place(refused).as_deref(), Some("terminal"));
            assert!(
                asked.elapsed() <= CLOSES_WITHIN + LOOK_AGAIN,
                "{is_terminal}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_held_goes_on_nowhere_and_what_a_terminal_has_is_not_held() {
        let all = with(0, false);
        let account = InstanceId::generate();
        // Linux is not asked, which says nothing here.
        let held = all.hold(account, SESSION).await.unwrap();
        assert_eq!(
            place(all.hold(account, SESSION).await).as_deref(),
            Some("terminal")
        );
        assert!(all.is_claimed(account, SESSION));
        drop(held);
        all.hold(account, SESSION).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_somebody_opened_by_hand_counts_too() {
        let all = with(60, true);
        let account = InstanceId::generate();
        assert!(all.is_there(account, SESSION).await.unwrap());
        assert_eq!(
            place(all.refuse(account, SESSION).await).as_deref(),
            Some("terminal")
        );
        assert_eq!(
            place(all.claim(account, SESSION).await).as_deref(),
            Some("terminal")
        );
        assert!(
            !all.is_claimed(account, SESSION),
            "nothing stays of a claim in vain"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_terminal_that_closes_right_now_is_waited_for() {
        let all = with(1, true);
        let account = InstanceId::generate();
        all.refuse(account, SESSION).await.unwrap();
        let claim = all.claim(account, SESSION).await.unwrap();
        let waits = tokio::spawn({
            let all = Arc::clone(&all);
            async move { all.refuse(account, SESSION).await }
        });
        sleep(Duration::from_secs(1)).await;
        drop(claim);
        waits.await.unwrap().unwrap();
    }

    /// Whoever cannot tell must not go on as if nobody had it.
    #[tokio::test(start_paused = true)]
    async fn a_linux_that_does_not_answer_is_no_leave_to_go_on() {
        let all = with(0, false);
        let account = InstanceId::generate();
        let refused = all.refuse(account, SESSION).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::Internal);
        assert!(all.claim(account, SESSION).await.is_err());
        assert!(!all.is_claimed(account, SESSION));
    }
}
