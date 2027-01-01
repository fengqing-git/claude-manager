//! Getting Google's package into Linux. Codex's installer does the work (`codex::install`): the
//! pieces, going on where the last run stopped, the scope of its own and what a run says. What
//! differs is in `install.sh` and `unpack.sh`: one program in the package, SHA-512, and a new
//! release that has to answer before it is the one in use.

use cm_guest::GuestClient;
use tokio::time::Instant;

use super::release::{DOWNLOADS, PACKAGES, UNPACKED_BYTES, VERSION};
use crate::codex::{Ended, STOP, end, run};
use crate::error::Result;

const UNIT: &str = "cm-agy-install";
const SCRIPT: &str = concat!(
    include_str!("../codex/common.sh"),
    include_str!("install.sh"),
    include_str!("../codex/pieces.sh"),
    include_str!("unpack.sh"),
);

/// One of a release's packages.
#[derive(Debug, Clone, Copy)]
pub(super) struct Package<'a> {
    /// As `uname -m` says it.
    pub machine: &'a str,
    /// After the address of the release.
    pub path: &'a str,
    pub bytes: u64,
    pub sha512: &'a str,
}

/// What the script is told; only tests tell it anything but [`Source::official`].
#[derive(Debug, Clone)]
pub(super) struct Source<'a> {
    /// Before every path; nothing in a real Linux.
    pub root: &'a str,
    pub uid: u32,
    pub version: &'a str,
    /// The address the packages' paths go after.
    pub downloads: &'a str,
    /// All that curl may speak, as its `--proto` takes it.
    pub protocols: &'a str,
    pub unpacked_bytes: u64,
    pub packages: &'a [Package<'a>],
}

impl Source<'static> {
    pub(super) fn official(uid: u32) -> Self {
        Self {
            root: "",
            uid,
            version: VERSION,
            downloads: DOWNLOADS,
            protocols: "=https",
            unpacked_bytes: UNPACKED_BYTES,
            packages: &PACKAGES,
        }
    }
}

pub(super) fn install_script(source: &Source<'_>) -> String {
    let uid = source.uid.to_string();
    let unpacked = source.unpacked_bytes.to_string();
    let packages: Vec<String> = source
        .packages
        .iter()
        .map(|it| format!("{} {} {} {}", it.machine, it.path, it.bytes, it.sha512))
        .collect();
    let packages = packages.join("\n");
    super::script(
        "install",
        &[
            ("root", source.root),
            ("uid", uid.as_str()),
            ("version", source.version),
            ("downloads", source.downloads),
            ("protocols", source.protocols),
            ("unpacked", unpacked.as_str()),
            ("packages", packages.as_str()),
        ],
        SCRIPT,
    )
}

fn stop_script() -> String {
    let unit = format!("{UNIT}.scope");
    super::script("stop", &[("unit", unit.as_str())], STOP)
}

/// Runs the script once, until `deadline`; `progress` hears every new percentage of the
/// download. After one that was cut off, [`stop`] has to come before the next.
pub(super) async fn attempt(
    client: &GuestClient,
    uid: u32,
    deadline: Instant,
    progress: impl FnMut(u8) + Send + 'static,
) -> Ended {
    let script = install_script(&Source::official(uid));
    run(client, UNIT, &script, deadline, progress).await
}

/// Ends what an attempt that was cut off left running in Linux.
pub(super) async fn stop(client: &GuestClient) -> Result<()> {
    let action = "stopping an earlier installation of agy";
    end(client, &stop_script(), action).await
}
