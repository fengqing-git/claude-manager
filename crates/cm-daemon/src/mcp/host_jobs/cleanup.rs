//! Stops what a connection left running when cm-hostctl could not, and forgets old records.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;

use super::alive::{Alive, ByGroup};
use super::record::{End, Record, RecordKind, record_path, records, remove_record, write_json};
use super::state::describe;
use super::types::{HostJob, HostJobKind, HostJobState};
use super::{Folder, HostJobs, STOP_GRACE, now_ms};

/// How long an ended job stays listed.
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

impl HostJobs {
    pub(super) fn close_now(&self, id: &str, folder: &Path) {
        // Still counted as open meanwhile, so nothing reads as lost before its end is noted.
        end_leftovers(folder, true);
        self.lock().open.remove(id);
        self.forget_if_empty(id, folder);
    }

    /// After a daemon restart: ends the connections of the run before, which never closed, and
    /// drops the records that are old. Done once; what reads jobs waits for it.
    pub(crate) async fn recover(self: &Arc<Self>) {
        self.recovered
            .get_or_init(|| async {
                self.blocking(|jobs| {
                    for folder in jobs.folders() {
                        if !jobs.lock().open.contains_key(&folder.connection) {
                            end_leftovers(&folder.path, false);
                            jobs.forget_if_empty(&folder.connection, &folder.path);
                        }
                    }
                    // Looking forgets what ended long ago.
                    jobs.scan();
                    #[cfg(unix)]
                    jobs.follow_own_left();
                })
                .await;
            })
            .await;
    }

    /// Everything was erased: what was kept of ended commands goes. What still runs stays
    /// recorded, so that it can still be ended with its connection.
    pub(crate) async fn forget_ended(self: &Arc<Self>) {
        self.recover().await;
        self.blocking(|jobs| {
            for folder in jobs.folders() {
                let (is_open, owner) = jobs.surroundings(&folder);
                for (name, record) in records(&folder.path) {
                    let around = jobs.around(&folder, is_open, owner.as_ref());
                    let job = describe(&around, &name, &record);
                    if !job.is_active() {
                        jobs.forget_record(&folder, &name, &record);
                    }
                }
                if !is_open {
                    jobs.forget_if_empty(&folder.connection, &folder.path);
                }
            }
        })
        .await;
    }

    /// Forgets a record, and with one of the daemon's own commands its log.
    pub(super) fn forget_record(&self, folder: &Folder, name: &str, record: &Record) {
        remove_record(&folder.path, name);
        if folder.instance.is_none()
            && let Some(own) = &self.own
        {
            super::own::remove_log(own, record);
        }
    }

    /// Removes the folder of an ended connection that has no records left.
    pub(super) fn forget_if_empty(&self, id: &str, folder: &Path) {
        // Held while removing, so a folder just made for a connection stays.
        let live = self.lock();
        if !live.open.contains_key(id)
            && records(folder).is_empty()
            && let Err(error) = fs::remove_dir_all(folder)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!(%error, "could not remove an old jobs folder");
        }
    }
}

/// Does what cm-hostctl does when its connection ends, for one that ended without doing it.
fn end_leftovers(folder: &Path, by_group: bool) {
    for (name, mut record) in records(folder) {
        if record.kind == RecordKind::Detached {
            continue;
        }
        // What left the group of a command that ended by itself meant to.
        let marks = if record.end.is_none() {
            record.descendants.as_slice()
        } else {
            &[]
        };
        let by_group = if by_group && !record.group_gone {
            ByGroup::Whole
        } else {
            ByGroup::No
        };
        let alive = Alive::of(record.pid, record.start_us, marks, by_group);
        let is_over = alive.is_empty() || alive.end(STOP_GRACE);
        if !is_over {
            tracing::warn!(pid = record.pid, "part of a host job did not stop");
        }
        if record.kind == RecordKind::Run {
            remove_record(folder, &name);
            continue;
        }
        let is_news = record.end.is_none() || (is_over && !record.group_gone);
        record.group_gone |= is_over;
        record.end.get_or_insert_with(|| End {
            ended_ms: now_ms(),
            code: None,
            signal: None,
            by_connection: true,
        });
        if is_news && let Err(error) = write_json(&record_path(folder, &name), &record) {
            tracing::warn!(%error, "could not record how a host job ended");
        }
    }
}

/// Whether nothing needs to be kept of an ended command any more.
pub(super) fn is_expired(job: &HostJob, now: Timestamp) -> bool {
    if job.state == HostJobState::Running || job.is_lingering {
        return false;
    }
    let since = job.ended_at.unwrap_or(job.started_at);
    job.kind == HostJobKind::Run
        || now.as_second().saturating_sub(since.as_second())
            > i64::try_from(KEEP.as_secs()).unwrap_or(i64::MAX)
}
