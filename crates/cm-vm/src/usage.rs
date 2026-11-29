//! What a running VM costs this computer: the host processes that run it, and what its root
//! disk has read and written so far. Read only when someone asks; nothing samples it.

use serde_json::Value;

/// The root disk's id on QEMU's command line (`-drive if=none,id=root`).
const ROOT_DRIVE: &str = "root";
/// More block devices than a VM has: firmware, variables, root disk, seed.
const MAX_DEVICES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmUsage {
    /// The host processes that run the VM (QEMU, and on macOS its helper), as recorded when
    /// they were found. Whoever reads their figures checks they are still those processes.
    pub processes: Vec<cm_platform::ProcessIdentity>,
    /// `None` when the hypervisor could not say.
    pub disk: Option<DiskCounters>,
}

/// What Linux read from and wrote to its root disk since the VM started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskCounters {
    pub read_bytes: u64,
    pub written_bytes: u64,
}

/// The root disk's counters in a `query-blockstats` reply, which comes from QEMU and is read as
/// untrusted: other devices are ignored, and so is anything that is not a plain counter.
pub(crate) fn root_disk_counters(reply: &Value) -> Option<DiskCounters> {
    let root = reply
        .as_array()?
        .iter()
        .take(MAX_DEVICES)
        .find(|device| is_root(device))?;
    let stats = root.get("stats")?;
    Some(DiskCounters {
        read_bytes: stats.get("rd_bytes")?.as_u64()?,
        written_bytes: stats.get("wr_bytes")?.as_u64()?,
    })
}

fn is_root(device: &Value) -> bool {
    ["device", "qdev"]
        .into_iter()
        .any(|key| device.get(key).and_then(Value::as_str) == Some(ROOT_DRIVE))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn device(name: &str, read: Value, written: Value) -> Value {
        json!({
            "device": name,
            "qdev": "/machine/peripheral-anon/device[1]/virtio-backend",
            "node-name": "#block123",
            "stats": {"rd_bytes": read, "wr_bytes": written, "rd_operations": 4},
            "parent": {"stats": {"rd_bytes": 1, "wr_bytes": 1}},
        })
    }

    #[test]
    fn reads_the_root_disk_and_ignores_the_others() {
        let reply = json!([
            device("pflash0", json!(9), json!(9)),
            device("seed", json!(77), json!(0)),
            device("root", json!(1_048_576), json!(4096)),
        ]);
        assert_eq!(
            root_disk_counters(&reply),
            Some(DiskCounters {
                read_bytes: 1_048_576,
                written_bytes: 4096,
            })
        );
    }

    #[test]
    fn a_root_named_by_its_device_id_counts_too() {
        let reply =
            json!([{"device": "", "qdev": "root", "stats": {"rd_bytes": 5, "wr_bytes": 6}}]);
        assert_eq!(
            root_disk_counters(&reply),
            Some(DiskCounters {
                read_bytes: 5,
                written_bytes: 6,
            })
        );
    }

    #[test]
    fn anything_but_plain_counters_is_no_reading() {
        for reply in [
            json!({}),
            json!([]),
            json!([device("seed", json!(1), json!(1))]),
            json!([device("root", json!(-1), json!(1))]),
            json!([device("root", json!(1.5), json!(1))]),
            json!([device("root", json!("1"), json!(1))]),
            json!([{"device": "root"}]),
            json!([{"device": "root", "stats": {"rd_bytes": 1}}]),
        ] {
            assert_eq!(root_disk_counters(&reply), None, "{reply}");
        }
    }

    #[test]
    fn looks_no_further_than_a_bounded_list() {
        let mut devices = vec![device("other", json!(1), json!(1)); MAX_DEVICES];
        devices.push(device("root", json!(1), json!(1)));
        assert_eq!(root_disk_counters(&Value::Array(devices)), None);
    }
}
