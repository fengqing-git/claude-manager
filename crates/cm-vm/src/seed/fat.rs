//! Minimal FAT12/FAT16 volume writer for the seed disk.

use std::fs::OpenOptions;
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use fatfs::{FatType, FileSystem, FormatVolumeOptions, FsOptions};

/// Creates a new `size`-byte FAT image at `path` (mode 0600) holding `files` in its root.
pub(super) fn write_volume(
    path: &Path,
    size: u64,
    label: [u8; 11],
    volume_id: u32,
    files: &[(&str, &[u8])],
) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path)?;
    file.set_len(size)?;
    fatfs::format_volume(
        &mut file,
        FormatVolumeOptions::new()
            .fat_type(if size > 16 << 20 {
                FatType::Fat16
            } else {
                FatType::Fat12
            })
            .volume_label(label)
            .volume_id(volume_id),
    )?;
    let volume = FileSystem::new(&mut file, FsOptions::new())?;
    {
        let root = volume.root_dir();
        for (name, data) in files {
            root.create_file(name)?.write_all(data)?;
        }
    }
    volume.unmount()?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn files_with_long_names_read_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        write_volume(
            &path,
            2 << 20,
            *b"CIDATA     ",
            0x89ab_cdef,
            &[("network-config", b"net"), ("user-data", b"user")],
        )
        .unwrap();

        let image = std::fs::File::open(&path).unwrap();
        let volume = FileSystem::new(image, FsOptions::new()).unwrap();
        assert_eq!(volume.fat_type(), FatType::Fat12);
        assert_eq!(volume.volume_label(), "CIDATA");
        assert_eq!(volume.volume_id(), 0x89ab_cdef);
        let mut names: Vec<String> = volume
            .root_dir()
            .iter()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["network-config", "user-data"]);
        let mut content = String::new();
        volume
            .root_dir()
            .open_file("network-config")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "net");
    }
}
