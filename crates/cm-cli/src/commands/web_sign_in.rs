//! `cm auth login --github|--google|--passkey`: signing in in the browser. The daemon listens
//! for the browser's return; this prints the address, opens it, and waits until the sign-in
//! ends. Ctrl-C stops waiting.

use std::io;

use cm_proto::method;
use cm_proto::{
    ApiError, AuthState, AuthStatus, Event, StartWebSignIn, WebSignInMethod, WebSignInProblem,
    WebSignInState,
};

use crate::app::{App, Failure};
use crate::i18n::Texts;
use crate::signals::{SignalKind, signal};

/// The exit status after Ctrl-C, as shells report a SIGINT.
const INTERRUPTED: i32 = 130;

/// How a sign-in in the browser ended, as seen in `auth.changed`.
enum Ended {
    SignedIn(String),
    Failed(WebSignInProblem),
    /// Stopped elsewhere: cancelled in the app, or another one started.
    Stopped,
}

pub(crate) async fn run(
    app: &mut App,
    method: WebSignInMethod,
    is_browser_opened: bool,
) -> Result<i32, Failure> {
    let status = app.call::<method::AuthStatusGet>(()).await?;
    // After the first call: the daemon's language preference is known by then.
    let texts = app.texts();
    if let Some(user) = status.user.filter(|_| status.state == AuthState::SignedIn) {
        println!(
            "{}",
            texts.format("auth.already", &[("email", &user.email)])
        );
        return Ok(0);
    }
    let options = app.call::<method::AuthSignInOptions>(()).await?;
    if !options.methods.offers(method) {
        return Err(Failure::Message(
            texts.get("auth.web.not_offered").to_owned(),
        ));
    }
    let client = app.client().await?;
    // Subscribed first, so nothing between starting and listening is missed.
    let mut events = client.subscribe(None).await?;
    let link = client
        .call::<method::AuthStartWebSignIn>(StartWebSignIn { method })
        .await?;
    println!("{}", texts.get("auth.web.finish_in_browser"));
    println!("  {}", link.url);
    if is_browser_opened && open_in_browser(&link.url).is_err() {
        eprintln!("{}", texts.get("auth.web.open_failed"));
    }
    let mut interrupt =
        signal(SignalKind::Interrupt).map_err(|error| Failure::Message(error.to_string()))?;
    let mut has_waited = false;
    loop {
        tokio::select! {
            event = events.next_event() => {
                let status = match event {
                    Some(Event::AuthChanged(status)) => status,
                    Some(_) => continue,
                    None => return Err(ApiError::disconnected().into()),
                };
                if let Some(ended) = ended(&status, method, &mut has_waited) {
                    return finish(texts, ended);
                }
            }
            _ = interrupt.recv() => {
                client.call::<method::AuthCancelWebSignIn>(()).await?;
                eprintln!("{}", texts.get("auth.web.cancelled"));
                return Ok(INTERRUPTED);
            }
        }
    }
}

fn ended(status: &AuthStatus, method: WebSignInMethod, has_waited: &mut bool) -> Option<Ended> {
    if status.state == AuthState::SignedIn {
        let email = status
            .user
            .as_ref()
            .map(|user| user.email.clone())
            .unwrap_or_default();
        return Some(Ended::SignedIn(email));
    }
    match status.web_sign_in {
        Some(web) if web.method == method => match (web.state, web.problem) {
            (WebSignInState::Waiting, _) => {
                *has_waited = true;
                None
            }
            (WebSignInState::Failed, Some(problem)) => Some(Ended::Failed(problem)),
            (WebSignInState::Failed, None) => Some(Ended::Failed(WebSignInProblem::ServerError)),
        },
        _ if *has_waited => Some(Ended::Stopped),
        _ => None,
    }
}

fn finish(texts: Texts, ended: Ended) -> Result<i32, Failure> {
    match ended {
        Ended::SignedIn(email) => {
            println!(
                "{}",
                texts.format("auth.web.signed_in", &[("email", &email)])
            );
            Ok(0)
        }
        Ended::Failed(problem) => Err(Failure::Message(
            texts
                .get(&format!("auth.web.problem.{}", problem.as_str()))
                .to_owned(),
        )),
        Ended::Stopped => Err(Failure::Message(texts.get("auth.web.stopped").to_owned())),
    }
}

/// Hands `url` to the system's browser; only web addresses, never anything that could read as
/// an option.
fn open_in_browser(url: &str) -> io::Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(io::Error::other("not a web address"));
    }
    platform_open(url)
}

#[cfg(target_os = "macos")]
fn platform_open(url: &str) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let mut command = Command::new("/usr/bin/open");
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = cm_platform::spawn_std_child(&mut command)?.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("open ended with {status}")))
    }
}

/// Through the URL protocol handler, which takes the address as one argument: no shell parses
/// its `&`s.
#[cfg(windows)]
fn platform_open(url: &str) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(r"C:\Windows\System32\rundll32.exe");
    command
        .arg("url.dll,FileProtocolHandler")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cm_platform::spawn_std_child(&mut command).map(drop)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform_open(_url: &str) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "no browser to open here",
    ))
}

#[cfg(test)]
mod tests {
    use cm_proto::{ServerInfo, WebSignIn};

    use super::*;

    fn status(web_sign_in: Option<WebSignIn>) -> AuthStatus {
        AuthStatus {
            state: AuthState::SignedOut,
            user: None,
            offline_since: None,
            server: ServerInfo {
                url: String::new(),
                turnstile_url: String::new(),
            },
            announcements: Vec::new(),
            web_sign_in,
            ended: None,
        }
    }

    fn web(method: WebSignInMethod, problem: Option<WebSignInProblem>) -> Option<WebSignIn> {
        Some(WebSignIn {
            method,
            state: if problem.is_some() {
                WebSignInState::Failed
            } else {
                WebSignInState::Waiting
            },
            problem,
        })
    }

    #[test]
    fn waits_until_its_own_sign_in_ends() {
        let github = WebSignInMethod::Github;
        let mut has_waited = false;
        // An older change, before this sign-in was seen waiting.
        assert!(ended(&status(None), github, &mut has_waited).is_none());
        assert!(ended(&status(web(github, None)), github, &mut has_waited).is_none());
        assert!(has_waited);
        assert!(matches!(
            ended(
                &status(web(github, Some(WebSignInProblem::AccessDenied))),
                github,
                &mut has_waited
            ),
            Some(Ended::Failed(WebSignInProblem::AccessDenied))
        ));
        assert!(matches!(
            ended(&status(None), github, &mut has_waited),
            Some(Ended::Stopped)
        ));
        assert!(matches!(
            ended(
                &status(web(WebSignInMethod::Google, None)),
                github,
                &mut has_waited
            ),
            Some(Ended::Stopped)
        ));
        let mut signed_in = status(None);
        signed_in.state = AuthState::SignedIn;
        assert!(matches!(
            ended(&signed_in, github, &mut false),
            Some(Ended::SignedIn(_))
        ));
    }

    #[test]
    fn opens_only_web_addresses() {
        assert!(open_in_browser("-a Calculator").is_err());
        assert!(open_in_browser("file:///etc/passwd").is_err());
    }
}
