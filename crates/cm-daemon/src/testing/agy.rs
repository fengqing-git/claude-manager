//! Google's own agy in a simulated account's Linux, as a test brings things about there.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_instance::AgyError;
pub use cm_instance::AgyOpen;
use cm_model::{InstanceId, Provider};
use cm_proto::ApiError;

use super::{daemon, simulated};
use crate::providers::accounts::{ProviderAccounts, ProviderNews};
use crate::runtime::FakeAccount;
pub use crate::runtime::{AgyPerson, AgyTalk};

/// The agy of one simulated account.
pub struct GuestAgy(Arc<FakeAccount>);

pub fn guest_agy(data: &Path, instance: InstanceId) -> Option<GuestAgy> {
    Some(GuestAgy(simulated(data, instance)?))
}

impl GuestAgy {
    /// The daemon ended and started again, which leaves the disk of the account's Linux as it was:
    /// `next` has what this one had.
    pub fn goes_on_as(&self, next: &Self) {
        next.0.take_agy_disk(&self.0);
    }

    /// Whether the account had it when its Linux last started, or got it since.
    pub fn is_there(&self) -> bool {
        self.0.has_agy()
    }

    /// From now on it cannot be used for `trouble`, or can again.
    pub fn trouble(&self, trouble: Option<AgyError>) {
        self.0.break_agy(trouble);
    }

    /// The key it goes by.
    pub fn key(&self) -> Option<String> {
        self.0.agy_key()
    }

    /// Its settings name a key from now on, though there is none: as those of a copied account.
    pub fn want_key(&self) {
        self.0.want_agy_key();
    }

    pub fn wants_key(&self) -> bool {
        self.0.agy_wants_key()
    }

    /// Somebody else is signed in from now on, which nothing tells: as in a terminal.
    pub fn set_person(&self, person: AgyPerson) {
        self.0.set_agy_person(person);
    }

    pub fn person(&self) -> AgyPerson {
        self.0.agy_person()
    }

    /// The account with this email signs in where a sign-in waits; `false` when none does.
    pub fn sign_in(&self, email: &str) -> bool {
        self.0.finish_agy_login(Ok(email.to_owned()))
    }

    /// The sign-in that waits fails with these words; `false` when none does.
    pub fn fail_sign_in(&self, words: &str) -> bool {
        self.0.finish_agy_login(Err(words.to_owned()))
    }

    /// How many of its programs run that sign somebody in.
    pub fn logins(&self) -> usize {
        self.0.agy_logins()
    }

    /// The most of them that ever ran at once.
    pub fn most_logins(&self) -> usize {
        self.0.most_agy_logins()
    }

    /// It keeps this Google project from now on, as it does by itself once it works in one.
    pub fn set_project(&self, project: &str) {
        self.0.set_agy_project(project);
    }

    pub fn project(&self) -> Option<String> {
        self.0.kept_agy_project()
    }

    /// What it says of the quota from now on, as `agy usage --json` prints it.
    pub fn set_usage(&self, json: &str) {
        self.0.set_agy_usage(json);
    }

    /// Each of its runs takes this long from now on, and so does a code to be looked at, and a
    /// sign-in to have its page and to end once it is given up.
    pub fn slow(&self, run_time: Duration) {
        self.0.slow_agy(run_time);
    }

    /// Whether it is not ready from now on for whoever needs it, as while it is still installed.
    pub fn hold_back(&self, is_held_back: bool) {
        self.0.hold_agy_back(is_held_back);
    }

    /// From now on it finds no screen, and has whoever signs in bring a code.
    pub fn take_screen(&self) {
        self.0.take_agy_screen();
    }

    /// What it was run for since this was last called.
    pub fn take_runs(&self) -> Vec<String> {
        self.0.take_agy_runs()
    }

    /// Conversations are there from now on.
    pub fn put_records(&self) {
        self.0.put_agy_records();
    }

    pub fn has_records(&self) -> bool {
        self.0.has_agy_records()
    }

    /// It has this conversation from now on, or somebody said something in it, which nothing
    /// tells.
    pub fn put_conversation(&self, talk: AgyTalk) {
        self.0.put_agy_talk(talk);
    }

    /// Somebody has it open there, or has no more.
    pub fn open_conversation(&self, id: &str, open: AgyOpen) {
        self.0.open_agy_talk(id, open);
    }

    /// Somebody deleted it in a terminal.
    pub fn drop_conversation(&self, id: &str) {
        self.0.drop_agy_talk(id);
    }

    /// Whether it tells nothing of what was said from now on.
    pub fn hold_reading(&self, is_mute: bool) {
        self.0.hold_agy_reading(is_mute);
    }

    /// Whether its files can be read no more from now on, though they are there.
    pub fn hold_files(&self, is_out_of_reach: bool) {
        self.0.hold_agy_files(is_out_of_reach);
    }

    /// How long making a copy of one takes from now on.
    pub fn slow_copies(&self, take: Duration) {
        self.0.slow_agy_copies(take);
    }

    /// How long telling of what was said in one takes from now on.
    pub fn slow_reading(&self, take: Duration) {
        self.0.slow_agy_reading(take);
    }

    /// Whether deleting one fails half-way from now on.
    pub fn hold_cleaning(&self, is_stuck: bool) {
        self.0.hold_agy_cleaning(is_stuck);
    }

    pub fn conversations(&self) -> Vec<String> {
        self.0.agy_talks()
    }

    /// What it was started for on account of them since this was last called.
    pub fn take_asked(&self) -> Vec<String> {
        self.0.take_agy_talks_asked()
    }

    /// Its removal finds something nobody knows, and puts it here.
    pub fn put_aside(&self, place: &str) {
        self.0.put_agy_aside(place);
    }
}

/// Brings `instance` to where a conversation with its agy can begin, as one that opens does.
pub async fn agy_ready(data: &Path, instance: InstanceId) -> Option<Result<(), ApiError>> {
    let agy = Arc::clone(&daemon(data)?.agy);
    Some(agy.ready(instance).await)
}

/// Copies `conversation` of `instance` as going back to a message does: up to a step and before the
/// message that is its next one, or all of it.
pub async fn fork_agy(
    data: &Path,
    instance: InstanceId,
    conversation: &str,
    until: Option<(u64, &str)>,
) -> Option<Result<String, ApiError>> {
    let daemon = daemon(data)?;
    let until = until.map(|(step, before)| crate::agy::conversations::Until {
        step,
        before: before.to_owned(),
    });
    let forking = crate::agy::conversations::fork_in_time(&daemon, instance, conversation, until);
    Some(forking.await)
}

/// What a conversation of `instance` with its agy heard.
#[derive(Debug, Clone)]
pub enum AgyHeard {
    Problem(cm_proto::ProviderProblem),
    SignedOut,
    Worked,
}

/// What the account shows by the time this returns.
pub fn hear_of_agy(
    data: &Path,
    instance: InstanceId,
    heard: AgyHeard,
) -> Option<cm_proto::ProviderStatus> {
    let news = match heard {
        AgyHeard::Problem(problem) => ProviderNews::Problem(problem),
        AgyHeard::SignedOut => ProviderNews::SignedOut,
        AgyHeard::Worked => ProviderNews::Worked,
    };
    let agy = Arc::clone(&daemon(data)?.agy);
    agy.heard(instance, news);
    agy.status(instance)
}

/// A turn of `instance` is over, or somebody looks at its quota.
pub fn need_agy_quota(data: &Path, instance: InstanceId) -> Option<()> {
    daemon(data)?.agy.need_quota(instance);
    Some(())
}

/// The sign-in of `started_at` shows only now that it begins, as where somebody pressed once more
/// in between.
pub async fn show_agy_sign_in_begun(
    data: &Path,
    instance: InstanceId,
    started_at: jiff::Timestamp,
    way: cm_proto::ProviderSignInKind,
) -> Option<Result<(), ApiError>> {
    let agy = Arc::clone(&daemon(data)?.agy);
    Some(agy.show_sign_in_begun(instance, started_at, way).await)
}

/// How often what `instance`'s agy is signed in with changed, as a conversation goes by it.
pub fn agy_sign_ins(data: &Path, instance: InstanceId) -> Option<u64> {
    Some(daemon(data)?.agy.sign_ins(instance))
}

/// Records that `instance` has had a conversation with agy, with a copy of it on the computer.
pub async fn put_agy_copy(data: &Path, instance: InstanceId, conversation: &str) -> Option<()> {
    let daemon = daemon(data)?;
    let folder = daemon.paths.instance_dir(instance);
    let folder = folder.join("agy-conversations").join(conversation);
    std::fs::create_dir_all(&folder).ok()?;
    std::fs::write(folder.join("log.jsonl"), "{}\n").ok()?;
    let new = cm_store::ProviderConversation {
        conversation: conversation.to_owned(),
        provider: Provider::Antigravity,
        cwd: "/work".into(),
        title: None,
        preview: None,
        is_headless: false,
        created_at: jiff::Timestamp::UNIX_EPOCH,
        updated_at: jiff::Timestamp::UNIX_EPOCH,
    };
    daemon
        .store
        .call(move |store| store.note_provider_conversation(instance, &new))
        .await
        .ok()
}

/// The copies on the computer of `instance`'s conversations with agy, and how many of those the
/// database knows.
pub async fn agy_copies(data: &Path, instance: InstanceId) -> Option<(Vec<String>, usize)> {
    let daemon = daemon(data)?;
    let folder = daemon
        .paths
        .instance_dir(instance)
        .join("agy-conversations");
    let mut copies: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    copies.sort();
    let known = daemon
        .store
        .call(move |store| store.provider_conversations(instance, Provider::Antigravity))
        .await
        .ok()?;
    Some((copies, known.len()))
}
