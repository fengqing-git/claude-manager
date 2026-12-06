//! When a disk is nearly full, and its space in words for leads and members.

use cm_proto::CrewDisk;

/// Under this much free a disk is nearly full, when it is also under a tenth of its size: a
/// large archive at 95 % still has room for builds, a small stick at half does not count.
const LOW_BYTES: u64 = 20_000_000_000;
/// A disk told of is told of again only once it had this much: one build's swings tell once.
const ROOM_BYTES: u64 = 25_000_000_000;

pub(super) fn is_low(free: u64, total: Option<u64>) -> bool {
    free < LOW_BYTES && total.is_none_or(|total| free.saturating_mul(10) < total)
}

/// Clearly above [`is_low`] again.
pub(super) fn has_room(free: u64, total: Option<u64>) -> bool {
    free >= ROOM_BYTES || total.is_some_and(|total| free.saturating_mul(8) >= total)
}

/// Decimal units, as Finder shows them: "812 MB", "12.4 GB", "1.5 TB".
pub(super) fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 99.95 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// "T7: 12.4 GB free of 1.0 TB".
pub(super) fn space(disk: &CrewDisk) -> String {
    let colon = if disk.name.ends_with(':') { "" } else { ":" };
    let free = size(disk.free_bytes);
    match disk.total_bytes {
        Some(total) => format!("{}{colon} {free} free of {}", disk.name, size(total)),
        None => format!("{}{colon} {free} free", disk.name),
    }
}

/// "T7: 12.4 GB free of 1.0 TB, low".
pub(super) fn line(disk: &CrewDisk) -> String {
    let mut line = space(disk);
    for (is, word) in [
        (disk.has_project, "the project's"),
        (disk.is_network, "network"),
        (disk.is_low, "low"),
    ] {
        if is {
            line.push_str(", ");
            line.push_str(word);
        }
    }
    line
}
