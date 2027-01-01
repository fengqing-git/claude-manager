//! Takes the account's agy out of Linux again (`remove.sh`): what we put there, Google's package,
//! the person's key and agy's sign-in. Their conversations stay unless they want those gone as
//! well, so they are back once the account has agy again.

use std::time::Duration;

use cm_guest::{ExitStatus, GuestClient, RunOpts};

use super::{AgyError, key};
use crate::error::{InstanceError, Result, chain, excerpt};
use crate::store::UserRecord;

/// Far more than programs that do not want to end can take.
const TIMEOUT: Duration = Duration::from_secs(120);
/// How the script ends when the conversations are to go too, but their folder leads elsewhere.
const LINKED: ExitStatus = ExitStatus::Code(3);

/// What became of the removal, once agy is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyRemoved {
    /// The folder, as `~/.gemini/…`, that now has what was in agy's own and is neither known to be
    /// agy's nor known to be the person's: it may be a script of theirs that their settings name.
    /// `None` when there was nothing of the kind. It is the person's to look at and to delete.
    pub set_aside: Option<String>,
}

pub(super) async fn remove(
    client: &GuestClient,
    user: &UserRecord,
    deletes_records: bool,
) -> Result<AgyRemoved> {
    // First, as our program for the settings goes too: without the key, agy would not start by the
    // one that asks for it. It may be gone already, and settings that nobody can read stay.
    if let Err(error) = key::forget(client, user).await {
        tracing::debug!(error = %chain(&error), "agy's settings stay as they are");
    }
    let options = RunOpts {
        timeout: TIMEOUT,
        ..RunOpts::sudo()
    };
    let output = client
        .run(&script("", user, deletes_records), options)
        .await?;
    if !output.status.is_success() {
        return Err(not_removed(&output.status, &output.stderr_text()));
    }
    Ok(removed(&output.stdout_text()))
}

/// Of what the script said, the last line.
pub(super) fn removed(said: &str) -> AgyRemoved {
    let last = said.lines().next_back().unwrap_or_default();
    AgyRemoved {
        set_aside: last.strip_prefix("set aside ").map(str::to_owned),
    }
}

/// The script's reason is the last it said.
fn not_removed(status: &ExitStatus, said: &str) -> InstanceError {
    let reason = said.lines().rfind(|line| !line.trim().is_empty());
    AgyError::NotRemoved {
        is_linked: *status == LINKED,
        reason: excerpt(reason.unwrap_or("the removal was cut off")),
    }
    .into()
}

/// `root` is empty but for the tests.
pub(super) fn script(root: &str, user: &UserRecord, deletes_records: bool) -> String {
    let uid = user.uid.to_string();
    let variables = [
        ("root", root),
        ("uid", uid.as_str()),
        ("home", user.home.as_str()),
        ("deletes_records", if deletes_records { "yes" } else { "" }),
    ];
    let body = concat!(
        include_str!("../codex/common.sh"),
        include_str!("remove.sh")
    );
    super::script("remove", &variables, body)
}
