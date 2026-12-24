//! What the engine's own tests share.

use std::collections::BTreeMap;
use std::path::Path;

use super::{Core, Released, Shared};
use crate::blobs::Blobs;
use crate::check::outside::Registry;
use crate::global::{GlobalPaths, RememberedHooks};
use crate::quarantine::Quarantine;
use crate::store::Store;

/// A guard's state with no thread at work on it: its records in `root`, the home folder beside
/// them.
pub(super) fn guard(root: &Path) -> Shared {
    let data = root.join("guard");
    let home = root.join("home");
    let core = Core {
        store: Store::open(data.clone()).unwrap(),
        blobs: Blobs::open(data.join("blobs")).unwrap(),
        quarantine: Quarantine::open(data.join("quarantine")).unwrap(),
        global_files: vec![home.join(".gitconfig")],
        home,
        folders: BTreeMap::new(),
        global: GlobalPaths::default(),
        remembered_hooks: RememberedHooks::default(),
        released: Released::default(),
        outside: Registry::default(),
    };
    Shared::new(core, Box::new(|_| {}))
}
