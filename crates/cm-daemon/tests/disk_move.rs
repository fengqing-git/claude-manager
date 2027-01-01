//! Moving accounts' Linux disks to other places (`docs/data-model.md`): whatever goes wrong,
//! the account has a disk with everything on it and starts from it, and nothing that it may
//! still need is deleted. The accounts run on cm-instance's fake hypervisor.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "disk_move/agy.rs"]
mod agy;
#[path = "disk_move/at_random.rs"]
mod at_random;
#[path = "disk_move/cut_short.rs"]
mod cut_short;
#[path = "disk_move/disturbed.rs"]
mod disturbed;
#[path = "disk_move/faults.rs"]
mod faults;
#[path = "disk_move/files.rs"]
mod files;
#[path = "disk_move/late.rs"]
mod late;
#[path = "disk_move/outcomes.rs"]
mod outcomes;
#[path = "disk_move/places.rs"]
mod places;
#[path = "disk_move/power_cut.rs"]
mod power_cut;
#[path = "disk_move/refused.rs"]
mod refused;
#[path = "disk_move/support.rs"]
mod support;
#[path = "disk_move/told.rs"]
mod told;
#[path = "disk_move/unplugged.rs"]
mod unplugged;
#[path = "disk_move/used_since.rs"]
mod used_since;
