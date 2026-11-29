use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::manifest::{Member, Release, Role, safe_path};

pub(crate) fn select<'a>(
    release: &'a Release,
    path: &Path,
    role: Role,
    limit: usize,
) -> io::Result<&'a Member> {
    if !safe_path(path) {
        return Err(invalid("unsafe signed member path"));
    }
    let member = release
        .files
        .iter()
        .find(|member| member.path == path && member.role == role)
        .ok_or_else(|| invalid("file is not the expected signed member"))?;
    if member.size > limit as u64 {
        return Err(invalid("signed member exceeds its read limit"));
    }
    Ok(member)
}

pub(crate) fn read(reader: &mut impl Read, member: &Member, limit: usize) -> io::Result<Vec<u8>> {
    if member.size > limit as u64 {
        return Err(invalid("signed member exceeds its read limit"));
    }
    let mut bytes = Vec::new();
    reader
        .take(member.size.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != member.size {
        return Err(invalid("signed member size changed while reading"));
    }
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if digest != member.sha256 {
        return Err(invalid("signed member SHA-256 does not match"));
    }
    Ok(bytes)
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn release() -> Release {
        serde_json::from_value(serde_json::json!({
            "version": 1,
            "platform": "windows-x86_64",
            "build_id": "test",
            "data_directory": "dev.zoe.claude-manager",
            "files": [{
                "path": "linux/cm-guest/template.json",
                "role": "data",
                "size": 4,
                "sha256": "8b3369944dd2a3fab39e32d1aeb1f763946a458ae3e6368a46432adc8f3a0860",
            }],
        }))
        .expect("release")
    }

    fn member() -> Member {
        release().files.remove(0)
    }

    #[test]
    fn requires_the_exact_signed_path_role_and_read_limit() {
        let release = release();
        let path = &release.files[0].path;
        assert!(select(&release, path, Role::Data, 4).is_ok());
        assert!(select(&release, path, Role::LinuxFirmware, 4).is_err());
        assert!(select(&release, path, Role::Data, 3).is_err());
        for path in [
            "linux/cm-guest/other.json",
            "Linux/cm-guest/template.json",
            "linux/cm-guest/../cm-guest/template.json",
            "/linux/cm-guest/template.json",
            "C:/linux/cm-guest/template.json",
            "linux\\cm-guest\\template.json",
        ] {
            assert!(select(&release, Path::new(path), Role::Data, 4).is_err());
        }
    }

    #[test]
    fn returns_the_bytes_hashed_from_the_same_reader() {
        let mut reader = Cursor::new(b"safe");
        assert_eq!(read(&mut reader, &member(), 4).expect("verified"), b"safe");
        assert_eq!(reader.position(), 4);
    }

    #[test]
    fn rejects_changed_contents_and_both_size_mismatches() {
        for bytes in [b"evil".as_slice(), b"saf", b"safer"] {
            assert!(read(&mut Cursor::new(bytes), &member(), 4).is_err());
        }
    }

    #[test]
    fn refuses_oversized_members_before_reading() {
        struct Unreadable;
        impl Read for Unreadable {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                panic!("oversized members must not be read");
            }
        }
        assert!(read(&mut Unreadable, &member(), 3).is_err());
    }

    #[test]
    fn preserves_reader_errors() {
        struct Denied;
        impl Read for Denied {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        }
        assert_eq!(
            read(&mut Denied, &member(), 4)
                .expect_err("read denied")
                .kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
