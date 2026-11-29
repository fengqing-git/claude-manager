//! The models a helper account's Claude Code offers: asked in its Linux the way an agent's
//! Claude Code is asked (`agents/options.rs`), in an empty folder there, while the account
//! runs; the last list is kept in the database for when it does not. Only `models` is read.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{AgentModel, Program};
use jiff::Timestamp;

use super::Team;
use super::agents::options::{ASK_LIMIT, CLAUDE_ASK, claude_heard, claude_request};
use super::converse::converse;

/// A list older than this is asked for again when the main account looks at its helpers.
const FRESH_FOR: Duration = Duration::from_secs(300);

impl Team {
    /// The models the account's Claude Code offered when it was last asked, and when.
    pub(super) async fn account_models(
        &self,
        account: InstanceId,
    ) -> Option<(Vec<AgentModel>, Timestamp)> {
        let stored = self
            .store
            .call(move |store| store.account_models(account))
            .await
            .ok()
            .flatten()?;
        let models = serde_json::from_str(&stored.0).ok()?;
        Some((models, stored.1))
    }

    /// Asks the account again in the background when it runs and its list is missing or old.
    /// `cwd` is a folder on this computer shared with it, where its session starts.
    pub(super) fn refresh_account_models(
        self: &Arc<Self>,
        account: InstanceId,
        cwd: PathBuf,
        read_at: Option<Timestamp>,
    ) {
        let is_fresh = read_at.is_some_and(|read_at| {
            Timestamp::now().duration_since(read_at).unsigned_abs() < FRESH_FOR
        });
        if is_fresh || self.is_closing() || self.linux.running_since(account).is_none() {
            return;
        }
        if !self
            .asking_accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(account)
        {
            return;
        }
        let team = Arc::clone(self);
        tokio::spawn(async move {
            match team.ask_account(account, cwd).await {
                Some(models) => {
                    if let Ok(text) = serde_json::to_string(&models) {
                        let saved = team
                            .store
                            .call(move |store| {
                                store.set_account_models(account, &text, Timestamp::now())
                            })
                            .await;
                        if saved.is_err() {
                            tracing::debug!(%account, "could not keep an account's models");
                        }
                    }
                }
                None => tracing::debug!(%account, "could not read an account's models"),
            }
            team.asking_accounts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&account);
        });
    }

    async fn ask_account(&self, account: InstanceId, cwd: PathBuf) -> Option<Vec<AgentModel>> {
        // A folder of its own in that Linux, which nothing writes: no project settings.
        let script = format!(
            "d=\"${{TMPDIR:-/tmp}}/claude-manager-models\" && mkdir -p \"$d\" && cd \"$d\" && \
             exec claude {}",
            CLAUDE_ASK.join(" ")
        );
        let program = Program::Shell {
            argv: Some(vec!["sh".into(), "-c".into(), script]),
        };
        let process = self
            .linux
            .open(
                account,
                program,
                cwd,
                Vec::new(),
                "team:models".into(),
                None,
            )
            .await
            .ok()?;
        converse(process, vec![claude_request()], ASK_LIMIT, claude_heard)
            .await
            .ok()?
            .ok()
    }
}
