//! The Debian packages this build ships, as pinned by `scripts/linux-packages` (one lock per
//! guest architecture, compiled in so a copy on disk can never widen what is trusted).

use serde::Deserialize;

use super::PackagesError;

#[cfg(target_arch = "aarch64")]
const COMPILED: &str = include_str!("../../../../scripts/linux-packages/arm64.json");
#[cfg(target_arch = "aarch64")]
const GUEST_ARCH: &str = "arm64";
#[cfg(not(target_arch = "aarch64"))]
const COMPILED: &str = include_str!("../../../../scripts/linux-packages/amd64.json");
#[cfg(not(target_arch = "aarch64"))]
const GUEST_ARCH: &str = "amd64";

const MAX_PACKAGES: usize = 64;
const MAX_PACKAGE_BYTES: u64 = 64 << 20;
const MAX_TOTAL_BYTES: u64 = 96 << 20;
const MAX_NAME_LEN: usize = 100;
const MAX_FILE_LEN: usize = 160;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Lock {
    version: u32,
    arch: String,
    /// What setup needs; the rest of `packages` is what the base image lacks for them.
    pub(crate) requested: Vec<String>,
    pub(crate) packages: Vec<Pin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Pin {
    pub(crate) package: String,
    pub(crate) version: String,
    pub(crate) architecture: String,
    /// The pool's file name: `<package>_<version without epoch>_<architecture>.deb`.
    pub(crate) file: String,
    pub(crate) size: u64,
    #[serde(deserialize_with = "sha256")]
    pub(crate) sha256: [u8; 32],
}

impl Pin {
    /// The name apt expects in its archives folder; the epoch's colon is `%3a`.
    pub(crate) fn archive_name(&self) -> String {
        format!(
            "{}_{}_{}.deb",
            self.package,
            self.version.replace(':', "%3a"),
            self.architecture
        )
    }
}

impl Lock {
    /// The lock compiled into this build, for this machine's guest architecture.
    pub(crate) fn compiled() -> Result<Self, PackagesError> {
        Self::parse(COMPILED, GUEST_ARCH)
    }

    pub(crate) fn parse(text: &str, arch: &str) -> Result<Self, PackagesError> {
        let lock: Self = serde_json::from_str(text).map_err(PackagesError::LockFormat)?;
        lock.validate(arch)?;
        Ok(lock)
    }

    /// Everything that ends up in a root shell script is checked here.
    fn validate(&self, arch: &str) -> Result<(), PackagesError> {
        let invalid = |what: String| Err(PackagesError::Lock(what));
        if self.version != 1 || self.arch != arch {
            return invalid(format!("lock for {} (version {})", self.arch, self.version));
        }
        if self.packages.is_empty() || self.packages.len() > MAX_PACKAGES {
            return invalid(format!("{} packages", self.packages.len()));
        }
        if self.requested.is_empty() || !self.requested.iter().all(|name| is_package_name(name)) {
            return invalid("requested package names".into());
        }
        let mut total = 0_u64;
        let mut files = std::collections::BTreeSet::new();
        for pin in &self.packages {
            let expected = format!(
                "{}_{}_{}.deb",
                pin.package,
                pin.version
                    .split_once(':')
                    .map_or(&*pin.version, |(_, rest)| rest),
                pin.architecture
            );
            if !is_package_name(&pin.package)
                || !is_version(&pin.version)
                || !(pin.architecture == arch || pin.architecture == "all")
                || pin.file != expected
                || pin.file.len() > MAX_FILE_LEN
                || !(1..=MAX_PACKAGE_BYTES).contains(&pin.size)
                || !files.insert(pin.file.clone())
            {
                return invalid(format!("pinned package {:?}", pin.file));
            }
            total += pin.size;
        }
        if total > MAX_TOTAL_BYTES {
            return invalid(format!("{total} bytes of packages"));
        }
        Ok(())
    }
}

/// Debian policy 5.6.1, bounded.
fn is_package_name(name: &str) -> bool {
    name.len() >= 2
        && name.len() <= MAX_NAME_LEN
        && name.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"+-.".contains(&byte)
        })
}

/// Debian policy 5.6.12: `[epoch:]upstream[-revision]`, bounded.
fn is_version(version: &str) -> bool {
    let rest = match version.split_once(':') {
        Some((epoch, rest)) if !epoch.is_empty() && epoch.bytes().all(|b| b.is_ascii_digit()) => {
            rest
        }
        Some(_) => return false,
        None => version,
    };
    !rest.is_empty()
        && version.len() <= MAX_NAME_LEN
        && rest.starts_with(|first: char| first.is_ascii_digit())
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+~-".contains(&byte))
}

fn sha256<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<[u8; 32], D::Error> {
    let text = String::deserialize(deserializer)?;
    let mut digest = [0_u8; 32];
    if text.len() != 64
        || !text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(serde::de::Error::custom("expected a lowercase SHA-256"));
    }
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
            .map_err(serde::de::Error::custom)?;
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARM64: &str = include_str!("../../../../scripts/linux-packages/arm64.json");
    const AMD64: &str = include_str!("../../../../scripts/linux-packages/amd64.json");

    #[test]
    fn both_locks_in_the_repository_are_valid_and_complete() {
        for (text, arch) in [(ARM64, "arm64"), (AMD64, "amd64")] {
            let lock = Lock::parse(text, arch).unwrap();
            assert_eq!(lock.requested, ["git", "ncurses-term"]);
            for name in &lock.requested {
                assert!(
                    lock.packages.iter().any(|pin| &pin.package == name),
                    "{arch}: {name}"
                );
            }
        }
        assert!(Lock::compiled().is_ok());
    }

    #[test]
    fn archive_names_encode_the_epoch() {
        let lock = Lock::parse(ARM64, "arm64").unwrap();
        let git = lock
            .packages
            .iter()
            .find(|pin| pin.package == "git")
            .unwrap();
        assert!(git.version.starts_with("1:"));
        assert!(git.file.starts_with("git_2."));
        assert!(git.archive_name().starts_with("git_1%3a2."));
    }

    #[test]
    fn rejects_locks_that_could_smuggle_shell_or_paths() {
        let lock: serde_json::Value = serde_json::from_str(ARM64).unwrap();
        let broken = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut copy = lock.clone();
            edit(&mut copy);
            Lock::parse(&copy.to_string(), "arm64")
        };
        assert!(broken(&|lock| lock["packages"][0]["file"] = "../git.deb".into()).is_err());
        assert!(broken(&|lock| lock["packages"][0]["package"] = "git;reboot".into()).is_err());
        assert!(broken(&|lock| lock["packages"][0]["version"] = "1:2'$(id)".into()).is_err());
        assert!(broken(&|lock| lock["packages"][0]["architecture"] = "amd64".into()).is_err());
        assert!(broken(&|lock| lock["packages"][0]["sha256"] = "AB".repeat(32).into()).is_err());
        assert!(broken(&|lock| lock["packages"][0]["size"] = 0.into()).is_err());
        assert!(broken(&|lock| lock["requested"][0] = "Git".into()).is_err());
        assert!(broken(&|lock| lock["arch"] = "amd64".into()).is_err());
        assert!(Lock::parse(ARM64, "amd64").is_err());
    }
}
