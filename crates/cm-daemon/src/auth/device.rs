//! This computer as the account server knows it: a random id kept in the data folder, its
//! name, its system, and the app's version.

use std::io;
use std::path::Path;

use uuid::Uuid;

use super::files;
use super::wire::Device;

const MAX_NAME: usize = 128;

/// The id kept in `path`, made the first time. A damaged file is replaced by a new id.
pub(crate) fn load_or_create_id(path: &Path) -> io::Result<Uuid> {
    match files::read(path, 64) {
        Ok(Some(bytes)) => {
            if let Some(id) = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| Uuid::parse_str(text.trim()).ok())
                .filter(|id| !id.is_nil())
            {
                return Ok(id);
            }
            tracing::warn!("the device id was unreadable; making a new one");
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "could not read the device id; making a new one"),
    }
    let id = Uuid::new_v4();
    files::write(path, format!("{id}\n").as_bytes())?;
    Ok(id)
}

pub(crate) fn describe(id: Uuid) -> Device {
    Device {
        id: id.to_string(),
        name: computer_name(),
        os: platform().to_owned(),
        app_version: cm_proto::VERSION.to_owned(),
    }
}

/// `X-CM-Platform`.
pub(crate) const fn platform() -> &'static str {
    if cfg!(windows) { "windows" } else { "macos" }
}

/// The manifest's name for this build's platform.
pub(crate) const fn manifest_platform() -> &'static str {
    if cfg!(windows) {
        "windows-x64"
    } else {
        "macos-arm64"
    }
}

fn computer_name() -> String {
    #[cfg(unix)]
    let name = nix::unistd::gethostname()
        .ok()
        .and_then(|name| name.into_string().ok());
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    clean_name(name.as_deref().unwrap_or_default())
}

/// One printable line of at most 128 characters; never empty.
fn clean_name(name: &str) -> String {
    let name: String = name
        .trim()
        .trim_end_matches(".local")
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_NAME)
        .collect();
    if name.trim().is_empty() {
        "Computer".to_owned()
    } else {
        name.trim().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_same_id_and_replaces_a_damaged_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth/device-id");
        let first = load_or_create_id(&path).unwrap();
        assert_eq!(load_or_create_id(&path).unwrap(), first);
        std::fs::write(&path, b"not an id").unwrap();
        let replaced = load_or_create_id(&path).unwrap();
        assert_ne!(replaced, first);
        assert_eq!(load_or_create_id(&path).unwrap(), replaced);
    }

    #[test]
    fn names_are_one_clean_line() {
        assert_eq!(clean_name("  zoe-mac.local "), "zoe-mac");
        assert_eq!(clean_name("a\nb\tc"), "abc");
        assert_eq!(clean_name("\u{7}"), "Computer");
        assert_eq!(clean_name(&"x".repeat(300)).chars().count(), MAX_NAME);
        let device = describe(Uuid::new_v4());
        assert!(!device.name.is_empty());
        assert_eq!(device.app_version, cm_proto::VERSION);
    }
}
