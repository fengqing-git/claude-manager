//! `<data>/monitoring/plugin-accounts.json`: accounts whose Linux may hold receiver plugins
//! this computer installed, by id only. They are the only accounts that are not team-managed
//! seats whose Linux is ever asked about plugins, so plugins are removed from a Linux that
//! stopped being a seat, even after a restart or another sign-in.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

use crate::auth::{read_private, remove_private, write_private};

const LIMIT: u64 = 1024 * 1024;

#[derive(Clone)]
pub(crate) struct HolderFile {
    path: PathBuf,
}

#[derive(Default, Serialize, Deserialize)]
struct Holders {
    #[serde(default)]
    accounts: BTreeSet<InstanceId>,
}

impl HolderFile {
    pub(crate) fn new(data: &Path) -> Self {
        Self {
            path: data.join("monitoring").join("plugin-accounts.json"),
        }
    }

    pub(crate) fn load(&self) -> BTreeSet<InstanceId> {
        match read_private(&self.path, LIMIT) {
            Ok(Some(bytes)) => serde_json::from_slice::<Holders>(&bytes)
                .map(|holders| holders.accounts)
                .unwrap_or_default(),
            Ok(None) => BTreeSet::new(),
            Err(error) => {
                tracing::warn!(%error, "could not read which accounts hold receiver plugins");
                BTreeSet::new()
            }
        }
    }

    pub(crate) fn save(&self, accounts: &BTreeSet<InstanceId>) -> io::Result<()> {
        if accounts.is_empty() {
            return remove_private(&self.path);
        }
        let holders = Holders {
            accounts: accounts.clone(),
        };
        let bytes = serde_json::to_vec(&holders).map_err(io::Error::other)?;
        write_private(&self.path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_accounts_until_none_is_left() {
        let data = tempfile::tempdir().unwrap();
        let file = HolderFile::new(data.path());
        assert!(file.load().is_empty());
        let accounts = BTreeSet::from([InstanceId::generate(), InstanceId::generate()]);
        file.save(&accounts).unwrap();
        assert_eq!(file.load(), accounts);
        file.save(&BTreeSet::new()).unwrap();
        assert!(!data.path().join("monitoring/plugin-accounts.json").exists());
        std::fs::write(data.path().join("monitoring/plugin-accounts.json"), b"junk").unwrap();
        assert!(file.load().is_empty());
    }
}
