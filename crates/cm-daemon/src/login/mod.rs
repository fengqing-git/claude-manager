//! Signing in to Claude on another device.
//!
//! 1. Claude Code inside Linux asks to open a page; cm-guest catches the request in the
//!    terminal output. Pages on the sign-in sites become pending requests (`login.requested`),
//!    and the app is brought up if no window of it listens.
//! 2. The request's link sends the browser to Claude Code's manual sign-in page instead of
//!    its listener on `localhost`, so it works in any browser: the app hands it on, the user
//!    signs in on the phone and pastes the code shown there into Claude Code.
//!
//! Where the accounts' browser is Google Chrome in their Linux (`crate::guest_browser`),
//! `localhost` is Claude Code's own: its link keeps the listener's redirect, the request is
//! shown there at once, and signing in finishes without a code.
//!
//! A request ends when a client dismisses it, the session that asked ends, or after a while
//! (`login.finished`). Addresses are logged without their query, which holds the state.

mod urls;

pub(crate) use urls::{has_listener_redirect, is_authorization, is_manual_sign_in};

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_model::{InstanceId, LoginRequestId, Profile, SessionId};
use cm_platform::AppLaunch;
use cm_proto::{Event, LoginFinished, LoginOutcome, LoginRequest};
use jiff::Timestamp;
use tokio::sync::watch;
use url::Url;

use crate::errors::Chain;
use crate::events::EventBus;
use crate::options::AppOpener;

/// Sign-in links are short-lived; one left this long is not coming back.
const REQUEST_LIFETIME: Duration = Duration::from_secs(15 * 60);
const MAX_PENDING_PER_ACCOUNT: usize = 4;
const MAX_PENDING: usize = 16;
/// Ended requests remembered so that dismissing one again is not an error.
const REMEMBERED_ENDINGS: usize = 32;

pub(crate) struct Logins {
    events: EventBus,
    /// The app to bring up when no window of it listens.
    app_id: &'static str,
    open_app: AppOpener,
    gui_clients: watch::Sender<usize>,
    state: Mutex<State>,
    myself: Weak<Logins>,
}

#[derive(Default)]
struct State {
    pending: Vec<Pending>,
    ended: VecDeque<LoginRequestId>,
    /// Sessions that sign Claude Code in for the app (`crate::engines`).
    expected: HashMap<SessionId, Expected>,
}

/// The one page such a session may ask for.
struct Expected {
    /// The account it is for, when that is known.
    email: Option<String>,
    /// What it asked for, kept for as long as the session.
    asked: Option<LoginRequest>,
}

struct Pending {
    request: LoginRequest,
    session: SessionId,
}

impl Logins {
    pub(crate) fn new(events: EventBus, profile: Profile, open_app: AppOpener) -> Arc<Self> {
        Arc::new_cyclic(|myself| Self {
            events,
            app_id: profile.app_id(),
            open_app,
            gui_clients: watch::Sender::new(0),
            state: Mutex::new(State::default()),
            myself: myself.clone(),
        })
    }

    /// Claude Code in `session` asked to open `url`. Anything but a sign-in page is ignored.
    /// Whether `url` became a new pending sign-in.
    pub(crate) fn opened(&self, instance: InstanceId, session: SessionId, url: &Url) -> bool {
        self.request(instance, session, url, urls::with_manual_redirect(url))
    }

    /// [`Self::opened`] where the account's browser is in its Linux: the page keeps Claude
    /// Code's own redirect to its listener there, so signing in finishes by itself.
    pub(crate) fn opened_in_linux(
        &self,
        instance: InstanceId,
        session: SessionId,
        url: &Url,
    ) -> bool {
        self.request(instance, session, url, url.clone())
    }

    /// `url` was asked for; `page` is the link handed on for it.
    fn request(&self, instance: InstanceId, session: SessionId, url: &Url, page: Url) -> bool {
        let is_expected = self
            .state()
            .expected
            .get(&session)
            .is_none_or(|expected| urls::is_authorization(&page, expected.email.as_deref()));
        if !is_expected {
            tracing::warn!(%instance, address = %urls::redacted(url), "ignoring a page that is not the sign-in asked for");
            return false;
        }
        if !urls::is_sign_in_page(&page) {
            tracing::warn!(%instance, address = %urls::redacted(url), "ignoring a page that is not a Claude sign-in page");
            return false;
        }
        let request = LoginRequest {
            request_id: LoginRequestId::generate(),
            instance,
            url: page.into(),
            created_at: Timestamp::now(),
        };
        let mut dropped = Vec::new();
        {
            let mut state = self.state();
            let is_repeat = state
                .pending
                .iter()
                .any(|pending| pending.session == session && pending.request.url == request.url);
            if is_repeat {
                return false;
            }
            // Only the newest few per account (and overall) stay pending.
            while state
                .pending
                .iter()
                .filter(|p| p.request.instance == instance)
                .count()
                >= MAX_PENDING_PER_ACCOUNT
                || state.pending.len() >= MAX_PENDING
            {
                let oldest = state
                    .pending
                    .iter()
                    .position(|p| p.request.instance == instance)
                    .unwrap_or(0);
                dropped.push(state.pending.remove(oldest).request);
            }
            if let Some(expected) = state.expected.get_mut(&session) {
                // One page for one sign-in, whatever else its program asks for.
                if expected.asked.is_some() {
                    return false;
                }
                expected.asked = Some(request.clone());
            }
            state.pending.push(Pending {
                request: request.clone(),
                session,
            });
        }
        for old in dropped {
            self.ended(&old, LoginOutcome::Expired);
        }
        tracing::info!(%instance, request = %request.request_id, address = %urls::redacted(url), "Claude Code asked to sign in");
        let id = request.request_id;
        self.events.publish(Event::LoginRequested(request));
        self.expire_later(id);
        self.bring_up_app_unless_watched();
        true
    }

    /// Opens the app when no window of it listens to events, so it can show what one of them
    /// would have.
    pub(crate) fn bring_up_app_unless_watched(&self) {
        if *self.gui_clients.borrow() == 0 {
            self.bring_up_app();
        }
    }

    /// How many windows of the app listen to events.
    pub(crate) fn listening(&self) -> watch::Receiver<usize> {
        self.gui_clients.subscribe()
    }

    /// Opens the app for a small window alone: its main window stays away, and so does the
    /// focus. Whether the app could be opened.
    pub(crate) async fn open_app_in_background(&self) -> bool {
        let app_id = self.app_id;
        let open_app = Arc::clone(&self.open_app);
        let opened =
            tokio::task::spawn_blocking(move || open_app(app_id, AppLaunch::InBackground)).await;
        match opened {
            Ok(Ok(())) => {
                tracing::info!("opened the app out of the way, as no window of it listened");
                true
            }
            Ok(Err(error)) => {
                tracing::warn!(error = %Chain(&error), "could not open the app out of the way");
                false
            }
            Err(_) => false,
        }
    }

    /// `session` signs Claude Code in for the app: it may ask for the official page alone, once,
    /// for `email` when that is given.
    pub(crate) fn expect(&self, session: SessionId, email: Option<String>) {
        self.state()
            .expected
            .insert(session, Expected { email, asked: None });
    }

    /// Whether `session` signs Claude Code in for the app.
    pub(crate) fn is_expected(&self, session: SessionId) -> bool {
        self.state().expected.contains_key(&session)
    }

    /// The expected session whose page the request is.
    pub(crate) fn session_of(&self, id: LoginRequestId) -> Option<SessionId> {
        self.state()
            .expected
            .iter()
            .find(|(_, expected)| {
                expected
                    .asked
                    .as_ref()
                    .is_some_and(|asked| asked.request_id == id)
            })
            .map(|(session, _)| *session)
    }

    /// The page an expected session asked for, opened since or not.
    pub(crate) fn last_of(&self, session: SessionId) -> Option<LoginRequest> {
        self.state()
            .expected
            .get(&session)
            .and_then(|expected| expected.asked.clone())
    }

    /// The session ended, so its sign-in can no longer finish.
    pub(crate) fn session_ended(&self, session: SessionId) {
        let ended: Vec<LoginRequest> = {
            let mut state = self.state();
            state.expected.remove(&session);
            let (gone, kept) = std::mem::take(&mut state.pending)
                .into_iter()
                .partition(|pending| pending.session == session);
            state.pending = kept;
            gone.into_iter().map(|pending| pending.request).collect()
        };
        for request in ended {
            self.ended(&request, LoginOutcome::Expired);
        }
    }

    /// Pending requests, oldest first.
    pub(crate) fn pending(&self) -> Vec<LoginRequest> {
        self.state()
            .pending
            .iter()
            .map(|pending| pending.request.clone())
            .collect()
    }

    /// Whether the request was pending not long ago and has ended since.
    pub(crate) fn has_ended(&self, id: LoginRequestId) -> bool {
        self.state().ended.contains(&id)
    }

    /// Ends a pending request; false if it was no longer pending.
    pub(crate) fn finish(&self, id: LoginRequestId, outcome: LoginOutcome) -> bool {
        let request = {
            let mut state = self.state();
            let Some(index) = state
                .pending
                .iter()
                .position(|p| p.request.request_id == id)
            else {
                return false;
            };
            state.pending.remove(index).request
        };
        self.ended(&request, outcome);
        true
    }

    /// The accounts' browser is no longer in their Linux: sign-ins whose page keeps Claude
    /// Code's redirect to its listener there cannot finish on this computer and end; those
    /// with a code to paste work anywhere and stay.
    pub(crate) fn end_in_linux(&self) {
        let ended: Vec<LoginRequest> = {
            let mut state = self.state();
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.pending)
                .into_iter()
                .partition(|pending| !urls::is_manual_sign_in(&pending.request.url));
            state.pending = kept;
            gone.into_iter().map(|pending| pending.request).collect()
        };
        for request in ended {
            self.ended(&request, LoginOutcome::Expired);
        }
    }

    /// Counts a window of the app that listens to events until the guard drops.
    pub(crate) fn gui_client(self: &Arc<Self>) -> GuiClient {
        self.gui_clients.send_modify(|count| *count += 1);
        GuiClient {
            logins: Arc::clone(self),
        }
    }

    fn ended(&self, request: &LoginRequest, outcome: LoginOutcome) {
        {
            let mut state = self.state();
            if state.ended.len() >= REMEMBERED_ENDINGS {
                state.ended.pop_front();
            }
            state.ended.push_back(request.request_id);
        }
        tracing::info!(instance = %request.instance, request = %request.request_id, ?outcome, "a sign-in request ended");
        self.events.publish(Event::LoginFinished(LoginFinished {
            request_id: request.request_id,
            instance: request.instance,
            outcome,
        }));
    }

    fn expire_later(&self, id: LoginRequestId) {
        let logins = self.myself.clone();
        tokio::spawn(async move {
            tokio::time::sleep(REQUEST_LIFETIME).await;
            if let Some(logins) = logins.upgrade() {
                logins.finish(id, LoginOutcome::Expired);
            }
        });
    }

    /// Opens the app; if that fails, the link Claude Code printed still works.
    fn bring_up_app(&self) {
        let app_id = self.app_id;
        let open_app = Arc::clone(&self.open_app);
        tokio::task::spawn_blocking(move || match open_app(app_id, AppLaunch::InFront) {
            Ok(()) => tracing::info!("opened the app, as no window of it listened"),
            Err(error) => {
                tracing::info!(error = %Chain(&error), "could not open the app");
            }
        });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every change leaves the lists consistent, even one interrupted by a panic.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A subscribed window of the app; dropping it stops counting it.
pub(crate) struct GuiClient {
    logins: Arc<Logins>,
}

impl Drop for GuiClient {
    fn drop(&mut self) {
        self.logins.gui_clients.send_modify(|count| *count -= 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logins() -> (Arc<Logins>, tokio::sync::broadcast::Receiver<Event>) {
        let events = EventBus::new();
        let receiver = events.subscribe();
        let logins = Logins::new(events, Profile::Dev, Arc::new(|_, _| Ok(())));
        (logins, receiver)
    }

    fn page(state: &str) -> Url {
        Url::parse(&format!("https://claude.ai/oauth/authorize?state={state}")).unwrap()
    }

    #[tokio::test]
    async fn sign_in_pages_become_pending_until_their_session_ends() {
        let (logins, mut events) = logins();
        let instance = InstanceId::generate();
        let session = SessionId::generate();
        assert!(!logins.opened(
            instance,
            session,
            &Url::parse("https://example.com/").unwrap(),
        ));
        assert!(logins.pending().is_empty());
        assert!(logins.opened(instance, session, &page("a")));
        assert!(
            !logins.opened(instance, session, &page("a")),
            "a repeat is not new"
        );
        assert_eq!(logins.pending().len(), 1);
        let Ok(Event::LoginRequested(request)) = events.recv().await else {
            panic!("a request is announced");
        };
        assert_eq!(request.instance, instance);
        assert!(!logins.has_ended(request.request_id));
        logins.session_ended(session);
        assert!(logins.pending().is_empty());
        let Ok(Event::LoginFinished(finished)) = events.recv().await else {
            panic!("its end is announced");
        };
        assert_eq!(finished.outcome, LoginOutcome::Expired);
        assert!(logins.has_ended(request.request_id));
        assert!(!logins.has_ended(LoginRequestId::generate()));
    }

    #[tokio::test]
    async fn requests_carry_the_manual_redirect() {
        let (logins, _events) = logins();
        let instance = InstanceId::generate();
        let session = SessionId::generate();
        let local = "https://claude.ai/oauth/authorize?code=true\
            &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback&state=s";
        logins.opened(instance, session, &Url::parse(local).unwrap());
        // The same link through the other spelling of the listener is the same request.
        let numeric = local.replace("localhost", "127.0.0.1");
        logins.opened(instance, session, &Url::parse(&numeric).unwrap());
        let pending = logins.pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(
            pending[0].url,
            "https://claude.ai/oauth/authorize?code=true\
                &redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback&state=s"
        );
    }

    #[tokio::test]
    async fn a_request_for_linuxs_browser_keeps_claude_codes_redirect() {
        let (logins, _events) = logins();
        let instance = InstanceId::generate();
        let session = SessionId::generate();
        let local = "https://claude.ai/oauth/authorize?code=true\
            &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback&state=s";
        assert!(logins.opened_in_linux(instance, session, &Url::parse(local).unwrap()));
        assert_eq!(logins.pending()[0].url, local);
        // Only sign-in pages, as ever.
        assert!(!logins.opened_in_linux(
            instance,
            session,
            &Url::parse("https://example.com/oauth/authorize").unwrap(),
        ));
        assert!(!logins.is_expected(session));
        logins.expect(session, None);
        assert!(logins.is_expected(session));
    }

    #[tokio::test]
    async fn only_a_few_requests_stay_pending() {
        let (logins, _events) = logins();
        let instance = InstanceId::generate();
        for index in 0..10 {
            logins.opened(instance, SessionId::generate(), &page(&index.to_string()));
        }
        let pending = logins.pending();
        assert_eq!(pending.len(), MAX_PENDING_PER_ACCOUNT);
        assert!(pending.last().unwrap().url.ends_with("state=9"));

        for _ in 0..MAX_PENDING {
            logins.opened(InstanceId::generate(), SessionId::generate(), &page("x"));
        }
        assert_eq!(logins.pending().len(), MAX_PENDING);
    }
}
