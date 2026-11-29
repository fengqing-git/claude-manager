//! What an account's Linux costs this computer, as a phone is told it (`account.detail`): the
//! daemon's own reading (`instance.usage`), with a size it does not know left out rather than
//! said as 0.

use cm_chat_proto::Timestamp;
use cm_proto::InstanceUsage;
use cm_remote::api::AccountResources;

pub(super) fn of(usage: &InstanceUsage, measured_at: Timestamp) -> AccountResources {
    AccountResources {
        cpu_millicores: usage.cpu_cores.and_then(millicores),
        cpus: known(usage.cpus),
        memory: usage.memory,
        memory_limit: known(usage.memory_limit),
        disk_used: usage.disk_used,
        disk_size: known(usage.disk_size),
        measured_at,
    }
}

/// A size of 0 is one the daemon could not read: no Linux has none.
fn known<T: Default + PartialEq>(size: T) -> Option<T> {
    (size != T::default()).then_some(size)
}

fn millicores(cores: f64) -> Option<u32> {
    let millicores = (cores * 1000.0).round();
    // Checked to fit just before, so the cast neither truncates nor wraps.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (millicores.is_finite() && (0.0..=f64::from(u32::MAX)).contains(&millicores))
        .then_some(millicores as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(cpus: u32, memory_limit: u64, disk_size: u64) -> InstanceUsage {
        InstanceUsage {
            cpu_cores: Some(0.48),
            cpus,
            memory: None,
            memory_limit,
            disk_read: None,
            disk_write: None,
            disk_used: Some(1 << 30),
            disk_size,
            linux: None,
        }
    }

    #[test]
    fn a_size_not_known_is_left_out() {
        let at = Timestamp::UNIX_EPOCH;
        let read = of(&usage(4, 8 << 30, 64 << 30), at);
        assert_eq!(read.cpus, Some(4));
        assert_eq!(read.memory_limit, Some(8 << 30));
        assert_eq!(read.disk_size, Some(64 << 30));
        assert_eq!(read.cpu_millicores, Some(480));
        let unknown = of(&usage(0, 0, 0), at);
        assert_eq!(
            (unknown.cpus, unknown.memory_limit, unknown.disk_size),
            (None, None, None)
        );
        let json = serde_json::to_value(unknown).unwrap();
        for field in ["cpus", "memoryLimit", "diskSize", "memory"] {
            assert!(json.get(field).is_none(), "{field}: {json}");
        }
    }
}
