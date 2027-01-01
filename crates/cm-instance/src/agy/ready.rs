//! What the rest of the app asks of an account's agy. Linux has to be running for all of it;
//! nothing here starts it.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{ExitStatus, GuestClient, RunOpts};
use serde_json::{Map, Value};

use super::key::Key;
use super::project::{self, AgyProject};
use super::remove::AgyRemoved;
use super::sign_in::{self, AgyKept};
use super::{Agy, AgyError, AgyInstall, LAUNCHER, install, key, remove as removal, settings};
use crate::error::{InstanceError, Result};
use crate::machine::Machine;
use crate::runtime::Inner;
use crate::store::UserRecord;

/// More than a usage report or a list of conversations is.
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// What came of one run of agy.
#[derive(Clone, PartialEq, Eq)]
pub struct AgyOutput {
    /// `None` when a signal ended it. As [`LAUNCHER`] says where that did not get as far as agy.
    pub code: Option<u32>,
    pub stdout: String,
    pub stderr: String,
}

/// What agy prints can be what the person wrote: it is not for a log.
impl std::fmt::Debug for AgyOutput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AgyOutput")
            .field("code", &self.code)
            .finish_non_exhaustive()
    }
}

/// Waits until it is installed and our launcher is there.
pub(super) async fn ready(inner: &Inner) -> Result<()> {
    let machine = inner.ready_machine()?;
    while_running(inner, &machine, installed(&inner.agy)).await
}

/// Asks for one more try after a failure.
async fn installed(agy: &Agy) -> Result<()> {
    let mut wanted = agy.wanted();
    let mut install = agy.install();
    let mut has_asked = false;
    loop {
        if !*wanted.borrow_and_update() {
            return Err(AgyError::NotInstalled("the account has no agy".into()).into());
        }
        let now = install.borrow_and_update().clone();
        match now {
            AgyInstall::Ready { .. } => return Ok(()),
            AgyInstall::Failed { detail } if has_asked => {
                return Err(AgyError::NotInstalled(detail).into());
            }
            AgyInstall::Failed { .. } => {
                has_asked = true;
                agy.ask_again();
            }
            AgyInstall::Waiting | AgyInstall::Installing { .. } => {}
        }
        tokio::select! {
            changed = install.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
            changed = wanted.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
        }
    }
}

/// Keeps the person's API key in Linux and has agy go by it from its next start on. `base_url`:
/// where requests go instead of to Google. When it fails, all is as it was, a key from before
/// included; it does while agy cannot read its settings.
pub(super) async fn save_key(inner: &Inner, key: &str, base_url: Option<&str>) -> Result<()> {
    let key = Key::new(key, base_url)?;
    in_linux(inner, async move |client, user| {
        key::keep(&client, &user, &key).await
    })
    .await
}

/// The key is gone after it in any case, also when agy cannot read its settings, which is told.
///
/// It belongs after every sign-in with Google that went well, whether a key was kept or not:
/// where the settings want one, as in an account that came from a copy, `agy login` can be told
/// otherwise for once, and `agy acp` cannot. Until then [`kept`] says that nothing is there.
pub(super) async fn forget_key(inner: &Inner) -> Result<()> {
    in_linux(inner, async |client, user| {
        key::forget(&client, &user).await
    })
    .await
}

/// Signs agy's Google account out. A key that is kept stays.
pub(super) async fn forget_account(inner: &Inner) -> Result<()> {
    in_linux(inner, async |client, _| {
        sign_in::forget_account(&client).await
    })
    .await
}

pub(super) async fn kept(inner: &Inner) -> Result<AgyKept> {
    in_linux(inner, async |client, _| sign_in::kept(&client).await).await
}

pub(super) async fn project(inner: &Inner) -> Result<Option<AgyProject>> {
    in_linux(inner, async |client, _| project::kept(&client).await).await
}

pub(super) async fn forget_project(inner: &Inner, was: &AgyProject) -> Result<()> {
    let was = was.clone();
    in_linux(inner, async move |client, _| {
        project::forget(&client, &was).await
    })
    .await
}

/// `Err(AgyError::Settings)` when agy cannot read them.
pub(super) async fn check_settings(inner: &Inner) -> Result<()> {
    in_linux(inner, async |client, _| settings::check(&client).await).await
}

/// These keys of the person's settings get these values, and those with null go.
pub(super) async fn change_settings(inner: &Inner, changes: Map<String, Value>) -> Result<()> {
    in_linux(inner, async move |client, _| {
        settings::change(&client, &changes).await
    })
    .await
}

/// One run of agy with these arguments, for at most `limit`; dropped, it ends. Nothing secret
/// belongs in the arguments: everybody in Linux can see them.
pub(super) async fn run(inner: &Inner, args: &[&str], limit: Duration) -> Result<AgyOutput> {
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let options = RunOpts {
        timeout: limit,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    };
    let words: String = args
        .iter()
        .map(|word| format!(" {}", cm_guest::quote(word)))
        .collect();
    let script = super::script("run", &[], &format!("exec {LAUNCHER}{words}\n"));
    let work = async {
        let output = client
            .run_with_input_ended_on_drop(&script, Bytes::new(), options)
            .await?;
        Ok(AgyOutput {
            code: match output.status {
                ExitStatus::Code(code) => Some(code),
                ExitStatus::Lost => return Err(cm_guest::GuestError::Closed.into()),
                ExitStatus::Signal { .. } => None,
            },
            stdout: output.stdout_text(),
            stderr: output.stderr_text(),
        })
    };
    while_running(inner, &machine, work).await
}

/// Takes it out, an installation under way included. It does not come back by itself. Its
/// sign-in and the person's key go with it; their conversations only with `deletes_records`.
/// What nobody knows whose it is, is set aside: [`AgyRemoved`] says where.
pub(super) async fn remove(inner: &Inner, deletes_records: bool) -> Result<AgyRemoved> {
    let agy = Arc::clone(&inner.agy);
    in_linux(inner, move |client, user| {
        // Not before Linux is known to run: what stays there would be looked after no more. And
        // not after somebody's turn: this is what ends an installation under way.
        agy.give_up();
        async move {
            let delivery = agy.delivery();
            let _delivery = delivery.lock().await;
            install::stop(&client).await?;
            let removed = removal::remove(&client, &user, deletes_records).await;
            agy.forget_tools();
            // Heard only if it is wanted again meanwhile, when it may just have been found there.
            agy.ask_again();
            removed
        }
    })
    .await
}

/// `work` in the running Linux once it is its turn, and to its end.
pub(super) async fn in_linux<T, F>(
    inner: &Inner,
    work: impl FnOnce(GuestClient, UserRecord) -> F,
) -> Result<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T>> + Send + 'static,
{
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let work = work(client, machine.user.clone());
    while_running(inner, &machine, inner.agy.in_turn(work)).await
}

pub(super) async fn while_running<T>(
    inner: &Inner,
    machine: &Machine,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        () = inner.shutdown.cancelled() => Err(InstanceError::ShutDown),
        () = machine.tasks.cancelled() => Err(InstanceError::NotRunning),
        result = work => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::chain;

    fn failed(why: &str) -> AgyInstall {
        AgyInstall::Failed { detail: why.into() }
    }

    fn waiting(agy: &Arc<Agy>) -> tokio::task::JoinHandle<Result<()>> {
        let agy = Arc::clone(agy);
        tokio::spawn(async move { installed(&agy).await })
    }

    #[tokio::test]
    async fn a_failure_is_tried_once_more_and_then_told() {
        let agy = Arc::new(Agy::new(true, cm_model::BuildPlace::Host));
        agy.publish(1, failed("offline"));
        let mut asked = agy.asked();
        let waits = waiting(&agy);
        asked.changed().await.unwrap();
        // It may end with the very same words, and nothing in between.
        agy.publish(1, failed("offline"));
        let error = chain(&waits.await.unwrap().unwrap_err());
        assert!(
            error.ends_with("agy is not installed yet: offline"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn taking_it_out_ends_the_wait() {
        let agy = Arc::new(Agy::new(true, cm_model::BuildPlace::Host));
        let waits = waiting(&agy);
        tokio::task::yield_now().await;
        assert!(!waits.is_finished());
        agy.give_up();
        let error = chain(&waits.await.unwrap().unwrap_err());
        assert!(error.ends_with("the account has no agy"), "{error}");
    }

    #[test]
    fn what_agy_printed_is_not_for_a_log() {
        let output = AgyOutput {
            code: Some(1),
            stdout: "hunter2".into(),
            stderr: "hunter2".into(),
        };
        assert_eq!(format!("{output:?}"), "AgyOutput { code: Some(1), .. }");
    }
}
