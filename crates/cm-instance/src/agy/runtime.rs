//! What an account's runtime offers of agy. All but `agy` and `want_agy` fail with `NotRunning`
//! unless Linux is ready, and none of them starts it. What keeps agy from being used is
//! `InstanceError::Agy`.

use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::watch;

use super::{
    AgyCleaned, AgyForkUntil, AgyForked, AgyInstall, AgyKept, AgyListing, AgyOpen, AgyOutput,
    AgyPastKnown, AgyPastRead, AgyPlugin, AgyProject, AgyRemoved, AgyTools, conversations, plugin,
    ready,
};
use crate::InstanceRuntime;
use crate::error::Result;

impl InstanceRuntime {
    /// How far the installation of the account's agy is; `Waiting` for an account without one.
    pub fn agy(&self) -> watch::Receiver<AgyInstall> {
        self.inner.agy.install()
    }

    /// Waits until agy is installed and our launcher (`AGY_LAUNCHER`) is there; asks for one more
    /// try after a failure.
    pub async fn agy_ready(&self) -> Result<()> {
        ready::ready(&self.inner).await
    }

    /// The account has agy from now on, or somebody wants another try. It is installed in the
    /// background as soon as Linux runs.
    pub fn want_agy(&self) {
        self.inner.agy.want();
    }

    /// Takes agy out with its sign-in and the person's key; their conversations go only with
    /// `deletes_records`, and their settings and all else in `~/.gemini` stay. Says where it put
    /// what nobody knows whose it is.
    pub async fn remove_agy(&self, deletes_records: bool) -> Result<AgyRemoved> {
        ready::remove(&self.inner, deletes_records).await
    }

    /// Keeps the person's API key in Linux, where only they can read it, in place of any other,
    /// and has agy go by it from its next start on. `base_url`: where requests go instead of to
    /// Google. Whoever took both from the person has checked them.
    pub async fn save_agy_key(&self, key: &str, base_url: Option<&str>) -> Result<()> {
        ready::save_key(&self.inner, key, base_url).await
    }

    /// The key is gone after it, also when it fails because agy's settings cannot be read.
    pub async fn forget_agy_key(&self) -> Result<()> {
        ready::forget_key(&self.inner).await
    }

    /// Signs agy's Google account out. A key that is kept stays.
    pub async fn forget_agy_account(&self) -> Result<()> {
        ready::forget_account(&self.inner).await
    }

    /// What there is of a sign-in; nothing in it is read.
    pub async fn agy_kept(&self) -> Result<AgyKept> {
        ready::kept(&self.inner).await
    }

    /// The Google project agy works in, where it keeps one: it stays when somebody else signs in.
    pub async fn agy_project(&self) -> Result<Option<AgyProject>> {
        ready::project(&self.inner).await
    }

    /// agy finds out anew which project it works in, unless it keeps another than `was` by now.
    pub async fn forget_agy_project(&self, was: &AgyProject) -> Result<()> {
        ready::forget_project(&self.inner, was).await
    }

    /// Fails with `AgyError::Settings` when agy cannot read the person's settings.
    pub async fn check_agy_settings(&self) -> Result<()> {
        ready::check_settings(&self.inner).await
    }

    /// These keys of the person's settings get these values, and those with null go; all else
    /// stays. Nothing changes where agy cannot read them.
    pub async fn change_agy_settings(&self, changes: Map<String, Value>) -> Result<()> {
        ready::change_settings(&self.inner, changes).await
    }

    /// Has these tools in the app's own plugin of agy for the rest of this boot, with our hook and
    /// what agy is told of this Linux.
    pub async fn set_agy_tools(&self, tools: AgyTools) -> Result<()> {
        plugin::set_tools(&self.inner, tools).await
    }

    /// Whether agy goes by the app's plugin in a conversation that works in `folder`, a path in
    /// Linux. Early in a boot it waits for the plugin, for half a minute at most.
    pub async fn agy_plugin(&self, folder: &str) -> Result<AgyPlugin> {
        plugin::look(&self.inner, folder).await
    }

    /// One run of agy with these arguments, for at most `limit`; dropped, it ends. Everybody in
    /// Linux can see the arguments: nothing secret belongs there.
    pub async fn run_agy(&self, args: &[&str], limit: Duration) -> Result<AgyOutput> {
        ready::run(&self.inner, args, limit).await
    }

    /// The conversations agy lists, unless nothing changed since `mark`. It is started for it, and
    /// has to be signed in.
    pub async fn agy_conversations(&self, mark: Option<&str>) -> Result<AgyListing> {
        conversations::look(&self.inner, mark).await
    }

    /// All that was said in one nobody has to have open here, unless that is no more than what is
    /// `known`. Nothing of the folder it is about is run for it.
    pub async fn agy_past(
        &self,
        conversation: &str,
        known: AgyPastKnown<'_>,
    ) -> Result<AgyPastRead> {
        conversations::past(&self.inner, conversation, known).await
    }

    /// Makes one of its own of it in `cwd`, the folder it is in itself: up to and with the turn
    /// that `step` is of, or all of it. Others may have it open meanwhile.
    pub async fn fork_agy_conversation(
        &self,
        conversation: &str,
        cwd: &str,
        until: Option<AgyForkUntil>,
    ) -> Result<AgyForked> {
        conversations::fork(&self.inner, conversation, cwd, until).await
    }

    /// Who has it open, but for those that only read it for the two above.
    pub async fn agy_open(&self, conversation: &str) -> Result<AgyOpen> {
        conversations::open(&self.inner, conversation).await
    }

    /// Deletes it with its subagents', and every word of theirs that agy wrote elsewhere; nothing
    /// while somebody has it open. One that was cut off goes on where it is asked again.
    pub async fn delete_agy_conversation(&self, conversation: &str) -> Result<AgyCleaned> {
        conversations::clean(&self.inner, conversation).await
    }
}
