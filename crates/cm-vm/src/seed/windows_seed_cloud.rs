//! The files cloud-init's NoCloud source reads from a Windows seed, compared with the form
//! Claude Manager writes them in: a changed `instance-id` would run the per-instance modules
//! again, and any other key, file or network setting could have Linux do more as root.
//!
//! Report only in 0.1.47: the forms come from this code's history since 2026-10-28, while
//! public Windows builds are older and copies are only unit-tested, so a real seed could differ
//! and must still start. A difference is logged and counted (`counts`, in a report's
//! `system.json`); later releases refuse it once real seeds are confirmed (docs/vm.md).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};

use fatfs::{FileSystem, FsOptions};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::value::RawValue;
use uuid::Uuid;

use super::invalid;
use crate::VmError;
use crate::spec::MacAddress;

/// Every path user-data has written (`user_data.rs`), the two bridge units included: seeds from
/// before the current bootstrap still carry them.
const WRITTEN_PATHS: [&str; 12] = [
    "/etc/ssh/sshd_config.d/50-cm.conf",
    "/etc/sysctl.d/60-cm.conf",
    "/etc/systemd/timesyncd.conf.d/50-cm.conf",
    "/etc/systemd/resolved.conf.d/50-cm.conf",
    "/etc/default/grub.d/99-cm.cfg",
    "/etc/apt/apt.conf.d/80-cm-retries",
    "/etc/systemd/journald.conf.d/50-cm.conf",
    "/etc/cm/seed.json",
    "/etc/systemd/system/cm-sshd-vsock.socket",
    "/etc/systemd/system/cm-sshd-vsock@.service",
    "/etc/systemd/system/cm-sshd-management.service",
    "/etc/systemd/system/cm-guest-bridge.service",
];
const META_DATA_LIMIT: u64 = 4 << 10;
const NETWORK_CONFIG_LIMIT: u64 = 16 << 10;

/// Which check a seed's cloud-init files did not pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Finding {
    /// user-data has a key Claude Manager never writes, or one twice.
    UserDataKeys,
    /// A `write_files` entry elsewhere, with other fields, or not root's 0644 file.
    WrittenFiles,
    /// `meta-data` is not the two fields Claude Manager writes.
    MetaData,
    /// `meta-data` names another account than the one cloud-init provisioned.
    InstanceId,
    /// `network-config` is not the one static link Claude Manager writes, or is missing.
    NetworkConfig,
    /// The seed has `vendor-data`.
    VendorData,
}

const FINDINGS: [Finding; 6] = [
    Finding::UserDataKeys,
    Finding::WrittenFiles,
    Finding::MetaData,
    Finding::InstanceId,
    Finding::NetworkConfig,
    Finding::VendorData,
];

static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

impl Finding {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::UserDataKeys => "user-data keys",
            Self::WrittenFiles => "user-data write_files",
            Self::MetaData => "meta-data",
            Self::InstanceId => "meta-data instance-id",
            Self::NetworkConfig => "network-config",
            Self::VendorData => "vendor-data",
        }
    }
}

/// Counts each finding once more.
pub(super) fn record(findings: &[Finding]) {
    for finding in findings {
        COUNTS[*finding as usize].fetch_add(1, Ordering::Relaxed);
    }
}

/// How often each check found a difference since this process started; only those that did.
pub fn counts() -> Vec<(&'static str, u64)> {
    FINDINGS
        .iter()
        .map(|finding| {
            (
                finding.name(),
                COUNTS[*finding as usize].load(Ordering::Relaxed),
            )
        })
        .filter(|(_, count)| *count > 0)
        .collect()
}

/// user-data's keys, as every version wrote them; none other, and each once.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct UserDataKeys<'a> {
    hostname: Option<IgnoredAny>,
    manage_etc_hosts: Option<IgnoredAny>,
    locale: Option<IgnoredAny>,
    timezone: Option<IgnoredAny>,
    users: Option<IgnoredAny>,
    disable_root: Option<IgnoredAny>,
    ssh_pwauth: Option<IgnoredAny>,
    ssh_deletekeys: Option<IgnoredAny>,
    ssh_genkeytypes: Option<IgnoredAny>,
    ssh_keys: Option<IgnoredAny>,
    bootcmd: IgnoredAny,
    #[serde(borrow)]
    write_files: &'a RawValue,
    runcmd: Option<IgnoredAny>,
    growpart: Option<IgnoredAny>,
    resize_rootfs: Option<IgnoredAny>,
    package_update: Option<IgnoredAny>,
    package_upgrade: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenFile<'a> {
    path: &'a str,
    #[allow(dead_code)]
    content: IgnoredAny,
    owner: &'a str,
    permissions: &'a str,
}

/// What in user-data's JSON is not as Claude Manager writes it.
pub(super) fn user_data_findings(json: &[u8]) -> Vec<Finding> {
    let Ok(keys) = serde_json::from_slice::<UserDataKeys<'_>>(json) else {
        return vec![Finding::UserDataKeys];
    };
    let written = serde_json::from_str::<Vec<WrittenFile<'_>>>(keys.write_files.get());
    if written.is_ok_and(|files| {
        files.iter().all(|file| {
            WRITTEN_PATHS.contains(&file.path)
                && file.owner == "root:root"
                && file.permissions == "0644"
        })
    }) {
        Vec::new()
    } else {
        vec![Finding::WrittenFiles]
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MetaData {
    #[serde(rename = "instance-id")]
    instance_id: String,
    #[serde(rename = "local-hostname")]
    local_hostname: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkConfig {
    network: Network,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Network {
    version: u8,
    ethernets: Ethernets,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ethernets {
    cm0: Link,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    #[serde(rename = "match")]
    matching: Match,
    addresses: Vec<String>,
    routes: Vec<Route>,
    nameservers: Nameservers,
    mtu: u32,
    dhcp4: bool,
    dhcp6: bool,
    #[serde(rename = "accept-ra")]
    accept_ra: bool,
    #[serde(rename = "link-local")]
    link_local: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Match {
    macaddress: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    to: String,
    via: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nameservers {
    addresses: Vec<String>,
}

/// What in `meta-data`, `network-config` and `vendor-data` is not as Claude Manager writes it.
/// `identity` is the account whose id `meta-data` must name (a copy keeps its source's); `None`
/// compares only the form. Refused only when the volume cannot be read or holds two root
/// entries one name apart in case (Linux finds either).
pub(super) fn findings(file: &mut File, identity: Option<Uuid>) -> Result<Vec<Finding>, VmError> {
    file.rewind()
        .map_err(VmError::io("rewinding Windows seed"))?;
    let volume = FileSystem::new(&mut *file, FsOptions::new()).map_err(|_| invalid())?;
    let root = volume.root_dir();
    let mut names = BTreeMap::new();
    for entry in root.iter() {
        let entry = entry.map_err(|_| invalid())?;
        if names.len() >= 4096
            || names
                .insert(entry.file_name().to_ascii_lowercase(), entry.is_file())
                .is_some()
        {
            return Err(invalid());
        }
    }
    let mut found = Vec::new();
    if ["vendor-data", "vendor-data2"]
        .iter()
        .any(|name| names.contains_key(*name))
    {
        found.push(Finding::VendorData);
    }
    let member = |name: &str, limit: u64| -> Option<Vec<u8>> {
        if names.get(name) != Some(&true) {
            return None;
        }
        let mut bytes = Vec::new();
        root.open_file(name)
            .and_then(|input| input.take(limit + 1).read_to_end(&mut bytes))
            .ok()?;
        (bytes.len() as u64 <= limit).then_some(bytes)
    };
    match member("meta-data", META_DATA_LIMIT)
        .and_then(|bytes| serde_json::from_slice::<MetaData>(&bytes).ok())
        .filter(|meta| host_name(&meta.local_hostname))
        .and_then(|meta| {
            let text = meta.instance_id.strip_prefix("cm-")?.to_owned();
            Uuid::parse_str(&text)
                .ok()
                .filter(|id| id.hyphenated().to_string() == text)
        }) {
        None => found.push(Finding::MetaData),
        Some(named) if identity.is_some_and(|identity| identity != named) => {
            found.push(Finding::InstanceId);
        }
        Some(_) => {}
    }
    if !member("network-config", NETWORK_CONFIG_LIMIT)
        .and_then(|bytes| serde_json::from_slice::<NetworkConfig>(&bytes).ok())
        .is_some_and(|network| network_is_ours(&network.network))
    {
        found.push(Finding::NetworkConfig);
    }
    Ok(found)
}

fn host_name(name: &str) -> bool {
    (1..=253).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-.".contains(&byte))
}

/// One static IPv4 link matched by its MAC, no DHCP, router advertisements or IPv6
/// (`network.rs`).
fn network_is_ours(network: &Network) -> bool {
    let link = &network.ethernets.cm0;
    let address = match link.addresses.as_slice() {
        [address] => address.split_once('/').is_some_and(|(address, prefix)| {
            address.parse::<Ipv4Addr>().is_ok()
                && prefix
                    .parse::<u8>()
                    .is_ok_and(|length| (1..=32).contains(&length) && length.to_string() == prefix)
        }),
        _ => false,
    };
    network.version == 2
        && MacAddress::parse(&link.matching.macaddress).is_some()
        && address
        && matches!(link.routes.as_slice(), [route] if route.to == "default" && route.via.parse::<Ipv4Addr>().is_ok())
        && matches!(link.nameservers.addresses.as_slice(), [dns] if dns.parse::<Ipv4Addr>().is_ok())
        && (1280..=9000).contains(&link.mtu)
        && !link.dhcp4
        && !link.dhcp6
        && !link.accept_ra
        && link.link_local.is_empty()
}
