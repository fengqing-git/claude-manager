//! How many descriptors one shared-folder server may hold: a small share of the Mac's whole file
//! table, never the most macOS allows a process.
//!
//! Every running account has a server of its own, and macOS lets each process open half of
//! `kern.maxfiles`. A guest decides how many files stay open, so two busy guests could fill the
//! table, and macOS then stops responding until its watchdog restarts it.

/// The table is split as if this many servers could each use their whole budget at once and
/// still leave half of it to macOS. 16 left Linux too few open files on a Mac with the usual
/// table of 122,880: 2,816, where a busy account opens more.
const SERVERS: u64 = 8;
/// Enough for any ordinary guest, on Macs whose table is small.
const MIN_BUDGET: u64 = 4096;
const MAX_BUDGET: u64 = 32_768;
/// Used when the table's size cannot be read: macOS's own unscaled defaults.
pub(super) const FALLBACK_MAX_FILES: u64 = 12_288;
pub(super) const FALLBACK_MAX_PER_PROCESS: u64 = 10_240;

/// The descriptor budget for a table of `max_files`, with at most `max_per_process` per process.
pub(super) fn budget(max_files: u64, max_per_process: u64) -> u64 {
    (max_files / (2 * SERVERS))
        .clamp(MIN_BUDGET, MAX_BUDGET)
        .min(max_files / 8)
        .min(max_per_process)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_server_gets_a_sixteenth_of_a_large_table() {
        assert_eq!(budget(491_520, 245_760), 30_720);
        assert_eq!(budget(245_760, 122_880), 15_360);
    }

    #[test]
    fn the_usual_table_gives_each_server_a_sixteenth() {
        assert_eq!(budget(122_880, 61_440), 7_680);
    }

    #[test]
    fn eight_servers_at_their_budget_leave_half_the_table() {
        for max_files in [122_880, 245_760, 491_520] {
            assert!(
                8 * budget(max_files, max_files / 2) <= max_files / 2,
                "{max_files}"
            );
        }
    }

    #[test]
    fn small_tables_still_leave_room_for_a_guest() {
        assert_eq!(budget(61_440, 30_720), MIN_BUDGET);
    }

    #[test]
    fn one_server_never_takes_more_than_an_eighth() {
        for max_files in [1_024, FALLBACK_MAX_FILES, 30_000, 61_440, 122_880, 491_520] {
            assert!(
                budget(max_files, max_files / 2) <= max_files / 8,
                "{max_files}"
            );
        }
    }

    #[test]
    fn tiny_or_unknown_tables_get_an_eighth() {
        assert_eq!(
            budget(FALLBACK_MAX_FILES, FALLBACK_MAX_PER_PROCESS),
            FALLBACK_MAX_FILES / 8
        );
    }

    #[test]
    fn the_budget_never_exceeds_the_largest_or_the_per_process_limit() {
        assert_eq!(budget(4 << 20, 2 << 20), MAX_BUDGET);
        assert_eq!(budget(491_520, 1_000), 1_000);
    }
}
