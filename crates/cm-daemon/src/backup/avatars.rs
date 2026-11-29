//! Account pictures in a settings backup: each kept PNG in base64 inside its account's record
//! (`avatarImage`), which older Apps read past. Only as many as fit in [`BUDGET`] go in, so
//! every App can still open the file (16 MiB at most).

use std::collections::BTreeMap;
use std::path::Path;

use cm_model::{Instance, InstanceId};

use super::format::Payload;
use crate::avatar::picture::Picture;
use crate::avatar::{copy, file};
use crate::daemon::Daemon;
use crate::errors::{Chain, api};

/// Base64 characters of pictures one backup holds, leaving the rest of the 16 MiB limit to
/// the settings themselves (a few hundred KiB at most).
pub(super) const BUDGET: usize = 12 * 1024 * 1024;

/// Blocking. The pictures of the accounts that have one, in display order, while they fit.
pub(super) fn collect(instances: &Path, accounts: &[Instance]) -> BTreeMap<InstanceId, String> {
    let mut room = BUDGET;
    let mut pictures = BTreeMap::new();
    for account in accounts {
        let folder = instances.join(account.id.to_string());
        let Some(encoded) = copy::encoded(&folder, account.id, account.avatar.as_deref()) else {
            continue;
        };
        if encoded.len() > room {
            tracing::warn!(instance = %account.id, "an account's picture does not fit in the backup; it is left out");
            continue;
        }
        room -= encoded.len();
        pictures.insert(account.id, encoded);
    }
    pictures
}

impl Payload {
    pub(super) fn attach_avatars(&mut self, mut pictures: BTreeMap<InstanceId, String>) {
        for instance in &mut self.instances {
            instance.avatar_image = pictures.remove(&instance.id);
        }
    }

    /// Characters the pictures add to the JSON.
    pub(super) fn avatars_len(&self) -> usize {
        self.instances
            .iter()
            .filter_map(|instance| instance.avatar_image.as_ref())
            .map(|encoded| encoded.len() + 32)
            .sum()
    }
}

/// Blocking. The carried pictures, checked and written again as chosen ones are; those that
/// can't be used are left out (logged), and their accounts keep the picture they have.
pub(super) fn decode(payload: &Payload) -> Vec<(InstanceId, Picture)> {
    payload
        .instances
        .iter()
        .filter_map(|instance| {
            let encoded = instance.avatar_image.as_deref()?;
            copy::decoded(encoded, instance.id).map(|picture| (instance.id, picture))
        })
        .collect()
}

/// After the restore committed: puts each picture in its account's folder and records its
/// version, in `restored` too. An account whose picture fails keeps what it had.
pub(super) async fn place(
    daemon: &Daemon,
    restored: &mut [Instance],
    pictures: Vec<(InstanceId, Picture)>,
) {
    for (id, picture) in pictures {
        let Some(instance) = restored.iter_mut().find(|instance| instance.id == id) else {
            continue;
        };
        let lock = daemon.instance_update_lock(id);
        let _updating = lock.lock().await;
        let folder = daemon.paths.instance_dir(id);
        let png = picture.png;
        let written = tokio::task::spawn_blocking(move || {
            file::ensure_folder(&folder)?;
            file::write(&folder, &png)
        })
        .await
        .map_err(api);
        match written {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(instance = %id, error = %Chain(&error), "could not restore an account's picture");
                continue;
            }
            Err(error) => {
                tracing::warn!(instance = %id, code = %error.code, "could not restore an account's picture");
                continue;
            }
        }
        let version = picture.version;
        let recorded = {
            let version = version.clone();
            daemon
                .store
                .call(move |store| store.set_instance_avatar(id, Some(&version)))
                .await
        };
        match recorded {
            Ok(()) => instance.avatar = Some(version),
            Err(error) => {
                tracing::warn!(instance = %id, code = %error.code, "could not record a restored account's picture");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avatar::picture::{self, tests_support::photo};
    use crate::backup::fixtures::{decode_value, json_of, payload, settings};

    #[test]
    fn pictures_travel_in_the_account_record_and_come_back() {
        let original = picture::normalize(&photo(64, 48), None).unwrap();
        let instances = tempfile::tempdir().unwrap();
        let mut stored = settings();
        stored.instances[0].avatar = Some(original.version.clone());
        let accounts = stored.instances.clone();
        let folder = instances.path().join(accounts[0].id.to_string());
        file::ensure_folder(&folder).unwrap();
        file::write(&folder, &original.png).unwrap();

        let mut backup = Payload::new(
            stored,
            BTreeMap::new(),
            BTreeMap::new(),
            jiff::Timestamp::UNIX_EPOCH,
        )
        .unwrap();
        backup.attach_avatars(collect(instances.path(), &accounts));
        let json = json_of(&backup);
        assert!(json["instances"][0]["avatarImage"].is_string());
        assert!(json["instances"][0].get("avatar").is_none());
        assert_eq!(json["version"], 1, "older Apps still open it");

        let decoded = decode_value(&json).unwrap();
        let pictures = decode(&decoded);
        assert_eq!(pictures.len(), 1);
        assert_eq!(pictures[0].0, accounts[0].id);
        assert_eq!(pictures[0].1.png, original.png);
        assert_eq!(pictures[0].1.version, original.version);
    }

    #[test]
    fn older_backups_and_unusable_pictures_bring_none() {
        let json = json_of(&payload());
        assert!(json["instances"][0].get("avatarImage").is_none());
        assert!(decode(&decode_value(&json).unwrap()).is_empty());

        let mut json = json_of(&payload());
        json["instances"][0]["avatarImage"] = "bm90IGEgcGljdHVyZQ==".into();
        let decoded = decode_value(&json).expect("a bad picture is no reason to refuse the backup");
        assert!(decode(&decoded).is_empty());
    }

    #[test]
    fn only_what_fits_goes_in() {
        let instances = tempfile::tempdir().unwrap();
        let base = settings().instances.remove(0);
        // Larger than any picture the daemon keeps, to reach the budget with a few accounts.
        let largest = [
            b"\x89PNG\r\n\x1a\n".as_slice(),
            &vec![7; file::MAX_STORED_BYTES - 8],
        ]
        .concat();
        let accounts: Vec<Instance> = (0..5)
            .map(|_| {
                let mut account = base.clone();
                account.id = InstanceId::generate();
                account.avatar = Some("0123456789abcdef".into());
                let folder = instances.path().join(account.id.to_string());
                file::ensure_folder(&folder).unwrap();
                std::fs::write(folder.join(file::FILE_NAME), &largest).unwrap();
                account
            })
            .collect();
        let collected = collect(instances.path(), &accounts);
        assert_eq!(collected.len(), 4, "the fifth does not fit");
        assert!(collected.values().map(String::len).sum::<usize>() <= BUDGET);
        assert!(!collected.contains_key(&accounts[4].id));
        let mut none = accounts[0].clone();
        none.avatar = None;
        assert!(collect(instances.path(), &[none]).is_empty());
    }
}
