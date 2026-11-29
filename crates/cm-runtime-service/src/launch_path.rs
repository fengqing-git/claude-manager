use std::io;
use std::path::{Path, PathBuf};

use crate::install_acl_policy::is_volume_guid_root;

pub(crate) struct LaunchRoot(String);

impl LaunchRoot {
    pub(crate) fn new(path: &str) -> io::Result<Self> {
        validate_volume_path(path)?;
        Ok(Self(path.to_owned()))
    }

    pub(crate) fn join(&self, member: &Path) -> io::Result<PathBuf> {
        if !crate::manifest::safe_path(member) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid signed runtime asset path",
            ));
        }
        let mut path = self.0.clone();
        for part in member {
            path.push('\\');
            path.push_str(part.to_str().ok_or_else(invalid_path)?);
        }
        if path.encode_utf16().count() >= 32768 {
            return Err(invalid_path());
        }
        Ok(path.into())
    }
}

pub(crate) fn volume_path(path: &str) -> io::Result<PathBuf> {
    validate_volume_path(path)?;
    Ok(path.into())
}

fn validate_volume_path(path: &str) -> io::Result<()> {
    let volume_end = path
        .find("}\\")
        .map(|index| index + 2)
        .ok_or_else(invalid_path)?;
    let (volume, relative) = path.split_at(volume_end);
    if !is_volume_guid_root(volume)
        || relative.is_empty()
        || relative.split('\\').any(|part| {
            part.is_empty()
                || matches!(part, "." | "..")
                || part.ends_with(['.', ' '])
                || part
                    .chars()
                    .any(|ch| ch.is_control() || "<>:\"/|?*".contains(ch))
        })
        || path.encode_utf16().count() >= 32768
    {
        return Err(invalid_path());
    }
    Ok(())
}

fn invalid_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "the pinned runtime path is not a valid volume GUID path",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Claude Manager";

    #[test]
    fn firmware_uses_the_pinned_volume_directory() {
        let root = LaunchRoot::new(ROOT).unwrap();
        let member = "linux/firmware/OVMF_CODE.fd";
        assert_eq!(
            root.join(Path::new(member)).unwrap().to_str().unwrap(),
            format!("{ROOT}\\{}", member.replace('/', "\\"))
        );
        let unicode_root = format!("{ROOT}\\程式");
        assert_eq!(
            LaunchRoot::new(&unicode_root)
                .unwrap()
                .join(Path::new(member))
                .unwrap()
                .to_str()
                .unwrap(),
            format!("{unicode_root}\\linux\\firmware\\OVMF_CODE.fd")
        );
    }

    #[test]
    fn drive_aliases_and_ambiguous_launch_roots_are_rejected() {
        for path in [
            r"D:\Claude Manager",
            r"\\?\D:\Claude Manager",
            r"\\server\share\Claude Manager",
            r"\Device\HarddiskVolume5\Claude Manager",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdeg}\Claude Manager",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\",
            &format!("{ROOT}\\..\\other"),
            &format!("{ROOT}\\.\\other"),
            &format!("{ROOT}\\\\other"),
            &format!("{ROOT}/other"),
            &format!("{ROOT}\0"),
        ] {
            assert!(LaunchRoot::new(path).is_err(), "accepted {path:?}");
        }
    }

    #[test]
    fn members_cannot_replace_or_escape_the_launch_root() {
        let root = LaunchRoot::new(ROOT).unwrap();
        for member in [
            "",
            "../other.exe",
            "/other.exe",
            r"D:\other.exe",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\other.exe",
            "linux/../../other.exe",
            "linux/other.exe:stream",
            "linux/other\0.exe",
        ] {
            assert!(root.join(Path::new(member)).is_err(), "accepted {member:?}");
        }
    }

    #[test]
    fn pinned_storage_paths_preserve_the_exact_file_and_reject_ambiguous_names() {
        let directory =
            r"\\?\Volume{abcdef01-2345-6789-abcd-ef0123456789}\Users\測試\account,one\vm";
        for name in ["disk.img", "seed.img", "uefi-vars.fd"] {
            let path = format!("{directory}\\{name}");
            assert_eq!(volume_path(&path).unwrap().to_str().unwrap(), path);
        }
        for path in [
            format!("{directory}\\..\\disk.img"),
            format!("{directory}\\disk.img:stream"),
            format!("{directory}/disk.img"),
            format!("{directory}\\disk.img\0"),
            format!("{directory}\\disk.img\n"),
            format!("{directory}\\disk.img "),
            format!("{directory}\\disk.img."),
            format!("{directory}\\{}", "a".repeat(32768)),
        ] {
            assert!(volume_path(&path).is_err(), "accepted {path:?}");
        }
    }
}
