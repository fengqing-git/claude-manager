use std::io;
use std::path::Path;

pub(super) fn directory_name(path: &Path) -> io::Result<Vec<u16>> {
    let ordinary = super::security::wide(path.as_os_str())?;
    let text = &ordinary[..ordinary.len() - 1];
    if text.len() < 248
        || text.len() < 3
        || !matches!(text[0], 65..=90 | 97..=122)
        || text[1..3] != [58, 92]
        || !text[3..].split(|unit| *unit == 92).all(plain_component)
    {
        return Ok(ordinary);
    }
    if text.len() > 32763 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Windows extended name exceeds 32767 UTF-16 units",
        ));
    }
    // Preserve Win32 alias rules by extending only plain, absolute local-drive names.
    let mut extended = vec![92, 92, 63, 92];
    extended.extend(ordinary);
    Ok(extended)
}

fn plain_component(name: &[u16]) -> bool {
    if name.is_empty()
        || name.len() > 255
        || matches!(name.last(), Some(32 | 46))
        || name
            .iter()
            .any(|unit| matches!(unit, 0..=31 | 34 | 42 | 47 | 58 | 60 | 62 | 63 | 124))
    {
        return false;
    }
    let base = &name[..name
        .iter()
        .position(|unit| *unit == 46)
        .unwrap_or(name.len())];
    let mut base = String::from_utf16_lossy(base);
    base.truncate(base.trim_end_matches(' ').len());
    base.make_ascii_uppercase();
    !matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) && !["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix).is_some_and(|tail| {
            matches!(
                tail,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spelling(path: &str) -> Vec<u16> {
        directory_name(Path::new(path)).unwrap()
    }

    #[test]
    fn extends_only_long_plain_local_drive_spelling() {
        let long = format!(r"C:\{}\{}", "a".repeat(130), "b".repeat(130));
        assert_eq!(
            spelling(&long),
            super::super::security::wide(std::ffi::OsStr::new(&format!(r"\\?\{long}"))).unwrap()
        );
        for path in [
            r"C:\short",
            r"\\?\C:\already",
            r"\\server\share",
            r"C:relative",
        ] {
            assert_eq!(
                spelling(path),
                super::super::security::wide(std::ffi::OsStr::new(path)).unwrap()
            );
        }
        let unicode_short = format!(r"C:\{}", "你".repeat(100));
        assert_eq!(
            spelling(&unicode_short),
            super::super::security::wide(std::ffi::OsStr::new(&unicode_short)).unwrap()
        );
        let unicode_long = format!(r"C:\{}\{}", "😀".repeat(100), "a".repeat(60));
        assert_eq!(spelling(&unicode_long)[..4], [92, 92, 63, 92]);
    }

    #[test]
    fn leaves_legacy_alias_device_ads_and_dot_spelling_unchanged() {
        for component in [
            ".",
            "..",
            "",
            "tail.",
            "tail ",
            "CON",
            "nul.txt",
            "CoM1.log",
            "LPT9",
            "COM¹.txt",
            "NUL .txt",
            "CONIN$",
            "a:stream",
            "a/b",
            "wild*",
        ] {
            let path = format!(r"C:\{}\{component}\{}", "a".repeat(130), "b".repeat(130));
            assert_eq!(
                spelling(&path),
                super::super::security::wide(std::ffi::OsStr::new(&path)).unwrap(),
                "{component}"
            );
        }
        assert!(directory_name(Path::new(&format!(r"C:\{}", "a".repeat(32764)))).is_ok());
        let boundary = format!(
            r"C:\{}",
            std::iter::repeat_n("a".repeat(250), 131)
                .collect::<Vec<_>>()
                .join("\\")
        );
        assert!(directory_name(Path::new(&boundary)).is_err());
    }
}
