//! What a manifest may name: relative paths of plain components, and links that stay inside
//! the bundle. Paths use `/` on every platform.

const MAX_PATH: usize = 1024;
const MAX_COMPONENT: usize = 255;

/// `path`, relative to the bundle: one or more plain components.
pub(crate) fn check_path(path: &str) -> Result<(), &'static str> {
    if path.is_empty() || path.len() > MAX_PATH {
        return Err("is empty or too long");
    }
    if path.starts_with('/') {
        return Err("is absolute");
    }
    path.split('/').try_for_each(check_component)
}

/// The parent of `path`, `None` for a path at the top of the bundle.
pub(crate) fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

/// A link at `link` to `target` resolves inside the bundle: `..` only at the start, no more of
/// them than `link` is deep, and plain components after. Since a link's parents are real
/// folders (never links) and every other link obeys the same rule, no chain of links leaves the
/// bundle either.
pub(crate) fn check_target(link: &str, target: &str) -> Result<(), &'static str> {
    if target.is_empty() || target.len() > MAX_PATH {
        return Err("is empty or too long");
    }
    if target.starts_with('/') {
        return Err("is absolute");
    }
    let depth = link.matches('/').count();
    let mut ups = 0;
    let mut names = 0;
    for component in target.split('/') {
        if component == ".." {
            if names > 0 {
                return Err("goes up after going down");
            }
            ups += 1;
        } else {
            check_component(component)?;
            names += 1;
        }
    }
    if ups > depth {
        return Err("leaves the bundle");
    }
    Ok(())
}

/// A path Windows reads as the same file everywhere: what `check_path` allows, without names
/// Windows changes or keeps for devices. The rules of the signed Windows inventory
/// (`scripts/windows/package.py`'s `safe_relative`).
pub(crate) fn check_windows_path(path: &str) -> Result<(), &'static str> {
    check_path(path)?;
    if path.split('/').count() > 64 {
        return Err("is too deep");
    }
    path.split('/').try_for_each(|component| {
        if !component.is_ascii() || component.contains(['<', '>', '"', '|', '?', '*']) {
            return Err("has a character Windows does not allow");
        }
        // Windows drops these, so the name would be another one's.
        if component.ends_with(['.', ' ']) {
            return Err("ends with a dot or a space");
        }
        let base = component
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let is_device = matches!(
            base.as_str(),
            "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
        ) || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && matches!(base.as_bytes()[3], b'1'..=b'9'));
        if is_device {
            return Err("names a Windows device");
        }
        Ok(())
    })
}

fn check_component(component: &str) -> Result<(), &'static str> {
    if component.is_empty() || component.len() > MAX_COMPONENT {
        return Err("has an empty or too long component");
    }
    if component == "." || component == ".." {
        return Err("has a `.` or `..` component");
    }
    // Control characters, and what Windows reads as separators or streams.
    if component
        .chars()
        .any(|char| char.is_control() || char == '\\' || char == ':')
    {
        return Err("has a character no path may have");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_relative_and_plain() {
        for good in [
            "Contents",
            "Contents/Info.plist",
            "Contents/Resources/browser/Chromium Framework.framework/Versions/156.0.8078.48",
        ] {
            assert_eq!(check_path(good), Ok(()), "{good}");
        }
        let long = "a/".repeat(600);
        for bad in [
            "",
            "/etc/passwd",
            "Contents/../../x",
            "../x",
            "./x",
            "a//b",
            "a/",
            "a/./b",
            "a\\b",
            "C:x",
            "a\nb",
            "a\0b",
            long.as_str(),
        ] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
        assert_eq!(parent("a/b/c"), Some("a/b"));
        assert_eq!(parent("a"), None);
    }

    #[test]
    fn windows_paths_mean_one_file() {
        for good in [
            "browser/156.0.8078.48.manifest",
            "linux/qemu/share/edk2-x86_64-code.fd",
            "installer/vc_redist.x64.exe",
            "mcp/chrome-devtools/package/build/src/third_party/index.js",
            "console.log",
            "COM10",
        ] {
            assert_eq!(check_windows_path(good), Ok(()), "{good}");
        }
        let deep = vec!["a"; 65].join("/");
        for bad in [
            "a/b.",
            "a/b ",
            "NUL",
            "dir/aux.txt",
            "com1",
            "LPT9.log",
            "CONIN$",
            "a/b?c",
            "a|b",
            "café.txt",
            "a\\b",
            "../x",
            deep.as_str(),
        ] {
            assert!(check_windows_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn links_stay_inside_the_bundle() {
        let framework = "Contents/Frameworks/X.framework";
        assert_eq!(
            check_target(
                &format!("{framework}/Resources"),
                "Versions/Current/Resources"
            ),
            Ok(())
        );
        assert_eq!(
            check_target(&format!("{framework}/Versions/Current"), "156.0.8078.48"),
            Ok(())
        );
        assert_eq!(
            check_target("Contents/MacOS/link", "../Resources/x"),
            Ok(())
        );
        assert_eq!(check_target("Contents/MacOS/link", "../.."), Ok(()));
        for (link, bad) in [
            ("Contents/MacOS/link", "../../.."),
            ("link", ".."),
            ("Contents/link", "/usr/bin/true"),
            ("Contents/link", "a/../../x"),
            ("Contents/link", "a/../.."),
            ("Contents/link", "./a"),
            ("Contents/link", "a//b"),
            ("Contents/link", ""),
            ("Contents/link", "a\\..\\..\\x"),
        ] {
            assert!(check_target(link, bad).is_err(), "{link} -> {bad}");
        }
    }
}
