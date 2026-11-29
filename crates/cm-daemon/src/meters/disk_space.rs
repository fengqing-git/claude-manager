//! The space an account's Linux disk takes on this computer: measured off the async threads,
//! at most about once a minute, and never waited for long.

use std::path::Path;
use std::time::Duration;

use cm_platform::{Count, DiskMeter};
use tokio::time::Instant;

const REMEASURE_AFTER: Duration = Duration::from_secs(60);
/// One file; a volume this slow gives no figure rather than a late one.
const TIME_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct DiskSpace {
    /// Blocks it does not share with the base image (an APFS clone), or its allocated blocks
    /// where the volume cannot tell (a sparse file on Windows).
    pub(super) used: Option<u64>,
    /// Its length: the size Linux sees.
    pub(super) size: Option<u64>,
}

/// Blocks while it measures.
pub(super) fn measure(disk: &Path) -> DiskSpace {
    let Some(size) = std::fs::symlink_metadata(disk)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|metadata| metadata.len())
    else {
        return DiskSpace::default();
    };
    let mut meter = DiskMeter::new(TIME_LIMIT);
    let used = meter.measure(disk, Count::Private);
    DiskSpace {
        used: meter.is_complete().then_some(used),
        size: Some(size),
    }
}

/// One account's measurements.
#[derive(Debug, Default)]
pub(super) struct DiskState {
    measured: Option<(Instant, DiskSpace)>,
    is_measuring: bool,
}

impl DiskState {
    pub(super) fn last(&self) -> DiskSpace {
        self.measured.map(|(_, space)| space).unwrap_or_default()
    }

    /// Whether a measurement should start now; it then counts as under way.
    pub(super) fn begin(&mut self, now: Instant) -> bool {
        let is_fresh = self
            .measured
            .is_some_and(|(at, _)| now.saturating_duration_since(at) < REMEASURE_AFTER);
        if self.is_measuring || is_fresh {
            return false;
        }
        self.is_measuring = true;
        true
    }

    /// A measurement that could not finish keeps what the last one found.
    pub(super) fn finish(&mut self, now: Instant, space: DiskSpace) {
        let last = self.last();
        self.is_measuring = false;
        self.measured = Some((
            now,
            DiskSpace {
                used: space.used.or(last.used),
                size: space.size.or(last.size),
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NTFS allocates a file extended without being marked sparse.
    #[cfg(not(windows))]
    #[test]
    fn measures_a_sparse_disk_by_its_blocks_and_its_length() {
        let folder = tempfile::tempdir().unwrap();
        let disk = folder.path().join("disk.img");
        let file = std::fs::File::create(&disk).unwrap();
        file.set_len(1 << 30).unwrap();
        std::io::Write::write_all(&mut &file, &[1u8; 1 << 20]).unwrap();
        file.sync_all().unwrap();
        let space = measure(&disk);
        assert_eq!(space.size, Some(1 << 30));
        let used = space.used.unwrap();
        assert!((1 << 20..1 << 24).contains(&used), "{used}");
    }

    #[test]
    fn a_missing_disk_or_a_link_has_no_figures() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(
            measure(&folder.path().join("disk.img")),
            DiskSpace::default()
        );
        assert_eq!(measure(folder.path()), DiskSpace::default());
        #[cfg(unix)]
        {
            let target = folder.path().join("target");
            std::fs::write(&target, b"x").unwrap();
            let link = folder.path().join("disk.img");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert_eq!(measure(&link), DiskSpace::default());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn measures_once_a_minute_and_one_at_a_time() {
        let mut state = DiskState::default();
        let start = Instant::now();
        assert!(state.begin(start));
        assert!(!state.begin(start), "one is under way");
        let found = DiskSpace {
            used: Some(5),
            size: Some(9),
        };
        state.finish(start, found);
        assert_eq!(state.last(), found);
        assert!(!state.begin(start + Duration::from_secs(59)));
        assert!(state.begin(start + REMEASURE_AFTER));
        state.finish(start + REMEASURE_AFTER, DiskSpace::default());
        assert_eq!(
            state.last(),
            found,
            "a failed measurement keeps the last figures"
        );
    }
}
