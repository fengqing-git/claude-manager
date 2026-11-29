use nix::sys::resource::{Resource, getrlimit, setrlimit};

/// Each account uses many descriptors (VM devices, network links, sessions).
const WANTED_OPEN_FILES: u64 = 10_240;

/// Raises the soft open-file limit to 10240, or to the hard limit if that is lower.
/// Returns the new soft limit.
pub fn raise_open_file_limit() -> nix::Result<u64> {
    let (soft, hard) = getrlimit(Resource::RLIMIT_NOFILE)?;
    let wanted = WANTED_OPEN_FILES.min(hard);
    if soft >= wanted {
        return Ok(soft);
    }
    setrlimit(Resource::RLIMIT_NOFILE, wanted, hard)?;
    Ok(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raises_the_soft_limit() {
        let limit = raise_open_file_limit().unwrap();
        let (soft, _) = getrlimit(Resource::RLIMIT_NOFILE).unwrap();
        assert_eq!(soft, limit);
        assert!(soft >= 256);
    }
}
