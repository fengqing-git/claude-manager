//! Where an export spends its time, on a large synthetic Linux disk. Run on demand:
//! `CM_ARCHIVE_BENCH_DIR=<folder on the system disk> cargo test --release -p cm-daemon --lib
//! account_archive::speed_tests -- --ignored --nocapture`.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use super::format::{self, Manifest};
use super::{codec, files};

const MIB: u64 = 1 << 20;

fn private_directory(path: &Path) {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(path).unwrap();
}

/// Data in runs of 48 MiB separated by 80 MiB holes, like a disk that is a third full.
fn synthetic_disk(path: &Path, size: u64) -> u64 {
    let mut file = fs::File::create_new(path).unwrap();
    file.set_len(size).unwrap();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut block = vec![0_u8; MIB as usize];
    let mut stored = 0;
    let mut offset = 0;
    while offset < size {
        let run = (48 * MIB).min(size - offset);
        file.seek(SeekFrom::Start(offset)).unwrap();
        for _ in 0..run / MIB {
            for word in block.as_chunks_mut::<8>().0 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                word.copy_from_slice(&state.to_le_bytes());
            }
            file.write_all(&block).unwrap();
            stored += MIB;
        }
        offset += 128 * MIB;
    }
    file.sync_all().unwrap();
    stored
}

/// An APFS clone, as std copies on the Mac: instant, and a separate file.
fn clone(source: &Path, target: &Path) {
    fs::copy(source, target).unwrap();
}

fn report(step: &str, started: Instant, bytes: u64) {
    let seconds = started.elapsed().as_secs_f64();
    eprintln!(
        "{step:<36} {seconds:>7.2} s  {:>7.0} MiB/s",
        bytes as f64 / MIB as f64 / seconds
    );
}

#[test]
#[ignore = "writes several GiB; set CM_ARCHIVE_BENCH_DIR to a folder on the system disk"]
fn where_an_export_spends_its_time() {
    let Some(base) = std::env::var_os("CM_ARCHIVE_BENCH_DIR") else {
        return;
    };
    let gib = std::env::var("CM_ARCHIVE_BENCH_GIB")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(8);
    let parent = tempfile::tempdir_in(base).unwrap();
    let root = parent.path().join("account");
    private_directory(&root);
    fs::write(root.join("instance.json"), b"{\"format\":1}").unwrap();
    private_directory(&root.join("vm"));
    let started = Instant::now();
    let stored = synthetic_disk(&root.join("vm/disk.img"), gib << 30);
    report("write synthetic disk", started, stored);
    let workspace = parent.path().join("workspace");
    private_directory(&workspace);
    private_directory(&workspace.join("output"));
    let exported = workspace.join("output/disk.img");
    clone(&root.join("vm/disk.img"), &exported);
    let token = CancellationToken::new();

    let started = Instant::now();
    let original = files::disk_source(&root, &token).unwrap().unwrap();
    report("check original disk", started, stored);
    let disk = files::DiskOverride {
        path: exported,
        original,
    };
    let started = Instant::now();
    let entries = files::scan_with_disk(
        &root.as_path().into(),
        Some(&disk),
        &token,
        &super::progress::Progress::silent(),
    )
    .unwrap();
    report("recheck original + scan copy", started, stored * 2);
    let (platform, architecture) = format::platform().unwrap();
    let mut instance = super::tests::fixture().1.instance;
    instance.share_sessions = false;
    let manifest = Manifest {
        schema: 2,
        platform: platform.into(),
        architecture: architecture.into(),
        created_at: Timestamp::now(),
        app_version: cm_proto::VERSION.into(),
        instance,
        avatar_image: None,
        claude_email: None,
        desktop_keyring: None,
        proxy: None,
        external_folders: Vec::new(),
        port_forwards: Vec::new(),
        browser: None,
        entries,
        legacy_hardware_missing: false,
    };
    let output = parent.path().join("out");
    private_directory(&output);
    let archive = output.join("bench.cmaccount");
    let started = Instant::now();
    codec::write(
        &root,
        &archive,
        &manifest,
        &super::tests::password(),
        false,
        4,
        &token,
    )
    .unwrap();
    report("encrypt, write, recheck original", started, stored * 2);
    let started = Instant::now();
    codec::read(&archive, &super::tests::password(), None, &token).unwrap();
    report("inspect", started, stored);
    let target = parent.path().join("import");
    private_directory(&target);
    let started = Instant::now();
    codec::read(&archive, &super::tests::password(), Some(&target), &token).unwrap();
    report("import extract", started, stored);
}
