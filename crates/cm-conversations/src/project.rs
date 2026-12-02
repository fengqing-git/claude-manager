//! Whether one library folder belongs to an account, worked out again whenever what it rests on
//! has changed: an answer stands only for the folder as it was, and for a while.

use std::io;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::records::{Records, Source, Stamp};
use crate::{Hidden, Judge, Rules, Verdict};

/// How long an answer stands while the folder has the same entries: the time after which a
/// record written anew, a link or a disk that came or went shows.
pub const RECHECK: Duration = Duration::from_secs(15);
/// The same where only the code could tell and did not: the project's folder may be made next.
const RECHECK_CODE: Duration = Duration::from_secs(2);
/// A disk that notes whole seconds (or two) may not show a change made this soon after.
const COARSE_TIMES: i128 = 2_500_000_000;

/// One library folder. What its records say is kept when the rules change; the answer is not.
#[derive(Debug, Default)]
pub struct Project {
    records: Records,
    held: Option<Held>,
}

#[derive(Debug)]
struct Held {
    verdict: Verdict,
    /// Which of the caller's rules it is by.
    rules: u64,
    stamp: Stamp,
    until: Instant,
}

impl Project {
    /// Whether the folder, named `host_name` and read through `source`, is shown as shared folder
    /// `folder`'s. `generation` changes with `rules`. Blocking, for as long as the folder's new
    /// records take to read.
    pub fn verdict(
        &mut self,
        source: &impl Source,
        (rules, generation): (&Rules, u64),
        (folder, host_name): (usize, &str),
        now: Instant,
    ) -> io::Result<Verdict> {
        // Looked at before the records: what changes meanwhile shows the next time.
        let stamp = source.stamp()?;
        if let Some(held) = &self.held
            && held.rules == generation
            && held.stamp == stamp
            && now < held.until
            && !self.records.has_news(source)?
        {
            return Ok(held.verdict);
        }
        self.held = None;
        let said = self.records.read(source)?;
        let verdict = Judge::new(rules).project(folder, host_name, &said);
        if !is_recent_and_coarse(&stamp) {
            let until = now
                + match verdict {
                    Verdict::Hidden(Hidden::Unproven) => RECHECK_CODE,
                    _ => RECHECK,
                };
            self.held = Some(Held {
                verdict,
                rules: generation,
                stamp,
                until,
            });
        }
        Ok(verdict)
    }

    /// How many records are kept in memory.
    pub fn records(&self) -> usize {
        self.records.len()
    }
}

fn is_recent_and_coarse(stamp: &Stamp) -> bool {
    if stamp.modified % 1_000_000_000 != 0 {
        return false;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i128::try_from(since.as_nanos()).unwrap_or(0));
    (now - stamp.modified).abs() < COARSE_TIMES
}

#[cfg(test)]
#[path = "project_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
