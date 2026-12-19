use nix::sys::resource::{Resource, getrlimit, setrlimit};

/// Each account uses many descriptors (VM devices, network links, sessions). It is also macOS's
/// `OPEN_MAX`, the soft limit its manual says to ask for at most.
const WANTED_OPEN_FILES: u64 = 10_240;

/// Raises the soft open-file limit to 10240, or to the most the system takes if that is lower.
/// Returns the new soft limit.
pub fn raise_open_file_limit() -> nix::Result<u64> {
    let (soft, hard) = getrlimit(Resource::RLIMIT_NOFILE)?;
    raise(soft, WANTED_OPEN_FILES.min(hard), |limit| {
        setrlimit(Resource::RLIMIT_NOFILE, limit, hard)
    })
}

/// Sets the soft limit to `wanted`, or else to the highest above `soft` that `set` takes: macOS
/// refuses one above `kern.maxfilesperproc`, which a Mac can set lower than its hard limit.
/// Returns the soft limit in effect.
fn raise(soft: u64, wanted: u64, mut set: impl FnMut(u64) -> nix::Result<()>) -> nix::Result<u64> {
    if soft >= wanted {
        return Ok(soft);
    }
    let refused = match set(wanted) {
        Ok(()) => return Ok(wanted),
        Err(error) => error,
    };
    let (mut taken, mut refused_at) = (soft, wanted);
    while refused_at - taken > 1 {
        let middle = taken + (refused_at - taken) / 2;
        match set(middle) {
            Ok(()) => taken = middle,
            Err(_) => refused_at = middle,
        }
    }
    if taken > soft {
        Ok(taken)
    } else {
        Err(refused)
    }
}

#[cfg(test)]
mod tests {
    use nix::errno::Errno;

    use super::*;

    #[test]
    fn raises_the_soft_limit() {
        let limit = raise_open_file_limit().unwrap();
        let (soft, _) = getrlimit(Resource::RLIMIT_NOFILE).unwrap();
        assert_eq!(soft, limit);
        assert!(soft >= 256);
    }

    #[test]
    fn a_soft_limit_high_enough_is_left_alone() {
        let mut asked = Vec::new();
        let limit = raise(20_000, WANTED_OPEN_FILES, |limit| {
            asked.push(limit);
            Ok(())
        });
        assert_eq!(limit, Ok(20_000));
        assert!(asked.is_empty());
    }

    #[test]
    fn the_wanted_limit_is_asked_for_first() {
        let mut asked = Vec::new();
        let limit = raise(256, WANTED_OPEN_FILES, |limit| {
            asked.push(limit);
            Ok(())
        });
        assert_eq!(limit, Ok(WANTED_OPEN_FILES));
        assert_eq!(asked, [WANTED_OPEN_FILES]);
    }

    /// As macOS does above a lowered `kern.maxfilesperproc`.
    #[test]
    fn a_refused_limit_settles_on_the_highest_taken() {
        let mut current = 256;
        let limit = raise(256, WANTED_OPEN_FILES, |limit| {
            if limit > 5000 {
                return Err(Errno::EINVAL);
            }
            current = limit;
            Ok(())
        });
        assert_eq!(limit, Ok(5000));
        assert_eq!(current, 5000, "the last limit set is the one returned");
    }

    #[test]
    fn says_why_when_nothing_higher_is_taken() {
        let limit = raise(256, WANTED_OPEN_FILES, |_| Err(Errno::EINVAL));
        assert_eq!(limit, Err(Errno::EINVAL));
    }
}
