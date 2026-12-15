//! The names a package may use, checked before anything on disk is named after them: file paths
//! inside a package, plugin ids and slugs. Every path is plain ASCII that unpacks the same on
//! every system, so no name can reach outside its folder or land on another file.

/// Longest path in a package, in bytes.
const MAX_PATH_BYTES: usize = 200;
/// Longest single name in a path, in bytes.
const MAX_SEGMENT_BYTES: usize = 64;
const DEVICE_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Whether `path` is a relative path a package may hold: segments of `A-Z a-z 0-9 _ - .` that
/// start with a letter, digit or `_`, never end with `.`, and are no Windows device name.
pub(crate) fn is_package_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_PATH_BYTES && path.split('/').all(is_segment)
}

fn is_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let (Some(first), Some(last)) = (bytes.first(), bytes.last()) else {
        return false;
    };
    bytes.len() <= MAX_SEGMENT_BYTES
        && (first.is_ascii_alphanumeric() || *first == b'_')
        && *last != b'.'
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        && !is_device_name(segment)
}

/// `CON`, `NUL`, `COM1`, `LPT9` and the like, with or without an extension, in any case.
fn is_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if DEVICE_NAMES.contains(&stem.as_str()) {
        return true;
    }
    let numbered = stem
        .strip_prefix("com")
        .or_else(|| stem.strip_prefix("lpt"));
    numbered.is_some_and(|number| matches!(number.as_bytes(), [b'1'..=b'9']))
}

/// Whether `id` is a plugin id as the store writes it: a UUID in lowercase hex with hyphens.
pub(crate) fn is_plugin_id(id: &str) -> bool {
    uuid::Uuid::try_parse(id).is_ok_and(|parsed| parsed.hyphenated().to_string() == id)
}

/// Whether `slug` is a plugin's slug: 3–40 lowercase letters and digits in groups joined by
/// single hyphens.
pub(crate) fn is_slug(slug: &str) -> bool {
    (3..=40).contains(&slug.len())
        && slug.split('-').all(|group| {
            !group.is_empty()
                && group
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// What a plugin loaded from a folder with the slug `slug` runs as: a form the store never
/// gives a plugin, so it never meets a store plugin's.
pub(crate) fn folder_slug(slug: &str) -> String {
    format!("{}{slug}", cm_proto::DEV_SLUG_PREFIX)
}

/// The slug of the plugin `slug` runs as, when `slug` is that of a plugin loaded from a folder.
pub(crate) fn from_folder_slug(slug: &str) -> Option<&str> {
    slug.strip_prefix(cm_proto::DEV_SLUG_PREFIX)
        .filter(|slug| is_slug(slug))
}

/// Whether `hash` is a SHA-256 as the store writes it: 64 lowercase hex digits.
pub(crate) fn is_sha256(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_paths_packages_hold() {
        for path in [
            "cm-plugin.json",
            "plugin.wasm",
            "bin/aarch64-apple-darwin/helper",
            "bin/x86_64-pc-windows-msvc/helper.exe",
            "ui/index.html",
            "assets/icon.png",
            "account/skills/forecast/SKILL.md",
            "docs/zh-TW.md",
            "_hidden-ish/a_b-c.d",
        ] {
            assert!(is_package_path(path), "{path}");
        }
    }

    #[test]
    fn refuses_paths_that_could_reach_elsewhere_or_unpack_differently() {
        let long_segment = "a".repeat(65);
        let long_path = format!("{}/b", "a/".repeat(100));
        for path in [
            "",
            "/etc/passwd",
            "../escape",
            "ui/../../escape",
            "./a",
            "a//b",
            "a/",
            ".hidden",
            "ui/.cm-package.json",
            "trailing.",
            "-dash",
            "back\\slash",
            "space name",
            "tab\tname",
            "ünïcode",
            "C:/windows",
            "con",
            "ui/NUL.txt",
            "assets/com1.png",
            "Lpt9",
            long_segment.as_str(),
            long_path.as_str(),
        ] {
            assert!(!is_package_path(path), "{path:?}");
        }
        assert!(is_package_path("com10"), "only COM1 to COM9 are devices");
        assert!(is_package_path("console.log"), "only the whole stem counts");
    }

    #[test]
    fn plugin_ids_are_canonical_uuids() {
        assert!(is_plugin_id("5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10"));
        assert!(!is_plugin_id("5F0C8A52-7C1E-4B0E-9A56-2D4C1F7B9E10"));
        assert!(!is_plugin_id("5f0c8a527c1e4b0e9a562d4c1f7b9e10"));
        assert!(!is_plugin_id("../5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10"));
        assert!(!is_plugin_id(""));
    }

    #[test]
    fn slugs_are_lowercase_groups() {
        assert!(is_slug("weather-helper"));
        assert!(is_slug("abc"));
        assert!(!is_slug("ab"));
        assert!(!is_slug("Weather"));
        assert!(!is_slug("a--b"));
        assert!(!is_slug("-ab"));
        assert!(!is_slug("ab-"));
        assert!(!is_slug("a/b"));
        assert!(!is_slug(&"a".repeat(41)));
    }

    #[test]
    fn plugins_loaded_from_folders_run_under_slugs_the_store_never_gives() {
        assert_eq!(folder_slug("weather-helper"), "dev--weather-helper");
        assert!(!is_slug(&folder_slug("weather-helper")));
        assert_eq!(
            from_folder_slug("dev--weather-helper"),
            Some("weather-helper")
        );
        assert_eq!(from_folder_slug("weather-helper"), None);
        assert_eq!(from_folder_slug("dev--"), None);
        assert_eq!(from_folder_slug("dev---weather"), None);
        assert_eq!(from_folder_slug("dev--dev--weather"), None);
    }

    #[test]
    fn hashes_are_lowercase_hex() {
        assert!(is_sha256(&"0a".repeat(32)));
        assert!(!is_sha256(&"0A".repeat(32)));
        assert!(!is_sha256(&"0a".repeat(31)));
        assert!(!is_sha256(&"zz".repeat(32)));
    }
}
