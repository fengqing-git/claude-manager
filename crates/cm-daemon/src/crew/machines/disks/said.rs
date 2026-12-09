//! The disks a machine's status command reports, `"disks":[{"name","freeBytes","totalBytes"}]`:
//! untrusted and bounded like the rest of what it prints. A disk not told that way is left out on
//! its own, so that a slip in it never hides the machine's builds.

use cm_proto::{CrewDisk, MAX_CREW_DISKS};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::low::is_low;

const MAX_NAME_CHARS: usize = 100;

/// A machine's `disks`, as the command printed them.
#[derive(Default)]
pub(in crate::crew::machines) struct Said(Vec<Value>);

impl<'de> Deserialize<'de> for Said {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Value::deserialize(deserializer)? {
            Value::Array(disks) => Self(disks),
            _ => Self::default(),
        })
    }
}

impl Said {
    /// The disks told well, each name once: the first one told of it counts.
    pub(in crate::crew::machines) fn disks(&self) -> Vec<CrewDisk> {
        let mut disks: Vec<CrewDisk> = Vec::new();
        for disk in self.0.iter().filter_map(disk) {
            if disks.len() == MAX_CREW_DISKS {
                break;
            }
            if !disks.iter().any(|kept| kept.name == disk.name) {
                disks.push(disk);
            }
        }
        disks
    }
}

fn disk(said: &Value) -> Option<CrewDisk> {
    let name = crate::team::stream::clean(said.get("name")?.as_str()?, MAX_NAME_CHARS);
    if name.trim().is_empty() {
        return None;
    }
    let free = bytes(said.get("freeBytes")?)?;
    // A size smaller than what is free is no size.
    let total = said
        .get("totalBytes")
        .and_then(bytes)
        .filter(|total| *total > 0 && *total >= free);
    Some(CrewDisk {
        name,
        path: None,
        free_bytes: free,
        total_bytes: total,
        has_project: false,
        is_network: false,
        is_low: is_low(free, total),
    })
}

/// A count of bytes: a number of at least zero, a fraction cut off.
fn bytes(said: &Value) -> Option<u64> {
    said.as_u64().or_else(|| {
        let number = said.as_f64()?;
        (number.is_finite() && number >= 0.0).then_some(number as u64)
    })
}
