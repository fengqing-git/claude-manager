use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use cm_vmhelper::protocol::ConfigureRequest;

pub(super) fn table(request: &ConfigureRequest) -> io::Result<Option<Vec<u8>>> {
    request
        .presentation
        .as_ref()
        .map(|presentation| presentation.chassis_table(&request.smbios))
        .transpose()
        .map(Option::flatten)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

pub(crate) struct Table {
    _pin: File,
    _directory: tempfile::TempDir,
    path: PathBuf,
}

impl Table {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

pub(super) fn prepare(request: &ConfigureRequest) -> io::Result<Option<Table>> {
    let Some(bytes) = table(request)? else {
        return Ok(None);
    };
    let directory = tempfile::Builder::new()
        .prefix("cm-smbios-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let path = directory.path().canonicalize()?.join("chassis.bin");
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    file.set_permissions(std::fs::Permissions::from_mode(0o400))?;
    let expected = file.metadata()?;
    let pin = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path)?;
    let actual = pin.metadata()?;
    let parent = path.parent().ok_or_else(invalid)?.symlink_metadata()?;
    let mut found = Vec::new();
    (&pin).take(513).read_to_end(&mut found)?;
    // SAFETY: geteuid has no preconditions and returns this helper's effective user.
    let owner = unsafe { libc::geteuid() };
    if !actual.is_file()
        || actual.nlink() != 1
        || actual.uid() != owner
        || actual.mode() & 0o777 != 0o400
        || (actual.dev(), actual.ino()) != (expected.dev(), expected.ino())
        || actual.len() != bytes.len() as u64
        || found != bytes
        || !parent.is_dir()
        || parent.uid() != owner
        || parent.mode() & 0o777 != 0o700
    {
        return Err(invalid());
    }
    Ok(Some(Table {
        _pin: pin,
        _directory: directory,
        path,
    }))
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "invalid private SMBIOS table",
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::{Seek, SeekFrom};

    use super::*;

    #[test]
    fn independent_opens_preserve_table_bytes_after_the_qemu_size_probe() {
        let request = super::super::presentation_tests::new_request();
        let expected = table(&request).unwrap().unwrap();
        let file = prepare(&request).unwrap().unwrap();
        let path = file.path().to_owned();
        assert_eq!(
            File::open(&path).unwrap().seek(SeekFrom::End(0)).unwrap(),
            expected.len() as u64
        );
        let mut bytes = Vec::new();
        File::open(&path).unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, expected);
        assert_eq!(bytes[0], 3);
        assert_eq!(
            bytes[5],
            request.presentation.unwrap().chassis_type.unwrap()
        );
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o400);
        assert_eq!(
            path.parent()
                .unwrap()
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        drop(file);
        assert!(!path.exists());
    }

    #[test]
    fn legacy_requests_have_no_file_and_invalid_tables_cannot_be_prepared() {
        assert!(prepare(&super::super::tests::request()).unwrap().is_none());
        let mut request = super::super::presentation_tests::new_request();
        request.smbios = vec!["type=3,file=/private/secret".into()];
        assert!(prepare(&request).is_err());
    }
}
