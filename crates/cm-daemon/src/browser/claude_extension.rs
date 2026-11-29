//! Whether the Claude extension is installed in an account's browser, read from its profile on
//! disk the way Claude Code looks for it in other browsers: an `Extensions/<id>/` folder in
//! `Default` or a `Profile N` folder. The folder counts only when a version inside it has its
//! `manifest.json`, so what an uninstall leaves behind does not. A disabled extension still
//! counts as installed. Nothing here follows a symbolic link.

use std::fs;
use std::path::Path;

/// The Claude extension in the Chrome Web Store.
pub(crate) const EXTENSION_ID: &str = "fcoeoabgfenejglbffodgkkbkcdhcgfn";
/// Entries looked at in one folder; a real profile has a handful.
const MAX_ENTRIES: usize = 256;

pub(crate) fn is_installed(profile: &Path) -> bool {
    entries(profile)
        .into_iter()
        .filter(|name| name == "Default" || name.starts_with("Profile "))
        .any(|name| {
            let folder = profile.join(name).join("Extensions").join(EXTENSION_ID);
            entries(&folder)
                .into_iter()
                .any(|version| is_file(&folder.join(version).join("manifest.json")))
        })
}

/// The names of the real folders directly inside `folder`; none when it is not one.
fn entries(folder: &Path) -> Vec<String> {
    if !fs::symlink_metadata(folder).is_ok_and(|metadata| metadata.is_dir()) {
        return Vec::new();
    }
    let Ok(listing) = fs::read_dir(folder) else {
        return Vec::new();
    };
    listing
        .take(MAX_ENTRIES)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(profile: &Path, folder: &str) {
        let version = profile
            .join(folder)
            .join("Extensions")
            .join(EXTENSION_ID)
            .join("1.0.66_0");
        fs::create_dir_all(&version).unwrap();
        fs::write(version.join("manifest.json"), "{}").unwrap();
    }

    #[test]
    fn a_fresh_or_missing_profile_has_no_extension() {
        let root = tempfile::tempdir().unwrap();
        assert!(!is_installed(&root.path().join("browser")));
        fs::create_dir_all(root.path().join("browser/Default/Extensions")).unwrap();
        assert!(!is_installed(&root.path().join("browser")));
    }

    #[test]
    fn an_installed_version_counts_in_any_profile_folder() {
        for folder in ["Default", "Profile 2"] {
            let root = tempfile::tempdir().unwrap();
            install(root.path(), folder);
            assert!(is_installed(root.path()), "{folder}");
        }
    }

    #[test]
    fn leftovers_other_extensions_and_other_folders_do_not_count() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path();
        // An uninstall that left the id's folder without a version.
        fs::create_dir_all(profile.join("Default/Extensions").join(EXTENSION_ID)).unwrap();
        // A version folder without its manifest.
        fs::create_dir_all(
            profile
                .join("Default/Extensions")
                .join(EXTENSION_ID)
                .join("2.0_0"),
        )
        .unwrap();
        // Another extension, and Claude's in a folder Chromium does not use for profiles.
        let other = profile.join("Default/Extensions/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/1_0");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("manifest.json"), "{}").unwrap();
        install(profile, "System Profile");
        assert!(!is_installed(profile));
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_not_followed() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = root.path().join("elsewhere");
        install(&elsewhere, "Default");
        let profile = root.path().join("browser");
        fs::create_dir_all(&profile).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("Default"), profile.join("Default")).unwrap();
        assert!(!is_installed(&profile));
        let linked = root.path().join("linked");
        std::os::unix::fs::symlink(&elsewhere, &linked).unwrap();
        assert!(!is_installed(&linked));
    }
}
