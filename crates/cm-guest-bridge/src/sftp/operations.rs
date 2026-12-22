use super::{
    codec::{self, Attrs, Read},
    hidden::{Visibility, locations},
    platform::{self, Directory},
    roots::{self, Snapshot},
};
use std::ffi::OsStr;
use std::fs::{File, FileTimes};
use std::io;
use std::time::{Duration, UNIX_EPOCH};

pub(super) fn offset(input: &mut Read<'_>) -> io::Result<u64> {
    let value = input.u64()?;
    if value > i64::MAX as u64 - 32 * 1024 {
        return Err(codec::bad());
    }
    Ok(value)
}
pub(super) fn handle_id(input: &mut Read<'_>) -> io::Result<u64> {
    let bytes: [u8; 8] = input.string()?.try_into().map_err(|_| codec::bad())?;
    Ok(u64::from_be_bytes(bytes))
}
pub(super) fn validate_attrs(attrs: &Attrs) -> io::Result<()> {
    if attrs.owner.is_some_and(|(u, g)| u != 1000 || g != 1000)
        || attrs.permissions.is_some_and(|m| m & 0o7000 != 0)
    {
        return Err(roots::denied());
    }
    Ok(())
}
pub(super) fn set_attrs(file: &File, attrs: &Attrs) -> io::Result<()> {
    validate_attrs(attrs)?;
    if let Some(size) = attrs.size {
        if size > i64::MAX as u64 {
            return Err(codec::bad());
        }
        file.set_len(size)?;
    }
    if let Some(mode) = attrs.permissions {
        platform::permissions(file, mode)?;
    }
    if let Some((access, modified)) = attrs.times {
        file.set_times(
            FileTimes::new()
                .set_accessed(UNIX_EPOCH + Duration::from_secs(access.into()))
                .set_modified(UNIX_EPOCH + Duration::from_secs(modified.into())),
        )?;
    }
    Ok(())
}
pub(super) fn metadata(snapshot: &Snapshot, path: &str) -> io::Result<Attrs> {
    if roots::normalized(path)? == "/" {
        return Ok(directory_attrs());
    }
    let location = snapshot.location(path)?;
    location.check_visible()?;
    match &location.name {
        None => Ok(attributes(&location.directory.file().metadata()?)),
        Some(name) => {
            if location.directory.link(OsStr::new(name))? {
                Ok(link_attrs())
            } else {
                Ok(attributes(&location.directory.metadata(OsStr::new(name))?))
            }
        }
    }
}
/// An entry that cannot be read (a file another program holds open exclusively, a name that is
/// not UTF-8) is left out instead of failing the listing, as a shared system drive has some.
pub(super) fn entries(
    directory: &Directory,
    visibility: Option<&Visibility>,
) -> io::Result<Vec<(String, Attrs)>> {
    let mut entries = Vec::new();
    for name in directory.names()? {
        let Ok(name) = name.into_string() else {
            continue;
        };
        if let Some(attrs) = entry(directory, &name, visibility) {
            entries.push((name, attrs));
        }
    }
    Ok(entries)
}
fn entry(directory: &Directory, name: &str, visibility: Option<&Visibility>) -> Option<Attrs> {
    if locations::is_name(name) || visibility.is_some_and(|visibility| visibility.hides_name(name))
    {
        return None;
    }
    let name = OsStr::new(name);
    if directory.link(name).ok()? {
        return Some(link_attrs());
    }
    let Some(visibility) = visibility else {
        return Some(attributes(&directory.metadata(name).ok()?));
    };
    let (meta, identity) = directory.metadata_with_identity(name).ok()?;
    (!(meta.is_dir() && visibility.hides_identity(identity))).then(|| attributes(&meta))
}
pub(super) fn attributes(meta: &std::fs::Metadata) -> Attrs {
    let seconds = |time: io::Result<std::time::SystemTime>| {
        time.ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs().min(u32::MAX as u64) as u32)
    };
    Attrs {
        size: Some(meta.len()),
        owner: Some((1000, 1000)),
        permissions: Some(platform::mode(meta)),
        times: Some((seconds(meta.accessed()), seconds(meta.modified()))),
    }
}
pub(super) fn directory_attrs() -> Attrs {
    Attrs {
        size: Some(0),
        owner: Some((1000, 1000)),
        permissions: Some(0o040755),
        times: Some((0, 0)),
    }
}
pub(super) fn link_attrs() -> Attrs {
    Attrs {
        permissions: Some(0o120777),
        ..directory_attrs()
    }
}
pub(super) fn names(entries: &[(String, Attrs)]) -> Vec<u8> {
    let mut out = vec![104];
    out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (name, attrs) in entries {
        codec::string(&mut out, name.as_bytes());
        codec::string(&mut out, name.as_bytes());
        attrs.write(&mut out);
    }
    out
}
pub(super) fn ok() -> Vec<u8> {
    let mut out = vec![101];
    out.extend_from_slice(&0u32.to_be_bytes());
    codec::string(&mut out, b"");
    codec::string(&mut out, b"");
    out
}
pub(super) fn status(id: u32, code: u32) -> Vec<u8> {
    let mut out = vec![101];
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&code.to_be_bytes());
    codec::string(&mut out, b"shared filesystem request failed");
    codec::string(&mut out, b"en");
    out
}
pub(super) fn status_code(error: &io::Error) -> u32 {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => 1,
        io::ErrorKind::NotFound => 2,
        io::ErrorKind::PermissionDenied => 3,
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => 5,
        io::ErrorKind::Unsupported => 8,
        _ => 4,
    }
}
