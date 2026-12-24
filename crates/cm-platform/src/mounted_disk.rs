//! Which disk a path is on, by the system's own list of what is connected. No disk is touched
//! for it, so one that sleeps goes on sleeping.

use std::path::Path;

/// What the system calls the disk `path` is on, to be compared with an earlier answer: once that
/// disk is gone or another one is in its place, it is something else. `None` when the system does
/// not say.
pub fn mounted_disk(path: &Path) -> Option<String> {
    platform::mounted_disk(path)
}

/// Of the disks in `mounted`, each after where it is mounted, the one that holds `path`.
#[cfg(any(target_os = "macos", test))]
fn innermost<'a>(
    mounted: impl Iterator<Item = (&'a Path, &'a str)>,
    path: &Path,
) -> Option<&'a str> {
    mounted
        // By whole names: `/Volumes/T7 2` is not in `/Volumes/T7`.
        .filter(|(at, _)| path.starts_with(at))
        .max_by_key(|(at, _)| at.components().count())
        .map(|(_, disk)| disk)
}

#[cfg(target_os = "macos")]
mod platform {
    use std::path::Path;

    /// A path whose disk is not connected is on the startup disk.
    pub(super) fn mounted_disk(path: &Path) -> Option<String> {
        let volumes = crate::mounted_volumes()?;
        let mounted = volumes
            .iter()
            .map(|volume| (volume.mount_point.as_path(), volume.device.as_str()));
        super::innermost(mounted, path).map(str::to_owned)
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod platform {
    use std::io;
    use std::path::{Component, Path, Prefix};

    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;

    /// What the drive letter stands for, such as `\Device\HarddiskVolume5`; nothing without a
    /// disk.
    pub(super) fn mounted_disk(path: &Path) -> Option<String> {
        let Component::Prefix(prefix) = path.components().next()? else {
            return None;
        };
        let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
            return None;
        };
        let name = [u16::from(letter), u16::from(b':'), 0];
        let mut target = vec![0u16; 32768];
        // SAFETY: the name is terminated and the output is writable for the length given.
        if unsafe { QueryDosDeviceW(name.as_ptr(), target.as_mut_ptr(), target.len() as u32) } == 0
        {
            let error = io::Error::last_os_error();
            return (error.kind() == io::ErrorKind::NotFound).then(String::new);
        }
        // What the letter stood for before follows after the first NUL.
        let current = target.split(|unit| *unit == 0).next()?;
        Some(String::from_utf16_lossy(current))
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use std::path::Path;

    pub(super) fn mounted_disk(_path: &Path) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_on_the_innermost_disk_and_not_on_one_whose_name_only_begins_alike() {
        let all = [
            "/",
            "/Volumes/T7 2",
            "/Volumes/T7",
            "/Volumes/T7/Inner",
            "/Volumes/T",
        ];
        let disk_of = |mounted: &[&'static str], path: &str| {
            let mounted = mounted.iter().map(|at| (Path::new(*at), *at));
            innermost(mounted, Path::new(path))
        };
        assert_eq!(disk_of(&all, "/Volumes/T7/Linux"), Some("/Volumes/T7"));
        assert_eq!(disk_of(&all, "/Volumes/T7 2/Linux"), Some("/Volumes/T7 2"));
        assert_eq!(
            disk_of(&all, "/Volumes/T7/Inner/Linux"),
            Some("/Volumes/T7/Inner")
        );
        let without_second = ["/", "/Volumes/T7"];
        assert_eq!(disk_of(&without_second, "/Volumes/T7 2/Linux"), Some("/"));
        assert_eq!(disk_of(&[], "/Volumes/T7/Linux"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_path_whose_disk_is_not_connected_is_on_the_startup_disk() {
        let startup = mounted_disk(Path::new("/")).unwrap();
        assert!(startup.starts_with("/dev/"), "{startup}");
        let away = Path::new("/Volumes/not connected/Linux");
        assert_eq!(mounted_disk(away), Some(startup));
    }

    #[cfg(windows)]
    #[test]
    fn a_letter_has_the_name_of_its_disk_or_none() {
        let system = format!(r"{}\Linux", crate::system_drive().unwrap());
        let name = mounted_disk(Path::new(&system)).unwrap();
        assert!(name.starts_with(r"\Device\"), "{name}");
        let is_unused = |letter: char| {
            let path = format!(r"{letter}:\Linux");
            mounted_disk(Path::new(&path)).as_deref() == Some("")
        };
        assert!(('A'..='Z').any(is_unused));
        assert_eq!(mounted_disk(Path::new(r"\\server\share\Linux")), None);
    }
}
