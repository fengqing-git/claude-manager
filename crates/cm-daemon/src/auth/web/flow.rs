//! One sign-in in the browser, from listening to signed in (or why not): connections are
//! read side by side, strays get a page and are otherwise ignored, and the first callback with
//! the right state ends the listening. Only then is a code exchanged.

use std::sync::Arc;
use std::time::Duration;

use cm_model::Language;
use cm_proto::WebSignInProblem;
use serde::Serialize;
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::loopback::{self, Callback, Loopback, Request};
use super::page::{Outcome, Page};
use super::pkce::Secrets;
use crate::auth::Auth;
use crate::auth::client::{Call, decode};
use crate::auth::errors::ServerError;
use crate::auth::service::Remote;
use crate::auth::wire::{AuthResult, Device};

const TOKEN_PATH: &str = "/v1/auth/app/token";
/// Connections read at once; more wait to be accepted.
const MAX_CONNECTIONS: usize = 16;

pub(super) struct Flow {
    pub(super) id: u64,
    pub(super) secrets: Secrets,
    pub(super) loopback: Loopback,
    pub(super) cancel: CancellationToken,
    pub(super) timeout: Duration,
}

/// How the listening ended.
enum Waited {
    Cancelled,
    TimedOut,
    /// The callback with the right state, and its connection to answer on.
    Returned(TcpStream, Returned),
}

enum Returned {
    Code(Zeroizing<String>),
    Problem(WebSignInProblem),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenRequest<'a> {
    code: &'a str,
    verifier: &'a str,
    device: &'a Device,
}

impl std::fmt::Debug for TokenRequest<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TokenRequest")
            .finish_non_exhaustive()
    }
}

pub(super) async fn run(auth: Arc<Auth>, flow: Flow) {
    let Some(remote) = auth.remote.as_ref() else {
        return;
    };
    let language = (remote.interface_language)();
    let (stream, returned) = match wait(&flow, language).await {
        Waited::Cancelled => return,
        Waited::TimedOut => {
            tracing::info!("the browser did not come back in time");
            fail(remote, flow.id, WebSignInProblem::TimedOut);
            return;
        }
        Waited::Returned(stream, returned) => (stream, returned),
    };
    // The listener closes here: one valid callback is all it takes.
    drop(flow.loopback);
    let code = match returned {
        Returned::Problem(problem) => {
            tracing::info!(
                problem = problem.as_str(),
                "the browser came back without signing in"
            );
            fail(remote, flow.id, problem);
            loopback::answer(stream, Page::new(Outcome::Failed(problem), language)).await;
            return;
        }
        Returned::Code(code) => code,
    };
    // Past this point the sign-in finishes even if it was ended meanwhile: the person did
    // sign in in the browser, and the code works only once.
    match exchange(remote, &code, &flow.secrets).await {
        Ok(()) => {
            remote.web.finish(flow.id);
            remote.publish();
            tracing::info!("signed in to Claude Manager in the browser");
            loopback::answer(stream, Page::new(Outcome::SignedIn, language)).await;
            remote.sync().await;
        }
        Err(problem) => {
            tracing::warn!(
                problem = problem.as_str(),
                "could not finish signing in in the browser"
            );
            fail(remote, flow.id, problem);
            loopback::answer(stream, Page::new(Outcome::Failed(problem), language)).await;
        }
    }
}

fn fail(remote: &Remote, id: u64, problem: WebSignInProblem) {
    if remote.web.fail(id, problem) {
        remote.publish();
    }
}

async fn wait(flow: &Flow, language: Language) -> Waited {
    let deadline = tokio::time::sleep(flow.timeout);
    tokio::pin!(deadline);
    let mut reading: JoinSet<Option<(TcpStream, Request)>> = JoinSet::new();
    let mut answering = JoinSet::new();
    loop {
        tokio::select! {
            () = flow.cancel.cancelled() => return Waited::Cancelled,
            () = &mut deadline => return Waited::TimedOut,
            accepted = flow.loopback.accept(), if reading.len() < MAX_CONNECTIONS => {
                match accepted {
                    Ok(mut stream) => {
                        reading.spawn(async move {
                            let request = loopback::read(&mut stream).await?;
                            Some((stream, request))
                        });
                    }
                    Err(error) => {
                        tracing::debug!(%error, "could not accept a connection from the browser");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
            Some(read) = reading.join_next(), if !reading.is_empty() => {
                let Ok(Some((stream, request))) = read else {
                    continue;
                };
                match judge(request, &flow.secrets) {
                    Ok(returned) => return Waited::Returned(stream, returned),
                    Err(outcome) => {
                        answering.spawn(loopback::answer(stream, Page::new(outcome, language)));
                    }
                }
            }
            Some(_) = answering.join_next(), if !answering.is_empty() => {}
        }
    }
}

/// What a request means for the sign-in: the callback it waits for, or a page for anything
/// else (which never ends the waiting).
fn judge(request: Request, secrets: &Secrets) -> Result<Returned, Outcome> {
    let Request::Callback(Callback { state, code, error }) = request else {
        return Err(Outcome::NotFound);
    };
    if !state
        .as_deref()
        .is_some_and(|state| secrets.is_state(state))
    {
        tracing::info!("ignored a return from the browser that isn't this sign-in's");
        return Err(Outcome::Stray);
    }
    if let Some(error) = error {
        return Ok(Returned::Problem(problem_named(&error)));
    }
    match code {
        Some(code) if loopback::is_plausible_code(&code) => Ok(Returned::Code(code)),
        _ => Ok(Returned::Problem(WebSignInProblem::InvalidCode)),
    }
}

/// The server's error codes for `/callback?error=`; anything else is its problem.
fn problem_named(error: &str) -> WebSignInProblem {
    if !loopback::is_plausible_error(error) {
        return WebSignInProblem::ServerError;
    }
    match error {
        "access_denied" => WebSignInProblem::AccessDenied,
        "no_verified_email" => WebSignInProblem::NoVerifiedEmail,
        "account_banned" => WebSignInProblem::AccountBanned,
        "expired" => WebSignInProblem::Expired,
        _ => WebSignInProblem::ServerError,
    }
}

/// Exchanges the code and keeps the session exactly as an email sign-in does.
async fn exchange(remote: &Remote, code: &str, secrets: &Secrets) -> Result<(), WebSignInProblem> {
    let request = TokenRequest {
        code,
        verifier: secrets.verifier(),
        device: &remote.device,
    };
    let call = Call::post(TOKEN_PATH, &request);
    let answer = remote.http.send(&call, None).await;
    remote.observe(&answer);
    let result: AuthResult = answer
        .and_then(|answer| decode(&answer))
        .map_err(|error| problem_of(&error))?;
    remote.begin_session(result).await.map_err(|error| {
        tracing::warn!(code = %error.code, "could not keep the sign-in made in the browser");
        WebSignInProblem::NotSaved
    })
}

fn problem_of(error: &ServerError) -> WebSignInProblem {
    match error {
        ServerError::Unconnected(_) | ServerError::Unreachable(_) => {
            WebSignInProblem::ServerUnreachable
        }
        ServerError::Answer { status: 403, .. } => WebSignInProblem::AccountBanned,
        ServerError::Answer { code, .. } => match code.as_str() {
            "invalid_code" => WebSignInProblem::InvalidCode,
            "user_banned" | "account_banned" => WebSignInProblem::AccountBanned,
            "expired" => WebSignInProblem::Expired,
            _ => WebSignInProblem::ServerError,
        },
        ServerError::Malformed(_) => WebSignInProblem::ServerError,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn callback(state: Option<&str>, code: Option<&str>, error: Option<&str>) -> Request {
        Request::Callback(Callback {
            state: state.map(str::to_owned),
            code: code.map(|code| Zeroizing::new(code.to_owned())),
            error: error.map(str::to_owned),
        })
    }

    #[test]
    fn only_the_right_state_ends_the_waiting() {
        let secrets = Secrets::new().unwrap();
        let state = secrets.state().to_owned();
        assert!(matches!(
            judge(callback(Some(&state), Some("code-1"), None), &secrets),
            Ok(Returned::Code(code)) if code.as_str() == "code-1"
        ));
        assert!(matches!(
            judge(callback(Some("wrong"), Some("code-1"), None), &secrets),
            Err(Outcome::Stray)
        ));
        assert!(matches!(
            judge(callback(None, Some("code-1"), None), &secrets),
            Err(Outcome::Stray)
        ));
        assert!(matches!(
            judge(
                callback(Some("wrong"), None, Some("access_denied")),
                &secrets
            ),
            Err(Outcome::Stray)
        ));
        assert!(matches!(
            judge(Request::Other, &secrets),
            Err(Outcome::NotFound)
        ));
        // With the right state, an error wins over a code, and a missing code is a failure.
        assert!(matches!(
            judge(
                callback(Some(&state), Some("c"), Some("access_denied")),
                &secrets
            ),
            Ok(Returned::Problem(WebSignInProblem::AccessDenied))
        ));
        assert!(matches!(
            judge(callback(Some(&state), None, None), &secrets),
            Ok(Returned::Problem(WebSignInProblem::InvalidCode))
        ));
        assert!(matches!(
            judge(callback(Some(&state), Some("a b"), None), &secrets),
            Ok(Returned::Problem(WebSignInProblem::InvalidCode))
        ));
    }

    #[test]
    fn the_servers_words_become_problems() {
        assert_eq!(
            problem_named("access_denied"),
            WebSignInProblem::AccessDenied
        );
        assert_eq!(
            problem_named("no_verified_email"),
            WebSignInProblem::NoVerifiedEmail
        );
        assert_eq!(
            problem_named("account_banned"),
            WebSignInProblem::AccountBanned
        );
        assert_eq!(problem_named("expired"), WebSignInProblem::Expired);
        assert_eq!(problem_named("server_error"), WebSignInProblem::ServerError);
        assert_eq!(problem_named("brand_new"), WebSignInProblem::ServerError);
        assert_eq!(problem_named("<script>"), WebSignInProblem::ServerError);

        let answer = |status, code: &str| ServerError::Answer {
            status,
            code: code.to_owned(),
            params: BTreeMap::new(),
        };
        assert_eq!(
            problem_of(&answer(400, "invalid_code")),
            WebSignInProblem::InvalidCode
        );
        assert_eq!(
            problem_of(&answer(403, "forbidden")),
            WebSignInProblem::AccountBanned
        );
        assert_eq!(
            problem_of(&answer(500, "internal")),
            WebSignInProblem::ServerError
        );
        assert_eq!(
            problem_of(&ServerError::Unreachable("refused".into())),
            WebSignInProblem::ServerUnreachable
        );
    }
}
