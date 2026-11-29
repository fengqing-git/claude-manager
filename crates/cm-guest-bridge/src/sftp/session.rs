use super::operations::*;
use super::{
    codec::{self, Attrs, Read},
    platform,
    roots::{self, SharedRoots, Snapshot},
    view::{self, Side},
};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read as _, Seek, SeekFrom, Write as _};
use std::sync::Arc;

const HANDLES: usize = 512;
pub(super) struct Session {
    roots: Arc<SharedRoots>,
    handles: BTreeMap<u64, Handle>,
    next: u64,
}
struct Lease {
    key: String,
    generation: u64,
    /// The guest and library names of the conversation project folder it lies in.
    project: Option<(String, String)>,
}
enum Handle {
    File {
        file: File,
        lease: Lease,
        writable: bool,
        append: bool,
    },
    Directory {
        entries: Vec<(String, Attrs)>,
        position: usize,
        lease: Lease,
    },
}
impl Session {
    pub fn new(roots: Arc<SharedRoots>) -> Self {
        Self {
            roots,
            handles: BTreeMap::new(),
            next: 1,
        }
    }
    pub fn request(&mut self, bytes: &[u8]) -> io::Result<Vec<u8>> {
        let (&kind, bytes) = bytes.split_first().ok_or_else(codec::bad)?;
        let mut input = Read::new(bytes);
        let id = input.u32()?;
        let roots = self.roots.clone();
        let result = roots.with_snapshot(|snapshot| self.dispatch(snapshot, kind, &mut input));
        Ok(match result {
            Ok(mut bytes) => {
                bytes.splice(1..1, id.to_be_bytes());
                bytes
            }
            Err(error) => status(id, status_code(&error)),
        })
    }
    fn dispatch(
        &mut self,
        snapshot: &Snapshot,
        kind: u8,
        input: &mut Read<'_>,
    ) -> io::Result<Vec<u8>> {
        match kind {
            3 => self.open(snapshot, input),
            4 => {
                let id = handle_id(input)?;
                input.done()?;
                if self.handles.remove(&id).is_none() {
                    return Err(roots::denied());
                }
                Ok(ok())
            }
            5 => {
                let id = handle_id(input)?;
                let offset = offset(input)?;
                let length = (input.u32()? as usize).min(32 * 1024);
                input.done()?;
                let Handle::File { file, lease, .. } =
                    self.handles.get_mut(&id).ok_or_else(roots::denied)?
                else {
                    return Err(roots::denied());
                };
                check(snapshot, lease, false)?;
                platform::verify_regular(file)?;
                file.seek(SeekFrom::Start(offset))?;
                let mut bytes = vec![0; length];
                let count = file.read(&mut bytes)?;
                bytes.truncate(count);
                if count == 0 {
                    return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
                }
                let mut out = vec![103];
                codec::string(&mut out, &bytes);
                Ok(out)
            }
            6 => {
                let id = handle_id(input)?;
                let mut offset = offset(input)?;
                let bytes = input.string()?;
                if bytes.len() > 32 * 1024 {
                    return Err(codec::bad());
                }
                input.done()?;
                let Handle::File {
                    file,
                    lease,
                    writable,
                    append,
                } = self.handles.get_mut(&id).ok_or_else(roots::denied)?
                else {
                    return Err(roots::denied());
                };
                if !*writable {
                    return Err(roots::denied());
                }
                check(snapshot, lease, true)?;
                platform::verify_regular(file)?;
                if *append {
                    offset = file.metadata()?.len();
                }
                file.seek(SeekFrom::Start(offset))?;
                file.write_all(bytes)?;
                Ok(ok())
            }
            7 | 17 => {
                let path = input.text()?;
                input.done()?;
                let attrs = metadata(snapshot, path)?;
                let mut out = vec![105];
                attrs.write(&mut out);
                Ok(out)
            }
            8 => {
                let id = handle_id(input)?;
                input.done()?;
                let Handle::File { file, lease, .. } =
                    self.handles.get_mut(&id).ok_or_else(roots::denied)?
                else {
                    return Err(roots::denied());
                };
                check(snapshot, lease, false)?;
                platform::verify_regular(file)?;
                let mut out = vec![105];
                attributes(&file.metadata()?).write(&mut out);
                Ok(out)
            }
            9 => {
                let path = input.text()?;
                let attrs = Attrs::read(input)?;
                input.done()?;
                let location = snapshot.location(path)?;
                location.writable()?;
                location.check_changeable()?;
                let file = location.directory.open(location.name()?, 3)?;
                set_attrs(&file, &attrs)?;
                Ok(ok())
            }
            10 => {
                let id = handle_id(input)?;
                let attrs = Attrs::read(input)?;
                input.done()?;
                let Handle::File {
                    file,
                    lease,
                    writable,
                    ..
                } = self.handles.get_mut(&id).ok_or_else(roots::denied)?
                else {
                    return Err(roots::denied());
                };
                if !*writable {
                    return Err(roots::denied());
                }
                check(snapshot, lease, true)?;
                platform::verify_regular(file)?;
                set_attrs(file, &attrs)?;
                Ok(ok())
            }
            11 => self.opendir(snapshot, input),
            12 => self.readdir(snapshot, input),
            13 | 15 => {
                let path = input.text()?;
                input.done()?;
                let location = snapshot.location(path)?;
                location.writable()?;
                location.check_changeable()?;
                location.check_remove()?;
                location.directory.remove(location.name()?, kind == 15)?;
                Ok(ok())
            }
            14 => {
                let path = input.text()?;
                let attrs = Attrs::read(input)?;
                input.done()?;
                validate_attrs(&attrs)?;
                let location = snapshot.location(path)?;
                location.writable()?;
                location.check_new_folder()?;
                location.directory.mkdir(location.name()?)?;
                if let Some(view) = snapshot.view(&location.key) {
                    view.created(&location);
                }
                Ok(ok())
            }
            16 => {
                let path = roots::normalized(input.text()?)?;
                input.done()?;
                if path != "/" {
                    snapshot.location(&path)?.check_visible()?;
                }
                Ok(names(&[(path, Attrs::default())]))
            }
            18 => self.rename(snapshot, input, false),
            19 => {
                let location = snapshot.location(input.text()?)?;
                input.done()?;
                location.check_visible()?;
                let target = location.directory.read_link(location.name()?)?;
                let text = roots::link_text(snapshot, &location, std::path::Path::new(&target))?;
                Ok(names(&[(text, Attrs::default())]))
            }
            20 => {
                let link = input.text()?;
                let target = input.text()?;
                input.done()?;
                let location = snapshot.location(link)?;
                location.writable()?;
                location.check_changeable()?;
                location.check_link()?;
                let target = roots::link_text(snapshot, &location, std::path::Path::new(target))?;
                if target.starts_with('/') {
                    return Err(io::Error::from(io::ErrorKind::Unsupported));
                }
                location
                    .directory
                    .symlink(location.name()?, OsStr::new(&target))?;
                Ok(ok())
            }
            200 => match input.text()? {
                "posix-rename@openssh.com" => self.rename(snapshot, input, true),
                "fsync@openssh.com" => {
                    let id = handle_id(input)?;
                    input.done()?;
                    let Handle::File {
                        file,
                        lease,
                        writable,
                        ..
                    } = self.handles.get_mut(&id).ok_or_else(roots::denied)?
                    else {
                        return Err(roots::denied());
                    };
                    check(snapshot, lease, *writable)?;
                    platform::verify_regular(file)?;
                    file.sync_all()?;
                    Ok(ok())
                }
                _ => Err(io::Error::from(io::ErrorKind::Unsupported)),
            },
            _ => Err(io::Error::from(io::ErrorKind::Unsupported)),
        }
    }
    fn insert(&mut self, handle: Handle) -> io::Result<Vec<u8>> {
        if self.handles.len() >= HANDLES {
            return Err(io::Error::other("shared handle limit"));
        }
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or_else(codec::bad)?;
        self.handles.insert(id, handle);
        let mut out = vec![102];
        codec::string(&mut out, &id.to_be_bytes());
        Ok(out)
    }
    fn open(&mut self, snapshot: &Snapshot, input: &mut Read<'_>) -> io::Result<Vec<u8>> {
        let path = input.text()?;
        let flags = input.u32()?;
        let attrs = Attrs::read(input)?;
        input.done()?;
        validate_attrs(&attrs)?;
        if flags & !63 != 0 || flags & 3 == 0 || flags & (4 | 8 | 16 | 32) != 0 && flags & 2 == 0 {
            return Err(codec::bad());
        }
        let location = snapshot.location(path)?;
        let writable = flags & 2 != 0;
        if writable {
            location.writable()?;
            location.check_changeable()?;
        } else {
            location.check_visible()?;
        }
        location.check_open()?;
        let started = location.new_session(flags);
        let file = location.directory.open(location.name()?, flags)?;
        if let (Some((project, session)), Some(view)) = (started, snapshot.view(&location.key)) {
            view.record_origin(&project, &session);
        }
        if flags & 8 != 0
            && let Some(mode) = attrs.permissions
        {
            platform::permissions(&file, mode)?;
        }
        self.insert(Handle::File {
            file,
            lease: lease(snapshot, &location)?,
            writable,
            append: flags & 4 != 0,
        })
    }
    fn opendir(&mut self, snapshot: &Snapshot, input: &mut Read<'_>) -> io::Result<Vec<u8>> {
        let path = roots::normalized(input.text()?)?;
        input.done()?;
        let (entries, lease) = if path == "/" {
            (
                snapshot
                    .roots
                    .keys()
                    .map(|key| (key.clone(), directory_attrs()))
                    .collect(),
                Lease {
                    key: String::new(),
                    generation: snapshot.generation,
                    project: None,
                },
            )
        } else {
            let location = snapshot.location(&path)?;
            location.check_visible()?;
            let visibility = location.visibility.as_ref();
            let entries = match snapshot.view(&location.key) {
                Some(view) if location.side == Side::ViewTop => {
                    view.list(&location.directory, visibility)?
                }
                _ if location.name.is_none() => entries(&location.directory, visibility)?,
                _ => entries(&location.child_dir()?, visibility)?,
            };
            (entries, lease(snapshot, &location)?)
        };
        self.insert(Handle::Directory {
            entries,
            position: 0,
            lease,
        })
    }
    fn readdir(&mut self, snapshot: &Snapshot, input: &mut Read<'_>) -> io::Result<Vec<u8>> {
        let id = handle_id(input)?;
        input.done()?;
        let Handle::Directory {
            entries,
            position,
            lease,
        } = self.handles.get_mut(&id).ok_or_else(roots::denied)?
        else {
            return Err(roots::denied());
        };
        check(snapshot, lease, false)?;
        if *position == entries.len() {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        let end = (*position + 64).min(entries.len());
        let out = names(&entries[*position..end]);
        *position = end;
        Ok(out)
    }
    fn rename(
        &self,
        snapshot: &Snapshot,
        input: &mut Read<'_>,
        replace: bool,
    ) -> io::Result<Vec<u8>> {
        let old = snapshot.location(input.text()?)?;
        let new = snapshot.location(input.text()?)?;
        input.done()?;
        old.writable()?;
        new.writable()?;
        old.check_changeable()?;
        new.check_changeable()?;
        if old.key != new.key {
            return Err(roots::denied());
        }
        view::check_rename(&old, &new)?;
        old.directory
            .rename(old.name()?, &new.directory, new.name()?, replace)?;
        Ok(ok())
    }
}
fn lease(snapshot: &Snapshot, location: &roots::Location) -> io::Result<Lease> {
    Ok(Lease {
        key: location.key.clone(),
        generation: snapshot
            .generation_of(&location.key)
            .ok_or_else(roots::denied)?,
        project: location.project(),
    })
}
fn check(snapshot: &Snapshot, lease: &Lease, write: bool) -> io::Result<()> {
    if snapshot.generation_of(&lease.key) != Some(lease.generation) {
        return Err(roots::denied());
    }
    // A folder unshared since the handle was opened takes its library projects with it.
    if let Some((guest_name, host_name)) = &lease.project
        && !snapshot
            .view(&lease.key)
            .is_some_and(|view| view.routes_to_library(guest_name, host_name))
    {
        return Err(roots::denied());
    }
    if lease.key.is_empty() {
        return if write { Err(roots::denied()) } else { Ok(()) };
    }
    if write {
        snapshot.is_writable(&lease.key)
    } else {
        snapshot.root_valid(&lease.key)
    }
}
