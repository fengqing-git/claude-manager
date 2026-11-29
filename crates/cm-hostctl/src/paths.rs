//! Folders Claude names, which may be Linux paths of shared folders.

use std::path::{Path, PathBuf};

/// The folder `given` stands for on this computer, relative to `default`; a Linux path of a
/// shared folder is translated (on the Mac it is the same path).
pub(crate) fn resolve_folder(given: Option<&str>, default: &Path) -> Result<PathBuf, String> {
    let Some(given) = given.map(str::trim).filter(|given| !given.is_empty()) else {
        return Ok(default.to_owned());
    };
    let folder = translate(given)?;
    let folder = if folder.is_absolute() {
        folder
    } else {
        default.join(folder)
    };
    if folder.is_dir() {
        Ok(folder)
    } else {
        Err(format!("the folder {} does not exist", folder.display()))
    }
}

#[cfg(windows)]
fn translate(given: &str) -> Result<PathBuf, String> {
    if given.starts_with('/') {
        return cm_model::host_path(given).ok_or_else(|| {
            format!("{given} is a Linux path outside the shared folders; give a Windows path")
        });
    }
    Ok(PathBuf::from(given))
}

#[cfg(not(windows))]
fn translate(given: &str) -> Result<PathBuf, String> {
    Ok(PathBuf::from(given))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn uses_the_default_absolute_or_relative_folder() {
        let base = tempfile::tempdir().unwrap();
        std::fs::create_dir(base.path().join("sub")).unwrap();
        assert_eq!(resolve_folder(None, base.path()).unwrap(), base.path());
        assert_eq!(
            resolve_folder(Some("  "), base.path()).unwrap(),
            base.path()
        );
        assert_eq!(
            resolve_folder(Some("sub"), base.path()).unwrap(),
            base.path().join("sub")
        );
        let absolute = base.path().join("sub");
        assert_eq!(
            resolve_folder(absolute.to_str(), Path::new("/")).unwrap(),
            absolute
        );
        assert!(resolve_folder(Some("missing"), base.path()).is_err());
    }
}
