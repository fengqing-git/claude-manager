//! The run's own folder, `$CM_CHAIN_HOME`: the daemon's data (the app's `CM_HOME` too), and in
//! `chain/` this tool's files: the VM programs as the daemon looks for them, the dev proxy's
//! log, reports, and what a later run reuses. The folder shared with the account is beside it.

use std::fs::{OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use cm_model::{InstanceId, ProxyId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const ACCOUNT_NAME: &str = "Chain";
const DEFAULT_APP: &str = "/Applications/Claude Manager.app";
const DISPLAY_NAME: &str = "cm-desktop-display";
const STATE_FILE: &str = "state.json";
/// The throwaway account's keyring password, so a later run of the daemon (whose secrets live
/// in memory) gives Linux the same one.
const PASSWORD_FILE: &str = "keyring-password";

pub struct Home {
    /// The daemon's data folder.
    pub root: PathBuf,
    /// This tool's files.
    pub aux: PathBuf,
    /// The folder shared with the account, `$CM_CHAIN_HOME-share`.
    share: PathBuf,
}

/// The account and proxy the last run made.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saved {
    pub account: InstanceId,
    pub command: String,
    pub proxy: ProxyId,
}

impl Home {
    pub fn from_env() -> Self {
        let root = std::env::var_os("CM_CHAIN_HOME")
            .map(PathBuf::from)
            .expect("set CM_CHAIN_HOME to this run's own data folder on the external disk");
        assert!(root.is_absolute(), "CM_CHAIN_HOME must be absolute");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        std::fs::set_permissions(&root, Permissions::from_mode(0o700)).unwrap();
        let aux = root.join("chain");
        for folder in ["mac-home", "frames"] {
            std::fs::create_dir_all(aux.join(folder)).unwrap();
        }
        // Linux may never see the daemon's own folders, so the shared one lies beside them.
        let mut share = root.clone().into_os_string();
        share.push("-share");
        let share = PathBuf::from(share);
        std::fs::create_dir_all(&share).unwrap();
        Self { root, aux, share }
    }

    pub fn share(&self) -> PathBuf {
        self.share.clone()
    }

    /// The base image must be in place: nothing downloads it with unchecked membership.
    pub fn check_image(&self) -> String {
        let linux = self.root.join("components/linux");
        let current = std::fs::read_to_string(linux.join("current")).unwrap_or_default();
        let version = current.trim().to_owned();
        assert!(
            !version.is_empty() && linux.join(&version).join("disk.raw").is_file(),
            "no base image in {}; clone one in (cp -c) with its `current` file",
            linux.display()
        );
        version
    }

    /// The VM programs where the daemon looks for them: the installed app's helper, QEMU and
    /// firmware through links (used, never changed), and the display program from the guest
    /// build as a copy, since the daemon refuses a link. `CM_VMHELPER` must name the helper
    /// here. Returns the display program's path and sha256.
    pub fn prepare_programs(&self) -> (PathBuf, String) {
        let app = std::env::var_os("CM_CHAIN_APP")
            .map_or_else(|| PathBuf::from(DEFAULT_APP), PathBuf::from)
            .join("Contents");
        let programs = self.aux.join("vm/MacOS");
        let resources = self.aux.join("vm/Resources");
        std::fs::create_dir_all(&programs).unwrap();
        std::fs::create_dir_all(resources.join("linux-desktop")).unwrap();
        for name in ["cm-vmhelper", "cm-sandbox"] {
            relink(&app.join("MacOS").join(name), &programs.join(name));
        }
        for name in ["qemu", "linux-bridge"] {
            relink(&app.join("Resources").join(name), &resources.join(name));
        }
        let helper = programs.join("cm-vmhelper");
        let named = std::env::var_os("CM_VMHELPER").map(PathBuf::from);
        assert_eq!(
            named.as_deref(),
            Some(helper.as_path()),
            "set CM_VMHELPER={} so the daemon finds the display program beside it",
            helper.display()
        );
        let source = std::env::var_os("CM_CHAIN_DISPLAY").map_or_else(
            || {
                Path::new(env!("CARGO_MANIFEST_DIR")).join(
                    "../../target/agent-guest/aarch64-unknown-linux-musl/release/cm-desktop-display",
                )
            },
            PathBuf::from,
        );
        let bytes = std::fs::read(&source)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", source.display()));
        assert!(
            bytes.starts_with(b"\x7fELF"),
            "{} is not a Linux program",
            source.display()
        );
        let display = resources.join("linux-desktop").join(DISPLAY_NAME);
        let _ = std::fs::remove_file(&display);
        std::fs::write(&display, &bytes).unwrap();
        std::fs::set_permissions(&display, Permissions::from_mode(0o755)).unwrap();
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        (display, digest)
    }

    pub fn saved(&self) -> Option<Saved> {
        let text = std::fs::read_to_string(self.aux.join(STATE_FILE)).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self, saved: &Saved) {
        std::fs::write(
            self.aux.join(STATE_FILE),
            serde_json::to_vec_pretty(saved).unwrap(),
        )
        .unwrap();
    }

    pub fn forget(&self) {
        let _ = std::fs::remove_file(self.aux.join(STATE_FILE));
        let _ = std::fs::remove_file(self.aux.join(PASSWORD_FILE));
    }

    pub fn saved_password(&self) -> Option<Vec<u8>> {
        std::fs::read(self.aux.join(PASSWORD_FILE)).ok()
    }

    /// Owner-only, like the keychain item it stands in for.
    pub fn save_password(&self, password: &[u8]) {
        let path = self.aux.join(PASSWORD_FILE);
        let _ = std::fs::remove_file(&path);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        file.write_all(password).unwrap();
    }
}

fn relink(target: &Path, link: &Path) {
    assert!(target.exists(), "{} is missing", target.display());
    let _ = std::fs::remove_file(link);
    symlink(target, link).unwrap();
}
