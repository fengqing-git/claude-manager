//! The account's agy in its Linux.

use std::time::Duration;

use bytes::Bytes;
use cm_instance::{
    AGY_LAUNCHER, AgyCleaned, AgyForkUntil, AgyForked, AgyInstall, AgyKept, AgyListing, AgyOpen,
    AgyOutput, AgyPastKnown, AgyPastRead, AgyPlugin, AgyProject, InstanceError, SessionEvent,
    SessionHandle, Signal,
};
use cm_proto::{ApiError, ProviderKey};
use secrecy::ExposeSecret;
use tokio::sync::watch;
use tokio::time::timeout;

use super::{RealAccount, mapping};
use crate::runtime::agy_login::{AgyLogin, AgyLoginEnds, AgyLoginWay, AgySaid};

/// How long the program takes to end once it is told to, before it is made to.
const END_LIMIT: Duration = Duration::from_secs(5);
/// A sign-in with Google is for good only without the key that the settings may still name.
const WITHOUT_KEY: &str = r#"{"modelProvider":""}"#;

impl RealAccount {
    pub(crate) fn agy_install(&self) -> watch::Receiver<AgyInstall> {
        self.runtime.agy()
    }

    pub(crate) async fn agy_ready(&self) -> Result<(), ApiError> {
        self.told(self.runtime.agy_ready().await)
    }

    pub(crate) async fn agy_plugin(&self, folder: &str) -> Result<AgyPlugin, ApiError> {
        self.told(self.runtime.agy_plugin(folder).await)
    }

    pub(crate) fn want_agy(&self) {
        self.runtime.want_agy();
    }

    pub(crate) async fn remove_agy(
        &self,
        deletes_records: bool,
    ) -> Result<Option<String>, ApiError> {
        let removed = self.told(self.runtime.remove_agy(deletes_records).await)?;
        Ok(removed.set_aside)
    }

    pub(crate) async fn save_agy_key(
        &self,
        key: &ProviderKey,
        base_url: Option<&str>,
    ) -> Result<(), ApiError> {
        self.told(self.runtime.save_agy_key(key.expose(), base_url).await)
    }

    pub(crate) async fn forget_agy_key(&self) -> Result<(), ApiError> {
        self.told(self.runtime.forget_agy_key().await)
    }

    pub(crate) async fn forget_agy_account(&self) -> Result<(), ApiError> {
        self.told(self.runtime.forget_agy_account().await)
    }

    pub(crate) async fn agy_kept(&self) -> Result<AgyKept, ApiError> {
        self.told(self.runtime.agy_kept().await)
    }

    pub(crate) async fn agy_project(&self) -> Result<Option<AgyProject>, ApiError> {
        self.told(self.runtime.agy_project().await)
    }

    pub(crate) async fn forget_agy_project(&self, was: &AgyProject) -> Result<(), ApiError> {
        self.told(self.runtime.forget_agy_project(was).await)
    }

    pub(crate) async fn check_agy_settings(&self) -> Result<(), ApiError> {
        self.told(self.runtime.check_agy_settings().await)
    }

    pub(crate) async fn run_agy(
        &self,
        args: &[&str],
        limit: Duration,
    ) -> Result<AgyOutput, ApiError> {
        self.told(self.runtime.run_agy(args, limit).await)
    }

    pub(crate) async fn agy_login(&self, way: AgyLoginWay) -> Result<AgyLogin, ApiError> {
        let session = self.told(self.runtime.open_service(login_command(way)).await)?;
        let (login, ends) = AgyLogin::new();
        tokio::spawn(relay(session, ends));
        Ok(login)
    }

    pub(crate) async fn agy_conversations(
        &self,
        mark: Option<&str>,
    ) -> Result<AgyListing, ApiError> {
        self.told(self.runtime.agy_conversations(mark).await)
    }

    pub(crate) async fn agy_past(
        &self,
        conversation: &str,
        known: AgyPastKnown<'_>,
    ) -> Result<AgyPastRead, ApiError> {
        self.told(self.runtime.agy_past(conversation, known).await)
    }

    pub(crate) async fn fork_agy_conversation(
        &self,
        conversation: &str,
        cwd: &str,
        until: Option<AgyForkUntil>,
    ) -> Result<AgyForked, ApiError> {
        let forking = self.runtime.fork_agy_conversation(conversation, cwd, until);
        self.told(forking.await)
    }

    pub(crate) async fn agy_open(&self, conversation: &str) -> Result<AgyOpen, ApiError> {
        self.told(self.runtime.agy_open(conversation).await)
    }

    pub(crate) async fn delete_agy_conversation(
        &self,
        conversation: &str,
    ) -> Result<AgyCleaned, ApiError> {
        self.told(self.runtime.delete_agy_conversation(conversation).await)
    }

    fn told<T>(&self, result: Result<T, InstanceError>) -> Result<T, ApiError> {
        result.map_err(|error| mapping::instance_error(error, &self.command()))
    }
}

/// It takes a set `DISPLAY` to mean that there is a browser, and asks for a code without one. The
/// account has its own Google Chrome, whose screen is only there while that runs, so nothing in
/// Linux sets it. `BROWSER`, which the session has, opens pages in that Chrome.
fn login_command(way: AgyLoginWay) -> Vec<String> {
    let login = [
        "env",
        "DISPLAY=:0",
        AGY_LAUNCHER,
        "--settings",
        WITHOUT_KEY,
        "login",
    ];
    let code = match way {
        AgyLoginWay::Browser => None,
        AgyLoginWay::Code => Some("--no-browser"),
    };
    let words = login.into_iter().chain(code);
    words.map(str::to_owned).collect()
}

async fn relay(mut session: SessionHandle, ends: AgyLoginEnds) {
    let AgyLoginEnds {
        said,
        mut lines,
        given_up,
        runs: _runs,
    } = ends;
    let input = session.input().clone();
    loop {
        let event = tokio::select! {
            () = given_up.cancelled() => break,
            Some(line) = lines.recv() => {
                let line = format!("{}\n", line.expose_secret());
                // One that ended already says so itself.
                let _ = input.write(Bytes::from(line)).await;
                continue;
            }
            event = session.recv() => event,
        };
        let news = match event {
            Some(SessionEvent::Stdout(bytes)) => AgySaid::Stdout(bytes),
            Some(SessionEvent::Stderr(bytes)) => AgySaid::Stderr(bytes),
            Some(SessionEvent::OpenUrl(_) | SessionEvent::Clipboard(_) | SessionEvent::Eof) => {
                continue;
            }
            Some(SessionEvent::Exit(status)) => {
                let is_signed_in = status.is_success();
                let _ = said.send(AgySaid::Ended { is_signed_in }).await;
                return;
            }
            None => return,
        };
        if said.send(news).await.is_err() {
            break;
        }
    }
    // Waiting for its page it does not mind that its input ends.
    for signal in [Signal::TERM, Signal::KILL] {
        let _ = input.signal(signal).await;
        let ended = async { while session.recv().await.is_some() {} };
        if timeout(END_LIMIT, ended).await.is_ok() {
            return;
        }
    }
    let _ = input.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_stands_before_the_command_and_no_argument_is_a_secret() {
        let browser = login_command(AgyLoginWay::Browser);
        let expected = [
            "env",
            "DISPLAY=:0",
            "/usr/local/libexec/cm/agy",
            "--settings",
            r#"{"modelProvider":""}"#,
            "login",
        ];
        assert_eq!(browser, expected);
        let code = login_command(AgyLoginWay::Code);
        assert_eq!(code[..expected.len()], expected);
        assert_eq!(code[expected.len()..], ["--no-browser"]);
    }
}
