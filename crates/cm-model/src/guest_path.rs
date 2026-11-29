//! Deterministic host paths inside Linux. Windows drive syntax is not a Linux cwd.

use std::path::{Path, PathBuf};

/// [`guest_path`] as a `PathBuf`, for building Linux paths on Windows.
#[cfg(windows)]
pub fn from_host(path: &Path) -> Option<PathBuf> {
    windows_path(path.to_str()?).map(PathBuf::from)
}

/// Where a host folder appears inside Linux: the same path on the Mac; on Windows,
/// `<drive>:\…` under `/mnt/cm-host/<drive>/…`. `None` for paths Linux cannot see that way.
pub fn guest_path(host: &Path) -> Option<String> {
    #[cfg(windows)]
    return windows_path(host.to_str()?);
    #[cfg(not(windows))]
    return host
        .to_str()
        .filter(|path| is_plain_absolute(path))
        .map(str::to_owned);
}

/// The host path a Linux path stands for, the reverse of [`guest_path`]. Paths with `.`,
/// `..`, empty components or control characters are refused, so the answer never depends on
/// how Linux would resolve them.
pub fn host_path(guest: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    return windows_host_path(guest).map(PathBuf::from);
    #[cfg(not(windows))]
    return is_plain_absolute(guest).then(|| PathBuf::from(guest));
}

fn is_plain_absolute(path: &str) -> bool {
    path == "/"
        || path.strip_prefix('/').is_some_and(|rest| {
            rest.split('/').all(|component| {
                !component.is_empty()
                    && component != "."
                    && component != ".."
                    && !component.chars().any(char::is_control)
            })
        })
}

#[cfg(any(windows, test))]
fn windows_path(value: &str) -> Option<String> {
    let value = value.strip_prefix(r"\\?\").unwrap_or(value);
    let bytes = value.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return None;
    }
    let mut result = format!("/mnt/cm-host/{}", (bytes[0] as char).to_ascii_lowercase());
    // The drive's root itself.
    if value.len() == 3 {
        return Some(result);
    }
    for component in value[3..].split('\\') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component
                .chars()
                .any(|character| character.is_control() || character == ':' || character == '/')
        {
            return None;
        }
        result.push('/');
        result.push_str(component);
    }
    Some(result)
}

/// The Windows path a Linux path under `/mnt/cm-host/<drive>/` stands for, on any platform
/// ([`host_path`] on Windows), for reading paths that Linux wrote into shared files.
pub fn windows_host_path(guest: &str) -> Option<String> {
    let rest = guest.strip_prefix("/mnt/cm-host/")?;
    // `/mnt/cm-host/c` alone is the drive's root.
    let (drive, rest) = rest
        .split_once('/')
        .map_or((rest, None), |(drive, rest)| (drive, Some(rest)));
    let [drive] = drive.as_bytes() else {
        return None;
    };
    if !drive.is_ascii_lowercase() {
        return None;
    }
    let rest = match rest {
        None => "",
        Some(rest)
            if !rest.is_empty()
                && is_plain_absolute(&format!("/{rest}"))
                && !rest.contains(['\\', ':']) =>
        {
            rest
        }
        Some(_) => return None,
    };
    Some(format!(
        "{}:\\{}",
        drive.to_ascii_uppercase() as char,
        rest.replace('/', "\\")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_local_drive_paths_without_collisions() {
        assert_eq!(
            windows_path(r"C:\Users\Alice\my project"),
            Some("/mnt/cm-host/c/Users/Alice/my project".into())
        );
        assert_eq!(
            windows_path(r"\\?\D:\work\中文"),
            Some("/mnt/cm-host/d/work/中文".into())
        );
        assert_eq!(windows_path(r"C:\"), Some("/mnt/cm-host/c".into()));
        assert_eq!(windows_path(r"\\?\D:\"), Some("/mnt/cm-host/d".into()));
        assert_eq!(
            windows_path(r"D:\test1"),
            Some("/mnt/cm-host/d/test1".into())
        );
        for path in [
            r"\\server\share",
            r"C:\a\",
            r"C:work",
            r"C:\a\..\private",
            "C:\\a\nb",
            r"C:\a:stream",
        ] {
            assert_eq!(windows_path(path), None, "{path}");
        }
    }

    #[test]
    fn maps_linux_paths_back_to_windows_drives() {
        assert_eq!(
            windows_host_path("/mnt/cm-host/c/Users/Alice/my project"),
            Some(r"C:\Users\Alice\my project".into())
        );
        assert_eq!(
            windows_host_path("/mnt/cm-host/c/Windows/System32"),
            Some(r"C:\Windows\System32".into())
        );
        let original = r"D:\work\中文";
        assert_eq!(
            windows_host_path(&windows_path(original).unwrap()).as_deref(),
            Some(original)
        );
        assert_eq!(windows_host_path("/mnt/cm-host/c").as_deref(), Some("C:\\"));
        assert_eq!(windows_host_path("/mnt/cm-host/d").as_deref(), Some("D:\\"));
        for path in [
            "/mnt/cm-host/",
            "/mnt/cm-host",
            "/mnt/cm-host/c/",
            "/mnt/cm-host/cd/x",
            "/mnt/cm-host/C/x",
            "/mnt/cm-host/c/a/../b",
            "/mnt/cm-host/c/a/./b",
            "/mnt/cm-host/c/a//b",
            "/mnt/cm-host/c/a/",
            "/mnt/cm-host/c/a\u{1b}b",
            "/mnt/cm-host//a",
            "/mnt/cm-host/1/a",
            "/mnt/cm-host/é/a",
            "/mnt/cm-host/c/a\\b",
            "/mnt/cm-host/c/a:b",
            "/home/alice",
            "relative",
        ] {
            assert_eq!(windows_host_path(path), None, "{path}");
        }
    }

    #[test]
    fn plain_absolute_paths_have_no_tricks() {
        for path in ["/", "/Users/me/my project", "/a/中文"] {
            assert!(is_plain_absolute(path), "{path}");
        }
        for path in [
            "", "relative", "/a/../b", "/a/./b", "/a//b", "/a/", "/a\nb", "/a\0b",
        ] {
            assert!(!is_plain_absolute(path), "{path:?}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn mac_paths_are_the_same_inside_linux() {
        assert_eq!(
            guest_path(Path::new("/Users/me/x")).as_deref(),
            Some("/Users/me/x")
        );
        assert_eq!(host_path("/Users/me/x"), Some(PathBuf::from("/Users/me/x")));
        assert_eq!(host_path("/Users/me/../x"), None);
    }
}
