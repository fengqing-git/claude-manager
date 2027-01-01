//! Signing an account's agy in: with a key of the person's, or with a Google account on Google's
//! page in the account's own Google Chrome, which goes back to agy by itself or shows a code to
//! bring back. The official program does the latter; this starts it, shows the page, and shows
//! how it goes (`ProviderStatus.signing_in`).
//!
//! What there was before is only cleared once the new one is there. A key, the address of the
//! page and the code let somebody in: none of them is ever logged, saved or shown.

use std::pin::pin;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use cm_instance::AgyKept;
use cm_model::{Instance, InstanceId};
use cm_proto::{
    ApiError, DesktopApp, ErrorCode, ProviderKey, ProviderSignIn, ProviderSignInKind,
    ProviderSignInStep, ProviderSigningIn, provider,
};
use jiff::{SignedDuration, Timestamp};
use secrecy::SecretString;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use url::Url;

use super::known::Known;
use super::line::Line;
use super::login::{End, Login};
use super::project::Project;
use super::turns::Turn;
use super::{AGY, refusal};
use crate::errors::internal;
use crate::guest_browser::{GuestBrowser, OwnPage, WaitingPage};
use crate::instance::{not_running, up};
use crate::providers::end_conversations;
use crate::runtime::AgyLoginWay;

/// How long somebody takes on the page, at most.
const LIMIT: Duration = Duration::from_secs(10 * 60);
/// How long the program takes to say where the page is.
const PAGE_LIMIT: Duration = Duration::from_secs(60);
/// How long the program has at least for a code that was brought: it asks Google twice then, and
/// needs some ten seconds.
const CODE_LIMIT: Duration = Duration::from_secs(60);
/// How long the next sign-in waits for the program of the one before to be gone, which could
/// still sign somebody in.
const END_LIMIT: Duration = Duration::from_secs(15);
/// The whole address that the page went back to is taken as well.
const MAX_CODE: usize = 4_096;

/// A sign-in under way, or one that failed and still shows. Dropping it gives it up.
pub(super) struct Attempt {
    started_at: Timestamp,
    /// Where the person signs in, while they are awaited there.
    page: Option<Page>,
    /// Takes the code, once.
    code: Option<mpsc::Sender<SecretString>>,
    _given_up: DropGuard,
}

/// Once this is dropped, the account's Google Chrome does not get the page any more; one that has
/// it keeps it.
struct Page {
    url: Url,
    waiting: Option<WaitingPage>,
}

impl Page {
    /// Shows it in the account's Google Chrome, and once only however often it was asked for
    /// before that opens.
    fn show(&mut self, browser: &GuestBrowser, instance: InstanceId) {
        self.take_back();
        self.waiting = browser.show(instance, Some(&self.url));
    }

    fn take_back(&mut self) {
        if let Some(waiting) = self.waiting.take() {
            waiting.take_back();
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.take_back();
    }
}

impl Line {
    /// Keeps `key` in Linux, which starts for it, and has agy go by it from its next start on.
    /// Whether Google takes it shows with the first message. All is as it was where this fails.
    pub(super) async fn sign_in_with_key(
        self: &Arc<Self>,
        instance: Instance,
        key: ProviderKey,
        base_url: Option<String>,
    ) -> Result<(), ApiError> {
        let started_at = Timestamp::now();
        let turn = self.learn(|known| {
            // Whoever is at Google's page gives that up; one that begins from here on goes on.
            let turn = self.take_over();
            known.signing_in = Some(ProviderSigningIn {
                way: ProviderSignInKind::ApiKey,
                step: ProviderSignInStep::Starting {
                    is_preparing_browser: false,
                },
                started_at,
            });
            turn
        });
        let turn = turn.await.ok_or_else(|| provider::missing(AGY))?;
        let line = Arc::clone(self);
        // To its end, whoever still waits for it: what is saved has to show.
        let kept = tokio::spawn(async move {
            // Whoever signs in some other way gives that up first.
            let _turn = turn.await;
            let kept = line.keep_key(&instance, &key, base_url.as_deref()).await;
            // Whoever asked for it hears why it is not there.
            line.stop_showing(started_at).await;
            kept
        });
        kept.await
            .map_err(|error| internal("keeping the key for agy stopped", &error))?
    }

    async fn keep_key(
        self: &Arc<Self>,
        instance: &Instance,
        key: &ProviderKey,
        base_url: Option<&str>,
    ) -> Result<(), ApiError> {
        let auth = Arc::clone(&self.daemon()?.auth);
        let _linux = up(instance, &self.handle, &auth).await?;
        {
            let _alone = self.looked.lock().await;
            let before = self.account.agy_kept().await;
            let saved = self.account.save_agy_key(key, base_url).await;
            self.learn(|known| known.take_settings(&saved)).await;
            saved?;
            let host = base_url.and_then(host_of);
            self.learn(|known| known.signed_in(ProviderSignIn::ApiKey { host }))
                .await;
            if !matches!(before, Ok(AgyKept::Nothing | AgyKept::ApiKey { .. }))
                && let Err(error) = self.account.forget_agy_account().await
            {
                // agy goes by the key whatever else is there.
                tracing::warn!(instance = %self.id, code = %error.code, "an account's agy is still signed in to Google beside its key");
            }
        }
        self.look_soon();
        Ok(())
    }

    /// Begins to sign in with a Google account, in place of whatever sign-in there is. How it goes
    /// shows by itself.
    pub(super) async fn sign_in(
        self: &Arc<Self>,
        instance: Instance,
        way: AgyLoginWay,
    ) -> Result<(), ApiError> {
        if self.shutdown.is_cancelled() {
            return Err(ApiError::disconnected());
        }
        let given_up = self.shutdown.child_token();
        let (started_at, turn) = {
            let mut attempt = self.attempt();
            let now = Timestamp::now();
            // Clients tell one from the next by it.
            let started_at = attempt.as_ref().map_or(now, |before| {
                now.max(before.started_at + SignedDuration::from_millis(1))
            });
            *attempt = Some(Attempt {
                started_at,
                page: None,
                code: None,
                _given_up: given_up.clone().drop_guard(),
            });
            (started_at, self.turns.next())
        };
        self.show_begun(started_at, kind_of(way)).await;
        let line = Arc::clone(self);
        tokio::spawn(async move {
            // The one before is given up first.
            let _turn = turn.await;
            run(line, instance, way, started_at, given_up).await;
        });
        Ok(())
    }

    /// Shows that the sign-in of `started_at` begins.
    pub(super) async fn show_begun(&self, started_at: Timestamp, way: ProviderSignInKind) {
        let step = ProviderSignInStep::Starting {
            is_preparing_browser: false,
        };
        self.learn(|known| {
            // Another may have taken its place by now, or somebody gave it up.
            if self.is_under_way(started_at) {
                known.signing_in = Some(ProviderSigningIn {
                    way,
                    step,
                    started_at,
                });
            }
        })
        .await;
    }

    /// Shows the page where the sign-in under way waits for the person once more.
    pub(super) fn show_sign_in_page(&self) -> Result<(), ApiError> {
        let daemon = self.daemon()?;
        let mut attempt = self.attempt();
        let page = attempt.as_mut().and_then(|attempt| attempt.page.as_mut());
        let page = page.ok_or_else(|| ApiError::not_found("sign-in", self.id))?;
        page.show(&daemon.guest_browser, self.id);
        Ok(())
    }

    /// Hands the code that the page showed to the program, which takes one. Nothing happens where
    /// none is waited for: it was handed in already, or the sign-in is over.
    pub(super) async fn submit_code(&self, code: &str) -> Result<(), ApiError> {
        let code = code.trim();
        let is_word = (1..=MAX_CODE).contains(&code.len())
            && code.bytes().all(|byte| byte.is_ascii_graphic());
        if !is_word {
            let error = ApiError::invalid_request("the code is not valid");
            return Err(error.with_param("field", "code"));
        }
        let waiting = {
            let mut attempt = self.attempt();
            attempt
                .as_mut()
                .and_then(|attempt| Some((attempt.started_at, attempt.code.take()?)))
        };
        let Some((started_at, lines)) = waiting else {
            return Ok(());
        };
        self.show_step(started_at, ProviderSignInStep::Checking)
            .await;
        // One that ended meanwhile says so itself.
        let _ = lines.send(SecretString::from(code)).await;
        Ok(())
    }

    /// Nothing shows of it any more at once; the program ends a moment later.
    pub(super) async fn give_up_sign_in(&self) {
        self.drop_sign_in();
        self.show_given_up().await;
    }

    async fn show_given_up(&self) {
        self.learn(|known| {
            // The next one may have begun by now. A key on its way is not given up.
            if self.attempt().is_none() {
                known
                    .signing_in
                    .take_if(|one| one.way != ProviderSignInKind::ApiKey);
            }
        })
        .await;
    }

    pub(super) fn drop_sign_in(&self) {
        let attempt = self.attempt().take();
        drop(attempt);
    }

    /// Gives up the sign-in under way, for the turn after it. At once, or one that begins only
    /// then could come before this, which would wait until somebody finished that.
    fn take_over(&self) -> Turn {
        let mut attempt = self.attempt();
        *attempt = None;
        self.turns.next()
    }

    /// Clears both the key and the Google account, once what still goes by them has ended.
    pub(super) async fn sign_out(self: &Arc<Self>) -> Result<(), ApiError> {
        let turn = self.take_over();
        self.show_given_up().await;
        let line = Arc::clone(self);
        let forgotten = tokio::spawn(async move {
            let _turn = turn.await;
            line.forget_all().await
        });
        forgotten
            .await
            .map_err(|error| internal("signing agy out stopped", &error))?
    }

    async fn forget_all(self: &Arc<Self>) -> Result<(), ApiError> {
        // First: a program that still runs could keep its sign-in once more.
        if let Ok(daemon) = self.daemon() {
            end_conversations(&daemon, self.id, AGY).await;
        }
        let _alone = self.looked.lock().await;
        let key = self.account.forget_agy_key().await;
        let account = self.account.forget_agy_account().await;
        let is_key_gone = match &key {
            Ok(()) => true,
            // That is told too, and the key went first.
            Err(error) => error.code == ErrorCode::ProviderSettingsBroken,
        };
        if is_key_gone && account.is_ok() {
            self.learn(|known| {
                known.signed_out();
                known.take_settings(&key);
            })
            .await;
        } else {
            // One of the two may be gone.
            self.look_soon();
        }
        account?;
        if is_key_gone { Ok(()) } else { key }
    }

    /// Something changed just now: who it is by the official program's word, their models and
    /// their quota follow.
    pub(super) fn look_soon(self: &Arc<Self>) {
        let line = Arc::clone(self);
        let changed = Instant::now();
        tokio::spawn(async move {
            // It says itself what it could not read.
            let _ = tokio::select! {
                () = line.shutdown.cancelled() => Ok(()),
                looked = line.look_again(changed) => looked,
            };
        });
    }

    fn attempt(&self) -> MutexGuard<'_, Option<Attempt>> {
        self.attempt.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_under_way(&self, started_at: Timestamp) -> bool {
        let attempt = self.attempt();
        attempt
            .as_ref()
            .is_some_and(|attempt| attempt.started_at == started_at)
    }

    /// The attempt that began at `started_at` waits for the person at `url`, which opens by
    /// itself. One that was given up by now opens nothing.
    fn await_at(
        &self,
        started_at: Timestamp,
        url: Url,
        code: Option<mpsc::Sender<SecretString>>,
    ) -> Result<(), ApiError> {
        let daemon = self.daemon()?;
        self.with_attempt(started_at, |attempt| {
            attempt.code = code;
            let page = attempt.page.insert(Page { url, waiting: None });
            page.show(&daemon.guest_browser, self.id);
        });
        Ok(())
    }

    /// The attempt that began at `started_at` waits for nobody any more.
    fn await_nobody(&self, started_at: Timestamp) {
        self.with_attempt(started_at, |attempt| {
            (attempt.page, attempt.code) = (None, None);
        });
    }

    /// Changes the attempt that began at `started_at`, unless it was given up or another took its
    /// place.
    fn with_attempt(&self, started_at: Timestamp, change: impl FnOnce(&mut Attempt)) {
        let mut attempt = self.attempt();
        if let Some(attempt) = attempt.as_mut()
            && attempt.started_at == started_at
        {
            change(attempt);
        }
    }

    async fn show_step(&self, started_at: Timestamp, step: ProviderSignInStep) {
        self.learn(|known| {
            if let Some(signing_in) = shown(known, started_at) {
                signing_in.step = step;
            }
        })
        .await;
    }

    /// The page is open. Which way it is, is for the program to say.
    async fn show_waiting(&self, started_at: Timestamp, way: AgyLoginWay) {
        self.learn(|known| {
            if let Some(signing_in) = shown(known, started_at) {
                (signing_in.way, signing_in.step) = (kind_of(way), ProviderSignInStep::Waiting);
            }
        })
        .await;
    }

    /// Whether the code was brought, which the program looks at now.
    fn has_code(&self, started_at: Timestamp) -> bool {
        let attempt = self.attempt();
        let attempt = attempt.as_ref();
        attempt.is_some_and(|attempt| attempt.started_at == started_at && attempt.code.is_none())
    }

    async fn stop_showing(&self, started_at: Timestamp) {
        self.learn(|known| known.ended(started_at)).await;
    }
}

fn kind_of(way: AgyLoginWay) -> ProviderSignInKind {
    match way {
        AgyLoginWay::Browser => ProviderSignInKind::Browser,
        AgyLoginWay::Code => ProviderSignInKind::Code,
    }
}

/// What shows of the attempt that began at `started_at`.
fn shown(known: &mut Known, started_at: Timestamp) -> Option<&mut ProviderSigningIn> {
    let signing_in = known.signing_in.as_mut();
    signing_in.filter(|signing_in| signing_in.started_at == started_at)
}

/// With its port, where the address names one: as Linux tells it of a key that is kept.
fn host_of(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

async fn run(
    line: Arc<Line>,
    instance: Instance,
    way: AgyLoginWay,
    started_at: Timestamp,
    given_up: CancellationToken,
) {
    let mut program = Program::default();
    let end = given_up
        .run_until_cancelled(steps(&line, &instance, way, started_at, &mut program))
        .await;
    line.await_nobody(started_at);
    if let Some(gone) = program.gone {
        let _ = tokio::time::timeout(END_LIMIT, gone.cancelled()).await;
    }
    if let Some(page) = program.page
        && matches!(end, Some(Err(End::Failed(_))))
    {
        page.had_none();
    }
    match end {
        // Given up just as somebody signed in, they are.
        None | Some(Ok(())) => line.look_soon(),
        Some(Err(End::Gone)) => line.stop_showing(started_at).await,
        Some(Err(End::Failed(error))) => {
            let is_of_the_settings = error.code == ErrorCode::ProviderSettingsBroken;
            let step = ProviderSignInStep::Failed { error };
            line.show_step(started_at, step).await;
            if is_of_the_settings {
                // Somebody may be signed in all the same, whom they hide.
                line.look_soon();
            }
        }
    }
}

/// The official program, where it came to that.
#[derive(Default)]
struct Program {
    /// Done once it is.
    gone: Option<CancellationToken>,
    /// It may ask Linux's browser for its page until then, also when it was given up.
    page: Option<OwnPage>,
}

/// Until somebody signed in, and shows.
async fn steps(
    line: &Arc<Line>,
    instance: &Instance,
    way: AgyLoginWay,
    started_at: Timestamp,
    program: &mut Program,
) -> Result<(), End> {
    let auth = Arc::clone(&line.daemon()?.auth);
    super::ready::install(instance, &line.handle, &auth).await?;
    // Linux must not stop for being idle while somebody is at the page.
    let _linux = line.handle.hold().await?;
    tokio::select! {
        biased;
        // The program ends with Linux, which is no failure of the sign-in.
        () = line.stopped() => Err(End::Gone),
        end = in_linux(line, instance, way, started_at, program) => end,
    }
}

async fn in_linux(
    line: &Line,
    instance: &Instance,
    way: AgyLoginWay,
    started_at: Timestamp,
    program: &mut Program,
) -> Result<(), End> {
    let settings = line.account.check_agy_settings().await;
    line.learn(|known| known.take_settings(&settings)).await;
    settings?;
    if !line.account.has_browser().await {
        let is_preparing_browser = true;
        let step = ProviderSignInStep::Starting {
            is_preparing_browser,
        };
        line.show_step(started_at, step).await;
        line.account
            .prepare_desktop(DesktopApp::Chrome, &mut |_| {})
            .await?;
    }
    let account = instance.command();
    if way == AgyLoginWay::Browser {
        let daemon = line.daemon()?;
        program.page = Some(daemon.guest_browser.own_sign_in(line.id));
    }
    let project = Project::kept(line).await;
    let started = line.account.agy_login(way).await?;
    let mut login = Login::new(started, way, account.clone());
    program.gone = Some(login.gone());
    let page = tokio::time::timeout(PAGE_LIMIT, login.page())
        .await
        .map_err(|_| End::Failed(timed_out(&account)))??;
    if let Some(own) = &program.page {
        own.is_at(&page);
    }
    let way = login.way();
    let code = (way == AgyLoginWay::Code).then(|| login.lines());
    line.await_at(started_at, page, code)?;
    line.show_waiting(started_at, way).await;
    let who = {
        let mut signed_in = pin!(login.signed_in());
        let mut end = tokio::time::timeout(LIMIT, &mut signed_in).await;
        if end.is_err() && way == AgyLoginWay::Code && line.has_code(started_at) {
            end = tokio::time::timeout(CODE_LIMIT, signed_in).await;
        }
        end.map_err(|_| End::Failed(timed_out(&account)))??
    };
    drop(login);
    line.await_nobody(started_at);
    show_signed_in(line, who, project, started_at).await
}

/// Who signed in shows together with that nothing goes on any more, or it would look as if the
/// sign-in had come to nothing.
async fn show_signed_in(
    line: &Line,
    who: ProviderSignIn,
    project: Option<Project>,
    started_at: Timestamp,
) -> Result<(), End> {
    let _alone = line.looked.lock().await;
    if let Some(project) = project {
        project.forget_for(line, &who).await;
    }
    // Whether there was a key or not: while its settings name one, agy has nobody signed in.
    let forgotten = line.account.forget_agy_key().await;
    line.learn(|known| known.take_settings(&forgotten)).await;
    forgotten?;
    // Where it did not name them, the look that comes next does.
    line.learn(|known| {
        known.signed_in(who);
        known.ended(started_at);
    })
    .await;
    Ok(())
}

fn timed_out(account: &str) -> ApiError {
    let message = "nobody signed in to agy in time";
    refusal(ErrorCode::ProviderSignInTimedOut, message, account)
}

/// What whoever asks for something that needs Linux hears while that is off.
pub(super) fn ensure_running(line: &Line, instance: &Instance) -> Result<(), ApiError> {
    if line.is_running() {
        Ok(())
    } else {
        Err(not_running(instance))
    }
}
