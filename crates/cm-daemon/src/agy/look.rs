//! Looking at an account's agy: whether it reads its settings, who is signed in, and what it
//! offers. The official program says so; no sign-in is ever read here.

use std::time::Duration;

use cm_instance::AgyKept;
use cm_model::plain_text::plain_line;
use cm_proto::{ApiError, ProviderSignIn};
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;

use super::line::Line;
use super::{MAX_WORDS, models};

/// Google is asked meanwhile whether it still takes the sign-in.
const WHO_LIMIT: Duration = Duration::from_secs(45);
const MODELS_LIMIT: Duration = Duration::from_secs(60);
/// Whoever looks this soon after a look began has the same one.
pub(super) const JOINED: Duration = Duration::from_secs(2);
/// Models read longer ago are read again with the next look.
const MODELS_AGE: SignedDuration = SignedDuration::from_hours(1);

const SIGNED_IN_AS: &str = "Signed in as ";
/// In brackets after the name of whoever is signed in already: the way they did.
const WAY: &str = "Google OAuth";
const NOT_SIGNED_IN: &str = "not signed in;";

impl Line {
    /// Reads all of it, for everybody who asks meanwhile. Fails only when Linux could not be
    /// asked; what could not be told stays as it was.
    pub(super) async fn look(&self) -> Result<(), ApiError> {
        self.look_since(Instant::now(), JOINED).await
    }

    /// The same once something `changed`: a look that began before says nothing about it.
    pub(super) async fn look_again(&self, changed: Instant) -> Result<(), ApiError> {
        self.look_since(changed, Duration::ZERO).await
    }

    async fn look_since(&self, asked: Instant, joined: Duration) -> Result<(), ApiError> {
        {
            let mut looked = self.looked.lock().await;
            if !looked.is_some_and(|began| began + joined >= asked) {
                *looked = Some(Instant::now());
                if let Err(error) = self.look_who(true).await {
                    *looked = None;
                    return Err(error);
                }
            }
        }
        tokio::join!(self.read_old_models(), self.read_quota());
        Ok(())
    }

    /// Reads who is signed in alone. Whoever changes that does not get in between.
    pub(super) async fn look_alone(&self, asks_google: bool) -> Result<(), ApiError> {
        let _alone = self.looked.lock().await;
        self.look_who(asks_google).await
    }

    /// While `looked` is held. Google is only asked where that is wanted and it has not switched
    /// the person off.
    async fn look_who(&self, asks_google: bool) -> Result<(), ApiError> {
        let settings = self.account.check_agy_settings().await;
        self.learn(|known| known.take_settings(&settings)).await;
        let kept = self.account.agy_kept().await?;
        let now = match kept {
            AgyKept::Nothing => ProviderSignIn::SignedOut,
            AgyKept::ApiKey { host } => ProviderSignIn::ApiKey { host },
            AgyKept::Google => {
                let known = self.known();
                let is_suspended = known.as_ref().is_some_and(|known| known.is_suspended());
                let told = if asks_google && !is_suspended && self.is_installed() {
                    self.ask_who().await?
                } else {
                    None
                };
                let before = known.map(|known| known.seen.sign_in);
                match (told, before) {
                    (Some(now), _) => now,
                    // It is there, and nobody said that it does not count any more.
                    (None, Some(before @ ProviderSignIn::Account { .. })) => before,
                    (None, Some(before @ ProviderSignIn::Ended { .. })) => before,
                    (None, _) => ProviderSignIn::Account {
                        email: None,
                        plan: None,
                    },
                }
            }
        };
        self.learn(|known| known.take_sign_in(now)).await;
        Ok(())
    }

    /// `None` where it could not tell, as without a network.
    pub(super) async fn ask_who(&self) -> Result<Option<ProviderSignIn>, ApiError> {
        let output = self.ask_agy(&["login", "--status"], WHO_LIMIT).await?;
        Ok(who(output.code == Some(0), &output.stdout, &output.stderr))
    }

    async fn read_old_models(&self) {
        let Some(known) = self.known().filter(|known| !known.is_suspended()) else {
            return;
        };
        let is_anybody = matches!(
            known.seen.sign_in,
            ProviderSignIn::Account { .. } | ProviderSignIn::ApiKey { .. }
        );
        let read_at = known.seen.models.and_then(|kept| kept.read_at);
        let is_recent = !known.are_models_old
            && read_at.is_some_and(|at| Timestamp::now().duration_since(at) < MODELS_AGE);
        if !is_anybody || is_recent || !self.is_installed() {
            return;
        }
        let Ok(output) = self.ask_agy(&["models"], MODELS_LIMIT).await else {
            return;
        };
        let found = models::read(&output.stdout, Timestamp::now());
        match found.filter(|_| output.code == Some(0)) {
            Some(found) => {
                self.learn(|known| known.take_models(found)).await;
            }
            None => {
                tracing::debug!(instance = %self.id, code = ?output.code, "an account's agy did not list its models");
            }
        }
    }
}

fn who(is_success: bool, stdout: &str, stderr: &str) -> Option<ProviderSignIn> {
    if !is_success {
        let is_over = stderr.lines().any(|line| line.contains(NOT_SIGNED_IN));
        return is_over.then_some(ProviderSignIn::Ended { email: None });
    }
    Some(account_in(stdout))
}

/// Whom the program names once somebody is signed in, as far as it does. In brackets it says
/// their plan just after they did, and later on only which way they did.
pub(super) fn account_in(said: &str) -> ProviderSignIn {
    let mut lines = said.lines().rev();
    let line = lines.find_map(|line| line.trim().strip_prefix(SIGNED_IN_AS));
    let (name, rest) = line
        .and_then(|line| line.split_once(' ').or(Some((line, ""))))
        .unwrap_or_default();
    let name = Some(name.trim_end_matches('.')).filter(|name| name.contains('@'));
    let plan = rest
        .trim_end_matches('.')
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .filter(|plan| name.is_some() && !plan.is_empty() && *plan != WAY);
    ProviderSignIn::Account {
        email: name.map(|name| plain_line(name, MAX_WORDS)),
        plan: plan.map(|plan| plain_line(plan, MAX_WORDS)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(email: Option<&str>, plan: Option<&str>) -> Option<ProviderSignIn> {
        Some(ProviderSignIn::Account {
            email: email.map(str::to_owned),
            plan: plan.map(str::to_owned),
        })
    }

    #[test]
    fn the_official_program_says_who_it_is() {
        let zoe = Some("zoe@example.com");
        let starter = Some("Antigravity Starter Quota");
        for (stdout, email, plan) in [
            // As they signed in, and whenever it is asked later.
            (
                "Signed in as zoe@example.com (Antigravity Starter Quota).\n",
                zoe,
                starter,
            ),
            ("Signed in as zoe@example.com (Google OAuth).\n", zoe, None),
            ("Signed in as zoe@example.com.\n", zoe, None),
            ("Signed in as zoe@example.com ().\n", zoe, None),
            ("Signed in (Something).\n", None, None),
            ("", None, None),
        ] {
            assert_eq!(who(true, stdout, ""), account(email, plan), "{stdout}");
        }
        let signed_out = "Error: not signed in; run 'agy login' to sign in\n";
        let ended = ProviderSignIn::Ended { email: None };
        assert_eq!(who(false, "", signed_out), Some(ended));
        let offline = "Error: could not verify saved credentials: no such host\n";
        assert_eq!(who(false, "", offline), None);
    }
}
