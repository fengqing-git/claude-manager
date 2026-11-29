//! Putting back what the guard took out, but only over exactly what the guard left there.

use crate::bytes::sha256;
use crate::check::{Pass, approve};
use crate::engine::{Shared, with_env};
use crate::fsops::{self, Contents};
use crate::item::{Item, RestoreError};
use crate::quarantine::{ItemKind, ItemState, Left, Saved};

/// Largest file compared when checking what is at a path now.
const MAX_COMPARED: u64 = 64 * 1024 * 1024;

pub(crate) fn restore(shared: &Shared, id: &str) -> Result<Item, RestoreError> {
    let not_found = || RestoreError::NotFound(id.to_owned());
    let number: u64 = id.parse().map_err(|_| not_found())?;
    let mut guard = shared.core();
    let core = &mut *guard;
    let mut manifest = core.quarantine.get(number).cloned().ok_or_else(not_found)?;
    if !manifest.is_restorable() {
        return Err(RestoreError::NotRestorable {
            id: id.to_owned(),
            state: manifest.state,
        });
    }
    let item_dir = core.quarantine.item_dir(number);
    let changed = |saved: &Saved| RestoreError::Changed {
        path: saved.path.clone(),
        saved: item_dir.clone(),
    };
    for saved in &manifest.saved {
        if !is_as_left(saved)? {
            return Err(changed(saved));
        }
    }
    let mut put_back = Vec::new();
    for saved in &manifest.saved {
        let bytes = match &saved.file {
            Some(file) => Some(core.quarantine.read_saved(number, file)?),
            None => None,
        };
        if !put(saved, bytes.as_deref())? {
            return Err(changed(saved));
        }
        put_back.push((saved.clone(), bytes));
    }
    let mut pass = Pass::default();
    let mut reports = Vec::new();
    let kind = manifest.kind;
    let dir = manifest.path.clone();
    with_env(core, &manifest.folder, &mut pass, &mut reports, |env, _| {
        for (saved, bytes) in &put_back {
            let target = saved.target.as_ref().map(|target| target.0.as_slice());
            match (kind, bytes, target) {
                (ItemKind::Config, Some(bytes), _) => {
                    approve::config(env, &saved.path, bytes, saved.mode)
                }
                (ItemKind::Hook, Some(bytes), _) => {
                    let name = saved
                        .path
                        .file_name()
                        .map(|name| name.as_encoded_bytes())
                        .unwrap_or_default();
                    let hook = approve::file_hook(env, name, bytes, saved.mode);
                    approve::hook(env, &dir, hook);
                }
                (ItemKind::Hook, None, Some(target)) => {
                    let name = saved
                        .path
                        .file_name()
                        .map(|name| name.as_encoded_bytes())
                        .unwrap_or_default();
                    approve::hook(env, &dir, approve::link_hook(name, target, saved.mode));
                }
                (ItemKind::Link, Some(bytes), _) => {
                    approve::link(env, &saved.path, false, bytes, saved.mode)
                }
                (ItemKind::Link, None, Some(target)) => {
                    approve::link(env, &saved.path, true, target, saved.mode)
                }
                _ => {}
            }
        }
    });
    manifest.state = ItemState::Restored;
    core.quarantine.update(manifest.clone(), &[])?;
    tracing::info!(id = manifest.id, path = %manifest.path.display(), "put back what the guard took out, as asked");
    Ok(Item::from(&manifest))
}

/// Whether the path still holds exactly what the guard left there.
fn is_as_left(saved: &Saved) -> std::io::Result<bool> {
    Ok(
        match (fsops::read(&saved.path, MAX_COMPARED)?, &saved.left) {
            (Contents::Missing, Left::Nothing) => true,
            (Contents::File { bytes, .. }, Left::File { sha256: expected }) => {
                sha256(&bytes) == *expected
            }
            (Contents::Link { target, .. }, Left::Link { target: expected }) => {
                target == expected.0
            }
            _ => false,
        },
    )
}

/// Puts one thing back; `false` when something else got there first.
fn put(saved: &Saved, bytes: Option<&[u8]>) -> std::io::Result<bool> {
    if saved.is_symlink {
        let Some(target) = &saved.target else {
            return Ok(false);
        };
        if saved.left != Left::Nothing {
            fsops::take(&saved.path, 0)?;
        }
        return fsops::place_link(&saved.path, &target.0);
    }
    let Some(bytes) = bytes else {
        return Ok(false);
    };
    if saved.left == Left::Nothing {
        fsops::place(&saved.path, bytes, saved.mode)
    } else {
        fsops::replace(&saved.path, bytes, saved.mode).map(|()| true)
    }
}
