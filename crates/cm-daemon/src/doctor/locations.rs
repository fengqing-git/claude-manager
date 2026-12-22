//! The places outside the data folder that accounts' Linux disks are in: whether each can be
//! reached, how much room its disk has and, on a Mac, whether that is encrypted. And what deleted
//! accounts left in a place that was away.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::PathBuf;

use cm_instance::{DiskLocation, InstanceError};
use cm_model::{DiskLocationId, InstanceId};
use cm_platform::DiskFacts;
use cm_proto::{Check, CheckId, CheckOutcome, CheckStatus};
use cm_store::{DiskLeftoverRecord, DiskLocationRecord};

use super::checks;
use crate::account_files::within_limit;
use crate::daemon::Daemon;
use crate::errors::Chain;

/// Sorted by path; nothing while every account's disk is in the data folder.
pub(super) async fn run(daemon: &Daemon) -> Vec<Check> {
    let places = daemon.disk_locations.all();
    let loaded = daemon
        .store
        .call(|store| Ok((store.list_instances()?, store.disk_leftovers()?)))
        .await;
    let (accounts, leftovers) = match loaded {
        Ok((accounts, leftovers)) => (Some(accounts), leftovers),
        Err(error) => {
            tracing::warn!(code = %error.code, "could not look up what is in the folders for accounts' disks");
            (None, Vec::new())
        }
    };
    // All at once: one that hangs holds up the others no longer than itself.
    let found = futures::future::join_all(places.iter().map(|place| {
        look(DiskLocation {
            id: place.id.as_uuid(),
            root: PathBuf::from(&place.path),
            profile: daemon.profile(),
        })
    }))
    .await;

    let for_new_accounts = daemon.preferences.borrow().new_account_disk_location;
    let is_in_use = |id: DiskLocationId| {
        for_new_accounts == Some(id)
            || accounts.as_ref().is_none_or(|accounts| {
                accounts
                    .iter()
                    .any(|account| account.disk_location == Some(id))
            })
    };
    let mut all = Vec::new();
    for (place, found) in places.iter().zip(&found) {
        let is_used = is_in_use(place.id);
        let told = lines(&place.path, found).into_iter();
        all.extend(told.map(|line| weighed(line, is_used)));
    }
    let known: HashSet<InstanceId> = accounts
        .iter()
        .flatten()
        .map(|account| account.id)
        .collect();
    all.extend(left_behind(&leftovers, &known, &places));
    all.sort_by(|a, b| a.params.get("path").cmp(&b.params.get("path")));
    all
}

/// What is known of the disk under a place that is there and still the one the user chose. A disk
/// that does not answer counts as away.
async fn look(place: DiskLocation) -> io::Result<DiskFacts> {
    let path = place.root.clone();
    let found = within_limit(move || facts(&place))
        .await
        .unwrap_or_else(|| Err(io::ErrorKind::TimedOut.into()));
    if let Err(error) = &found {
        tracing::info!(path = %path.display(), error = %Chain(error), "a folder for accounts' disks cannot be reached");
    }
    found
}

/// Blocks.
fn facts(place: &DiskLocation) -> io::Result<DiskFacts> {
    place.check().map_err(|error| match error {
        InstanceError::DiskLocationMissing { source, .. } => source,
        other => io::Error::other(other.to_string()),
    })?;
    cm_platform::disk_facts(&place.root)
}

/// What was found of the place at `path`: its room and, on a Mac, its encryption, or the one
/// thing that keeps everybody out of it.
fn lines(path: &str, found: &io::Result<DiskFacts>) -> Vec<Check> {
    let lines = match found {
        Err(error) => vec![unreachable(error)],
        Ok(facts) => {
            let room = checks::free_space(CheckId::DiskLocation, facts.available_bytes);
            let encryption =
                checks::encryption(CheckId::DiskLocationEncryption, facts.is_encrypted);
            std::iter::once(room)
                .chain(cfg!(target_os = "macos").then_some(encryption))
                .collect()
        }
    };
    lines
        .into_iter()
        .map(|line| line.with_param("path", path))
        .collect()
}

fn unreachable(error: &io::Error) -> Check {
    use io::ErrorKind as Kind;
    let (status, outcome) = match error.kind() {
        Kind::PermissionDenied => (CheckStatus::Error, CheckOutcome::Denied),
        // Nothing is there, nothing answers, or something else is in its place.
        Kind::NotFound | Kind::TimedOut | Kind::NotADirectory | Kind::InvalidData => {
            (CheckStatus::Error, CheckOutcome::Missing)
        }
        _ => (CheckStatus::Warning, CheckOutcome::Unknown),
    };
    Check::new(CheckId::DiskLocation, status, outcome)
}

/// Trouble with a place that no account's disk is in and new ones don't go to is worth knowing,
/// but keeps nothing from working.
fn weighed(mut line: Check, is_used: bool) -> Check {
    if !is_used {
        line.status = line.status.min(CheckStatus::Info);
    }
    line
}

/// One line for each place that something of deleted accounts is still in. `accounts` are those
/// there are.
fn left_behind(
    leftovers: &[DiskLeftoverRecord],
    accounts: &HashSet<InstanceId>,
    places: &[DiskLocationRecord],
) -> Vec<Check> {
    let mut found: BTreeMap<DiskLocationId, (&str, Vec<&str>)> = BTreeMap::new();
    for leftover in leftovers {
        // A deletion that did not go through can leave its record.
        if accounts.contains(&leftover.instance) {
            continue;
        }
        let known = places.iter().find(|place| place.id == leftover.location);
        let path = known.map_or(leftover.path.as_str(), |place| place.path.as_str());
        let (last_seen, names) = found.entry(leftover.location).or_default();
        *last_seen = path;
        if !names.contains(&leftover.account.as_str()) {
            names.push(&leftover.account);
        }
    }
    found
        .into_values()
        .map(|(path, names)| {
            Check::new(
                CheckId::DiskLocation,
                CheckStatus::Info,
                CheckOutcome::Leftover,
            )
            .with_param("path", path)
            .with_param("accounts", names.join("\n"))
        })
        .collect()
}

#[cfg(test)]
#[path = "locations_tests.rs"]
mod tests;
