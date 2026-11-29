use std::io;

pub(crate) const MAX_THREAD_ENTRIES: usize = 64;
const STILL_ACTIVE: u32 = 259;
const TERMINATED: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) process_id: u32,
    pub(crate) thread_id: u32,
    pub(crate) creation_time: u64,
}

pub(crate) struct Thread {
    pub(crate) identity: Identity,
    pub(crate) exit_status: u32,
    pub(crate) flags: u32,
    pub(crate) suspend_count: u16,
}

fn invalid() -> io::Error {
    io::Error::other("child thread snapshot has an unexpected state")
}

pub(crate) fn select(
    process_id: u32,
    threads: impl IntoIterator<Item = io::Result<Thread>>,
) -> io::Result<Identity> {
    if process_id == 0 {
        return Err(invalid());
    }
    let mut selected = None;
    for (index, thread) in threads.into_iter().enumerate() {
        if index >= MAX_THREAD_ENTRIES {
            return Err(invalid());
        }
        let thread = thread?;
        if thread.identity.process_id != process_id
            || thread.identity.thread_id == 0
            || thread.identity.creation_time == 0
            || thread.flags & !TERMINATED != 0
        {
            return Err(invalid());
        }
        if thread.flags & TERMINATED != 0 {
            if thread.exit_status == STILL_ACTIVE {
                return Err(invalid());
            }
            continue;
        }
        if thread.exit_status != STILL_ACTIVE
            || thread.suspend_count != 1
            || selected.replace(thread.identity).is_some()
        {
            return Err(invalid());
        }
    }
    selected
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "suspended child thread not found"))
}

impl Identity {
    pub(crate) fn verify(self, process_id: u32, creation_time: u64) -> io::Result<()> {
        if self.process_id != process_id || self.creation_time != creation_time {
            return Err(invalid());
        }
        Ok(())
    }
}

pub(crate) fn resumed(previous: u32) -> io::Result<()> {
    if previous != 1 {
        return Err(io::Error::other("child has an unexpected suspension count"));
    }
    Ok(())
}

pub(crate) fn file_time(low: u32, high: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn live(thread_id: u32) -> Thread {
        Thread {
            identity: Identity {
                process_id: 42,
                thread_id,
                creation_time: 123456789,
            },
            exit_status: STILL_ACTIVE,
            flags: 0,
            suspend_count: 1,
        }
    }

    fn dead(thread_id: u32) -> Thread {
        Thread {
            exit_status: 7,
            flags: TERMINATED,
            suspend_count: 0,
            ..live(thread_id)
        }
    }

    #[test]
    fn requires_one_live_suspended_thread_after_the_complete_walk() {
        let reads = Cell::new(0);
        let rows = [dead(9), live(17), dead(21)].into_iter().map(|row| {
            reads.set(reads.get() + 1);
            Ok(row)
        });
        assert_eq!(select(42, rows).unwrap(), live(17).identity);
        assert_eq!(reads.get(), 3);
    }

    #[test]
    fn cannot_resume_when_no_thread_or_only_terminated_threads_exist() {
        assert!(select(42, []).is_err());
        assert!(select(42, [Ok(dead(9))]).is_err());
    }

    #[test]
    fn duplicate_and_distinct_live_candidates_are_both_rejected() {
        assert!(select(42, [Ok(live(9)), Ok(live(9))]).is_err());
        assert!(select(42, [Ok(live(9)), Ok(live(17))]).is_err());
    }

    #[test]
    fn foreign_and_zero_identities_are_rejected_even_after_a_candidate() {
        for identity in [
            Identity {
                process_id: 43,
                ..live(9).identity
            },
            Identity {
                process_id: 0,
                ..live(9).identity
            },
            Identity {
                thread_id: 0,
                ..live(9).identity
            },
            Identity {
                creation_time: 0,
                ..live(9).identity
            },
        ] {
            assert!(
                select(
                    42,
                    [
                        Ok(live(17)),
                        Ok(Thread {
                            identity,
                            ..dead(9)
                        })
                    ]
                )
                .is_err()
            );
        }
        assert!(select(0, [Ok(live(9))]).is_err());
    }

    #[test]
    fn unknown_flags_and_conflicting_liveness_are_rejected() {
        for flags in [2, 3, 1 << 31, u32::MAX] {
            assert!(select(42, [Ok(Thread { flags, ..live(9) })]).is_err());
        }
        assert!(
            select(
                42,
                [Ok(Thread {
                    flags: TERMINATED,
                    ..live(9)
                })]
            )
            .is_err()
        );
        assert!(
            select(
                42,
                [Ok(Thread {
                    exit_status: 0,
                    ..live(9)
                })]
            )
            .is_err()
        );
    }

    #[test]
    fn zero_multiple_and_unknown_suspensions_are_rejected() {
        for suspend_count in [0, 2, 127, u16::MAX] {
            assert!(
                select(
                    42,
                    [Ok(Thread {
                        suspend_count,
                        ..live(9)
                    })]
                )
                .is_err()
            );
        }
    }

    #[test]
    fn walk_failure_after_a_candidate_is_preserved() {
        let result = select(42, [Ok(live(9)), Err(io::Error::from_raw_os_error(5))]);
        assert_eq!(result.unwrap_err().raw_os_error(), Some(5));
    }

    #[test]
    fn exact_limit_is_allowed_but_one_more_entry_is_rejected() {
        let at_limit = (1..=MAX_THREAD_ENTRIES).map(|n| {
            Ok(if n == 1 {
                live(n as u32)
            } else {
                dead(n as u32)
            })
        });
        assert_eq!(select(42, at_limit).unwrap(), live(1).identity);
        let too_many = (1..=MAX_THREAD_ENTRIES + 1).map(|n| {
            Ok(if n == 1 {
                live(n as u32)
            } else {
                dead(n as u32)
            })
        });
        assert!(select(42, too_many).is_err());
    }

    #[test]
    fn live_handle_must_match_owner_and_exact_creation_time() {
        let identity = live(9).identity;
        assert!(identity.verify(42, 123456789).is_ok());
        for (pid, creation_time) in [(0, 123456789), (43, 123456789), (42, 0), (42, 123456790)] {
            assert!(identity.verify(pid, creation_time).is_err());
        }
    }

    #[test]
    fn only_the_original_single_suspension_is_successful() {
        assert!(resumed(1).is_ok());
        for previous in [0, 2, 127, u32::MAX] {
            assert!(resumed(previous).is_err());
        }
    }

    #[test]
    fn filetime_preserves_every_bit_without_signed_conversion() {
        assert_eq!(file_time(0, 1), 1 << 32);
        assert_eq!(file_time(u32::MAX, u32::MAX), u64::MAX);
        assert_eq!(file_time(0x01234567, 0x89abcdef), 0x89abcdef01234567);
    }
}
