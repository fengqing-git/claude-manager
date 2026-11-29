//! Signing in in the system browser (RFC 8252): a one-shot listener on `127.0.0.1`, PKCE
//! (S256) and a state. The app opens the start address; the server sends the browser back
//! with a one-time code, which the daemon exchanges and keeps exactly as an email sign-in.
//! One sign-in waits at a time: starting another ends it.

mod flow;
mod loopback;
mod page;
mod pkce;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::Language;
use cm_proto::{
    ApiError, AuthStatus, BrowserLink, StartWebSignIn, WebSignIn, WebSignInMethod,
    WebSignInProblem, WebSignInState,
};
use tokio_util::sync::CancellationToken;

use super::Auth;

const START_PATH: &str = "/auth/app";

/// The sign-in in the browser that waits, or the last one that failed.
#[derive(Default)]
pub(super) struct WebSignIns {
    current: Mutex<Option<Current>>,
    next_id: AtomicU64,
}

struct Current {
    id: u64,
    cancel: CancellationToken,
    status: WebSignIn,
}

impl WebSignIns {
    pub(super) fn status(&self) -> Option<WebSignIn> {
        self.lock().as_ref().map(|current| current.status)
    }

    /// Ends whatever waits or failed; whether there was anything.
    pub(super) fn end(&self) -> bool {
        let ended = self.lock().take();
        if let Some(ended) = &ended {
            ended.cancel.cancel();
        }
        ended.is_some()
    }

    /// The sign-in `id` signed in: it ends, unless another one already took its place.
    fn finish(&self, id: u64) {
        if let Some(finished) = self.lock().take_if(|current| current.id == id) {
            finished.cancel.cancel();
        }
    }

    /// A new sign-in waits in place of any other.
    fn begin(&self, method: WebSignInMethod, cancel: CancellationToken) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let replaced = self.lock().replace(Current {
            id,
            cancel,
            status: WebSignIn {
                method,
                state: WebSignInState::Waiting,
                problem: None,
            },
        });
        if let Some(replaced) = replaced {
            replaced.cancel.cancel();
        }
        id
    }

    /// The sign-in `id` failed; false once another one took its place or it was ended.
    fn fail(&self, id: u64, problem: WebSignInProblem) -> bool {
        let mut current = self.lock();
        match current.as_mut() {
            Some(current) if current.id == id => {
                current.status.state = WebSignInState::Failed;
                current.status.problem = Some(problem);
                true
            }
            _ => false,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Current>> {
        // A plain value; consistent after any panic.
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Auth {
    /// Starts a sign-in in the browser and answers the address the app opens; it ends with
    /// the daemon (`shutdown`), another start, `auth.cancelWebSignIn`, or after the time the
    /// intervals allow.
    pub(crate) async fn start_web_sign_in(
        self: &Arc<Self>,
        params: StartWebSignIn,
        shutdown: &CancellationToken,
    ) -> Result<BrowserLink, ApiError> {
        let remote = self.remote()?;
        let secrets = pkce::Secrets::new()
            .map_err(|error| crate::errors::internal("could not start signing in", &error))?;
        let loopback = loopback::Loopback::bind().await.map_err(|error| {
            crate::errors::internal("could not listen for the browser's return", &error)
        })?;
        let language = (remote.interface_language)();
        let mut url = remote.http.config().endpoint(START_PATH);
        url.query_pairs_mut()
            .append_pair("method", params.method.as_str())
            .append_pair("challenge", &secrets.challenge())
            .append_pair("state", secrets.state())
            .append_pair("redirect", &loopback.redirect())
            .append_pair("lang", language_code(language));
        let cancel = shutdown.child_token();
        let id = remote.web.begin(params.method, cancel.clone());
        tracing::info!(method = params.method.as_str(), "signing in in the browser");
        remote.publish();
        tokio::spawn(flow::run(
            Arc::clone(self),
            flow::Flow {
                id,
                secrets,
                loopback,
                cancel,
                timeout: remote.intervals.web_sign_in,
            },
        ));
        Ok(BrowserLink { url: url.into() })
    }

    /// Stops waiting for the browser and forgets a failed sign-in there.
    pub(crate) fn cancel_web_sign_in(&self) -> Result<AuthStatus, ApiError> {
        let remote = self.remote()?;
        if remote.web.end() {
            tracing::info!("stopped waiting for the browser");
        }
        remote.publish();
        Ok(remote.status())
    }
}

/// As the server's `lang=` takes it.
fn language_code(language: Language) -> &'static str {
    match language {
        Language::ZhTw => "zh-TW",
        Language::ZhCn => "zh-CN",
        Language::En => "en",
        Language::Ja => "ja",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_sign_in_ends_the_one_before() {
        let sign_ins = WebSignIns::default();
        let first_cancel = CancellationToken::new();
        let first = sign_ins.begin(WebSignInMethod::Github, first_cancel.clone());
        assert_eq!(
            sign_ins.status().map(|status| status.state),
            Some(WebSignInState::Waiting)
        );
        let second_cancel = CancellationToken::new();
        let second = sign_ins.begin(WebSignInMethod::Google, second_cancel.clone());
        assert!(first_cancel.is_cancelled());
        assert!(!second_cancel.is_cancelled());
        // The first one can no longer say how it ended.
        assert!(!sign_ins.fail(first, WebSignInProblem::TimedOut));
        assert_eq!(
            sign_ins.status(),
            Some(WebSignIn {
                method: WebSignInMethod::Google,
                state: WebSignInState::Waiting,
                problem: None,
            })
        );
        assert!(sign_ins.fail(second, WebSignInProblem::AccessDenied));
        assert_eq!(
            sign_ins.status().and_then(|status| status.problem),
            Some(WebSignInProblem::AccessDenied)
        );
        assert!(sign_ins.end());
        assert!(second_cancel.is_cancelled());
        assert_eq!(sign_ins.status(), None);
        assert!(!sign_ins.end());
    }
}
