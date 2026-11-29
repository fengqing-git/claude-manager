use std::path::{Component, Path};

pub(super) fn safe(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 4096
        && !value.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        && !value.chars().any(char::is_control)
        && value.split('/').count() <= 128
        && value.split('/').all(|part| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && !part.ends_with(['.', ' '])
                && (!cfg!(windows) || windows_component(part))
        })
        && Path::new(value)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        && (value == "browser" || value.starts_with("browser/"))
}

fn windows_component(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
    part.encode_utf16().count() <= 255
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
        )
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
}

pub(super) fn excluded(value: &str) -> bool {
    let Some(relative) = value.strip_prefix("browser/") else {
        return false;
    };
    if matches!(
        relative,
        "tmp"
            | "SingletonLock"
            | "SingletonCookie"
            | "SingletonSocket"
            | "DevToolsActivePort"
            | "RunningChromeVersion"
    ) {
        return true;
    }
    let Some((profile, remainder)) = relative.split_once('/') else {
        return false;
    };
    (profile == "Default"
        || profile.strip_prefix("Profile ").is_some_and(|suffix| {
            !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
        }))
        && matches!(
            remainder,
            "Cache" | "Code Cache" | "GPUCache" | "DawnGraphiteCache" | "DawnWebGPUCache"
        )
}

pub(in crate::account_archive) fn persistent(value: &str) -> bool {
    safe(value)
        && !excluded(value)
        && !value
            .match_indices('/')
            .any(|(index, _)| excluded(&value[..index]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_components_reject_device_aliases_and_utf16_overflow() {
        for name in ["con", "NUL.txt", "CoM1.db", "lpt².log", "CONOUT$", "CLOCK$"] {
            assert!(!windows_component(name), "{name}");
        }
        assert!(!windows_component(&"𠮷".repeat(128)));
        assert!(windows_component("登入資料.ldb"));
        assert!(windows_component("COM10"));
        assert!(windows_component(&"𠮷".repeat(127)));
    }

    #[test]
    fn unicode_persistent_state_is_retained_and_only_known_volatile_roots_are_excluded() {
        for path in [
            "browser/Default/Sessions/Session_1",
            "browser/Default/Session Storage/資料.log",
            "browser/Default/Local Storage/leveldb/登入.ldb",
            "browser/Default/IndexedDB/網站.indexeddb.leveldb/0001.ldb",
            "browser/Default/Service Worker/CacheStorage/離線內容",
            "browser/Default/Extensions/插件/assets/Cache",
            "browser/Local State",
            "browser/CM Profile Key",
            "browser/Default/Network/Cookies",
            "browser/Default/Extension State/LOCK",
            "browser/.cm-portable-profile",
        ] {
            assert!(persistent(path), "{path}");
        }
        for path in [
            "browser/tmp/upload.png",
            "browser/SingletonLock",
            "browser/RunningChromeVersion",
            "browser/Default/Cache/data",
            "browser/Profile 2/Code Cache/js/0",
            "browser/Default/GPUCache/index",
        ] {
            assert!(!persistent(path), "{path}");
        }
        assert!(persistent("browser/Default/RunningChromeVersion"));
    }

    #[test]
    fn unicode_does_not_enable_path_traversal_or_separator_aliases() {
        for path in [
            "/browser/Default",
            "browser/../secret",
            "browser/./Default",
            "browser//Default",
            "browser/Default\\Cookies",
            "browser/Default/colon:name",
            "browser/Default/line\nname",
            "browser/Default/trailing ",
            "browser/Default/trailing.",
            "browserish/Default",
        ] {
            assert!(!safe(path), "{path}");
        }
    }
}
