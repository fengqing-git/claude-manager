//! Creating an account's Linux: keys, a clone of the current base image, the
//! first-boot seed, and finally the record that marks it complete.
//!
//! The account folder may already exist and hold other things (the daemon
//! creates it with the account and may keep its own files there), so only
//! our own entries are ever written or removed: `vm/`, `keys/`, the record
//! and the `.creating` marker. The marker exists for the whole run, so an
//! interrupted create can be discarded safely; our entries without it are
//! never touched. A disk that belongs in a folder of the user's is only made
//! while that folder is there.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use cm_model::HardwareProfile;
use cm_vm::seed::{GuestNetwork, GuestUser, SeedConfig, SeedKeys};
use cm_vm::{MacAddress, ShareSet, disk};
use uuid::Uuid;

use crate::boot::vm_spec;
use crate::disk_location;
use crate::error::{InstanceError, Result};
use crate::instance_dir::InstanceDir;
use crate::kept_stopped;
use crate::runtime::Inner;
use crate::state::{InstanceState, StopCause};
use crate::store::InstanceRecord;

pub(crate) async fn create(inner: &Arc<Inner>) -> Result<()> {
    let mut is_kept = false;
    let is_creating = inner.state.send_if_modified(|state| {
        is_kept = inner.is_kept_stopped.load(Ordering::Acquire);
        let is_startable = state.is_startable() && !is_kept;
        if is_startable {
            *state = InstanceState::Creating;
        }
        is_startable
    });
    if is_kept {
        return Err(kept_stopped::refusal());
    }
    if !is_creating {
        return Err(InstanceError::Busy("Linux is running or being created"));
    }
    // In its own task: a caller that gives up must not leave the state at `Creating`.
    let task_inner = Arc::clone(inner);
    tokio::spawn(async move {
        let result = run(&task_inner).await;
        task_inner.set_state(InstanceState::Stopped(StopCause::NotStarted));
        if let Err(error) = &result {
            tracing::warn!(instance = %task_inner.spec.id, %error, "creating Linux failed");
        }
        result
    })
    .await
    .map_err(InstanceError::join("creating Linux"))?
}

struct NewFiles {
    id: Uuid,
    /// Chosen from the account's machine, so Linux is called something a person would use.
    hostname: String,
    timezone: String,
    disk_bytes: u64,
    user: GuestUser,
    /// The address the seed pins and the record keeps, so a copy preserves its network.
    network_mac: String,
}

async fn run(inner: &Arc<Inner>) -> Result<()> {
    let dir = inner.dir();
    disk_location::check(dir.clone()).await?;
    let images = Arc::clone(&inner.images);
    let image = tokio::task::spawn_blocking(move || images.current())
        .await
        .map_err(InstanceError::join("finding the base image"))??
        .ok_or(InstanceError::NoBaseImage)?;
    let account = &inner.account;
    let (resources, timezone, hardware) = {
        let settings = inner.settings.lock();
        (
            settings.resources,
            settings.timezone.clone(),
            settings.hardware.clone(),
        )
    };
    let user = choose_user(&inner.paths.instances, account).await?;
    let initialization_user = user.clone();
    let hostname = choose_hostname(&inner.paths.instances, &hardware, &user.name).await?;
    // The locale is generated and set when Linux first boots (see `environment`).
    let files = NewFiles {
        id: inner.spec.id,
        hostname: hostname.clone(),
        timezone,
        disk_bytes: resources.disk_bytes,
        user,
        network_mac: hardware.nic.mac.clone(),
    };
    let network_mac = files.network_mac.clone();
    let record = InstanceRecord::new(image.version.clone(), &files.user, network_mac, hostname);
    let new_dir = dir.clone();
    let base = image.disk.clone();
    let hypervisor = inner.hypervisor.clone();
    tokio::task::spawn_blocking(move || {
        write_files(&new_dir, &base, &files, hypervisor.guest_bridge_seed()?)
    })
    .await
    .map_err(InstanceError::join("creating the account files"))??;

    // Ask the helper whether this VM can run at all before calling it created.
    let spec = vm_spec(
        inner.spec.id,
        &resources,
        &dir,
        ShareSet::default(),
        &record.guest_user,
        &hardware,
    );
    let initialized = if hardware
        .presentation
        .as_ref()
        .is_some_and(|presentation| presentation.chassis_type.is_some())
    {
        crate::initialize_disk_identity(
            inner.hypervisor.as_ref(),
            &image.disk,
            &dir,
            &initialization_user,
        )
        .await
        .map(drop)
    } else {
        Ok(())
    };
    let validated = match initialized {
        Ok(()) => inner.hypervisor.prepare(&spec).await.map_err(Into::into),
        Err(error) => Err(error),
    };
    tokio::task::spawn_blocking(move || commit(&dir, validated, &record))
        .await
        .map_err(InstanceError::join("saving the account record"))??;
    tracing::info!(instance = %inner.spec.id, base_image = %image.version, "created Linux");
    Ok(())
}

/// A host name no other account already uses, picked for this machine's class.
/// An ordinary first name that neither a sibling account's Linux nor the host account uses,
/// so the account does not carry its owner's name or look like the owner's other accounts.
async fn choose_user(instances: &Path, account: &crate::spec::HostAccount) -> Result<GuestUser> {
    let instances = instances.to_owned();
    let host_name = account.name.clone();
    let name = tokio::task::spawn_blocking(move || {
        let mut taken = used_user_names(&instances);
        taken.push(host_name);
        cm_vm::seed::names::pick(&random_seed(), &taken)
    })
    .await
    .map_err(InstanceError::join("choosing the Linux user name"))?;
    Ok(GuestUser::named(&name, account.uid, account.gid)?)
}

fn random_seed() -> [u8; 32] {
    let mut seed = [0u8; 32];
    seed[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    seed[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    seed
}

async fn choose_hostname(
    instances: &Path,
    hardware: &HardwareProfile,
    user: &str,
) -> Result<String> {
    let instances = instances.to_owned();
    let hardware = hardware.clone();
    let user = user.to_owned();
    tokio::task::spawn_blocking(move || {
        let taken = used_hostnames(&instances);
        cm_vm::seed::hostname::generate(&hardware, &user, &random_seed(), &taken)
    })
    .await
    .map_err(InstanceError::join("choosing the host name"))
}

/// Every name a sibling account already recorded. Unreadable records are skipped: this only
/// decides how a new account looks, never whether one exists.
fn used_hostnames(instances: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = std::fs::read_dir(instances) else {
        return names;
    };
    for entry in entries.flatten() {
        if let Ok(Some(record)) = InstanceRecord::load(&entry.path().join("instance.json"))
            && let Some(name) = record.hostname
        {
            names.push(name);
        }
    }
    names
}

/// The Linux user of every sibling account, read the same way as [`used_hostnames`].
fn used_user_names(instances: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(instances) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| InstanceRecord::load(&entry.path().join("instance.json")).ok()?)
        .map(|record| record.guest_user.name)
        .collect()
}

/// Blocks. On failure none of our entries is left behind.
fn write_files(
    dir: &InstanceDir,
    base: &Path,
    files: &NewFiles,
    bridge: Option<cm_vm::seed::GuestBridge>,
) -> Result<()> {
    if is_there(&dir.record())? {
        return Err(InstanceError::AlreadyCreated);
    }
    dir.check_location()?;
    if is_there(&dir.creating_marker())? {
        remove_partial(dir);
    } else {
        for entry in dir.own_entries() {
            if is_there(&entry)? && !remove_empty(&entry) {
                return Err(InstanceError::UnknownFiles(entry));
            }
        }
    }
    dir.create_private_dirs()?;
    std::fs::write(dir.creating_marker(), dir.creating_marker_text())
        .map_err(InstanceError::io("marking the account as being created"))?;
    let result = write_new_files(dir, base, files, bridge.as_ref());
    if result.is_err() {
        remove_partial(dir);
    }
    result
}

/// Whether anything has this name. Not being able to tell is an error: taken for nothing, what
/// is there would be written over.
fn is_there(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(InstanceError::io("looking for the account's files")(error)),
    }
}

/// Removes an empty folder, all that a create leaves when it is cut short before its marker.
fn remove_empty(entry: &Path) -> bool {
    let is_folder = std::fs::symlink_metadata(entry)
        .is_ok_and(|found| found.is_dir() && !cm_platform::is_reparse(&found));
    is_folder && std::fs::remove_dir(entry).is_ok()
}

fn write_new_files(
    dir: &InstanceDir,
    base: &Path,
    files: &NewFiles,
    bridge: Option<&cm_vm::seed::GuestBridge>,
) -> Result<()> {
    let keys = cm_guest::keys::create_instance_keys(&dir.keys())?;
    let method = disk::create_instance_disk(base, &dir.disk(), files.disk_bytes)?;
    tracing::debug!(?method, "instance disk created");
    let config = SeedConfig {
        instance_id: files.id,
        hostname: files.hostname.clone(),
        user: files.user.clone(),
        mac: MacAddress::parse(&files.network_mac)
            .ok_or_else(|| InstanceError::Record("invalid network address".into()))?,
        network: GuestNetwork::default(),
        keys: SeedKeys {
            authorized_key: keys.client_public.clone(),
            host_private_key: keys.host_private.clone(),
            host_public_key: keys.host_public.clone(),
        },
        timezone: files.timezone.clone(),
    };
    cm_vm::seed::write_seed_with_bridge(&config, &dir.seed(), bridge)?;
    Ok(())
}

/// Blocks. Writes the record (the account now exists) or discards everything.
fn commit(dir: &InstanceDir, validated: Result<()>, record: &InstanceRecord) -> Result<()> {
    let saved = validated.and_then(|()| record.save(&dir.record()));
    match saved {
        Ok(()) => {
            if let Err(error) = std::fs::remove_file(dir.creating_marker()) {
                tracing::debug!(%error, "cannot remove the creation marker");
            }
            Ok(())
        }
        Err(error) => {
            remove_partial(dir);
            Err(error)
        }
    }
}

/// Removes our entries of an unfinished create, marker last; anything else stays. What cannot
/// be removed from a location, or is in one that is away, keeps the marker, so that the next
/// `create` discards it. In a location this create was not for, the account's folder is not
/// ours: a computer restored from the same backup has accounts with the same ids.
fn remove_partial(dir: &InstanceDir) {
    let location = dir.location();
    let is_disk_ours = location.is_none()
        || std::fs::read_to_string(dir.creating_marker())
            .is_ok_and(|text| text == dir.creating_marker_text());
    let mut is_disk_left =
        is_disk_ours && location.is_some_and(|location| location.check().is_err());
    for entry in dir.own_entries() {
        let is_disk = entry == dir.vm();
        if (is_disk && !is_disk_ours)
            || (is_disk_left && (is_disk || entry == dir.creating_marker()))
        {
            continue;
        }
        let removed = if entry.is_dir() {
            std::fs::remove_dir_all(&entry)
        } else {
            std::fs::remove_file(&entry)
        };
        let is_gone = match removed {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Err(error) => {
                is_disk_left |= is_disk && location.is_some();
                tracing::warn!(%error, entry = %entry.display(), "cannot remove part of an unfinished account");
                false
            }
        };
        // From now on a folder of that name there is another computer's, should the marker stay.
        if is_gone && is_disk && location.is_some() {
            let _ = std::fs::write(dir.creating_marker(), "");
        }
    }
}

#[cfg(test)]
#[path = "create_tests.rs"]
mod tests;
