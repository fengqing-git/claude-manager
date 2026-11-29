//! `cm auth`: who is signed in to Claude Manager. Signing in with an email code needs a human
//! check (Cloudflare Turnstile) that only the app can show, so it happens there; signing in in
//! the browser works from here too (`super::web_sign_in`).

use cm_proto::method;
use cm_proto::{ApiError, AuthState, WebSignInMethod};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::app::{App, Failure};
use crate::cli::AuthCommand;
use crate::output::{DIM, WARN};

pub(crate) async fn run(app: &mut App, command: AuthCommand) -> Result<i32, Failure> {
    match command {
        AuthCommand::Status { json } => status(app, json).await,
        AuthCommand::Login {
            github,
            google,
            passkey,
            no_browser,
        } => {
            let chosen = [
                (github, WebSignInMethod::Github),
                (google, WebSignInMethod::Google),
                (passkey, WebSignInMethod::Passkey),
            ]
            .into_iter()
            .find_map(|(is_chosen, method)| is_chosen.then_some(method));
            if let Some(method) = chosen {
                return super::web_sign_in::run(app, method, !no_browser).await;
            }
            let status = app.call::<method::AuthStatusGet>(()).await?;
            match status.user.filter(|_| status.state != AuthState::SignedOut) {
                Some(user) => {
                    println!(
                        "{}",
                        app.texts()
                            .format("auth.already", &[("email", &user.email)])
                    );
                    Ok(0)
                }
                None => Err(Failure::Message(app.texts().get("auth.in_app").to_owned())),
            }
        }
        AuthCommand::Logout => {
            let status = app.call::<method::AuthLogout>(()).await?;
            debug_assert_eq!(status.state, AuthState::SignedOut);
            println!("{}", app.texts().get("auth.signed_out"));
            Ok(0)
        }
    }
}

async fn status(app: &mut App, json: bool) -> Result<i32, Failure> {
    let status = app.call::<method::AuthStatusGet>(()).await?;
    if json {
        let text = serde_json::to_string_pretty(&status)
            .map_err(|_| Failure::Api(ApiError::internal("cannot encode the sign-in status")))?;
        println!("{text}");
        return Ok(0);
    }
    let texts = app.texts();
    let state = match status.state {
        AuthState::SignedOut => "auth.state.signed_out",
        AuthState::SignedIn => "auth.state.signed_in",
    };
    println!("{}", texts.get(state));
    if let Some(user) = &status.user {
        println!(
            "{}",
            texts.format(
                "auth.user",
                &[("name", &user.username), ("email", &user.email)]
            )
        );
    }
    if let Some(since) = status.offline_since {
        anstream::println!(
            "{WARN}{}{WARN:#}",
            texts.format("auth.offline", &[("since", &local(since))])
        );
    }
    Ok(match status.state {
        AuthState::SignedIn => 0,
        AuthState::SignedOut => {
            anstream::println!("{DIM}{}{DIM:#}", texts.get("auth.in_app"));
            1
        }
    })
}

fn local(time: Timestamp) -> String {
    time.to_zoned(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}
