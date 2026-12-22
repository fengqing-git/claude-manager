//! How the path of a location is spelled on Windows, judged without a system call so that it is
//! tested everywhere. The account service takes only paths like these (`cm-runtime-service`).

use std::path::PathBuf;

use super::DiskFolderRefusal;

/// The longest location in UTF-16 units: with an account's folder and its files, every path
/// stays under the 260 that programs without long paths stop at.
const MAX_LOCATION: usize = 150;

/// `chosen` as a plain path on a drive letter: `D:\` or `D:\Folder`.
pub(super) fn drive_path(chosen: &str) -> Result<String, DiskFolderRefusal> {
    let path = || PathBuf::from(chosen);
    let text = chosen.replace('/', "\\");
    let text = match text.strip_prefix(r"\\?\") {
        Some(rest)
            if rest
                .get(..4)
                .is_some_and(|server| server.eq_ignore_ascii_case(r"UNC\")) =>
        {
            return Err(DiskFolderRefusal::Network { path: path() });
        }
        Some(rest) => rest,
        None if text.starts_with(r"\\") && !text.starts_with(r"\\.\") => {
            return Err(DiskFolderRefusal::Network { path: path() });
        }
        None => text.as_str(),
    };
    let [letter, b':', b'\\', ..] = text.as_bytes() else {
        return Err(DiskFolderRefusal::NotLocalPath { path: path() });
    };
    if !letter.is_ascii_alphabetic() {
        return Err(DiskFolderRefusal::NotLocalPath { path: path() });
    }
    let drive = letter.to_ascii_uppercase() as char;
    let folders = &text[3..];
    let folders = folders.strip_suffix('\\').unwrap_or(folders);
    if !folders.is_empty() && !folders.split('\\').all(is_plain_name) {
        return Err(DiskFolderRefusal::UnusableName { path: path() });
    }
    Ok(format!(r"{drive}:\{folders}"))
}

/// A folder name that every Windows program takes for the same folder.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|unit| unit.is_control() || "<>:\"/|?*".contains(unit))
        && !is_device_name(name)
}

/// `CON`, `nul.txt` and the like, which mean a device in every folder.
fn is_device_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default();
    let base = base.trim_end().to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|port| {
        base.strip_prefix(port).is_some_and(|number| {
            matches!(
                number,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

pub(super) fn fits(location: &str) -> bool {
    location.encode_utf16().count() <= MAX_LOCATION
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(chosen: &str) -> &'static str {
        drive_path(chosen).unwrap_err().code()
    }

    #[test]
    fn plain_drive_paths_get_one_spelling() {
        for (chosen, path) in [
            (r"D:\", r"D:\"),
            ("d:/", r"D:\"),
            (r"D:\Linux", r"D:\Linux"),
            (r"d:\Apps/Linux\", r"D:\Apps\Linux"),
            (r"\\?\D:\Linux", r"D:\Linux"),
            (r"E:\資料\沙箱 1", r"E:\資料\沙箱 1"),
            (r"D:\.hidden\console", r"D:\.hidden\console"),
        ] {
            assert_eq!(drive_path(chosen).unwrap(), path, "{chosen}");
        }
    }

    #[test]
    fn paths_that_are_not_on_a_drive_letter_are_refused() {
        for chosen in [
            "",
            "Linux",
            r"D:",
            r"D:Linux",
            r"\Linux",
            r"1:\Linux",
            r"\\.\D:\Linux",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Linux",
            r"\\?\GLOBALROOT\Device\HarddiskVolume3\Linux",
        ] {
            assert_eq!(reason(chosen), "not_local_path", "{chosen}");
        }
        for chosen in [
            r"\\server\share\Linux",
            "//server/share",
            r"\\?\UNC\server\share",
            r"\\?\unc\server\share",
        ] {
            assert_eq!(reason(chosen), "network", "{chosen}");
        }
    }

    #[test]
    fn names_that_mean_something_else_to_windows_are_refused() {
        for chosen in [
            r"D:\Apps\..\Linux",
            r"D:\.\Linux",
            r"D:\Apps\\Linux",
            r"D:\Apps\\",
            r"D:\Apps.\Linux",
            r"D:\Apps ",
            r"D:\Apps:stream",
            r"D:\A?ps",
            r"D:\A|ps",
            "D:\\A\0pps",
            "D:\\line\nbreak",
            r"D:\CON",
            r"D:\Apps\nul.txt",
            r"D:\NUL .txt",
            r"D:\COM1",
            r"D:\LPT9.log",
            r"D:\COM¹",
        ] {
            assert_eq!(reason(chosen), "unusable_name", "{chosen:?}");
        }
    }

    #[test]
    fn a_locations_length_counts_utf16_units() {
        let longest = format!(r"D:\{}", "a".repeat(147));
        assert!(fits(&longest));
        assert!(!fits(&format!("{longest}a")));
        assert!(!fits(&format!(r"D:\{}", "🗂".repeat(74))));
        // An account's folder being moved and the longest name in it still fit.
        let deepest = format!(
            r"{longest}\.moving-{}\{}",
            "0".repeat(36),
            ".cm-smbios-XXXXXX.bin"
        );
        assert!(deepest.len() < 260);
    }
}
