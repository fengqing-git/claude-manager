//! What dispatch says about a task of a role, as a scheduling pass reads it
//! (`docs/team-dispatch.md`〈挑人〉): its kind, size, engine and platform, the step that placed it, and
//! the person's pin or choice of member; and how long the waits dispatch keeps in memory last.

use cm_proto::{TeamFallbackStep, TeamMemberName, TeamPlacement};

use super::super::board::Entry;
use super::plan::WorkerKey;

/// How long a task waits for a member able to do its kind while others are free
/// (`docs/team-dispatch.md`〈預設決定〉3).
pub(in crate::team) const CAPABLE_WAIT: std::time::Duration =
    std::time::Duration::from_secs(20 * 60);
/// How long a task lent to a role waits there without starting before it is routed again.
pub(in crate::team) const BORROWED_WAIT: std::time::Duration =
    std::time::Duration::from_secs(30 * 60);
/// How long a task stays in a role with nobody who could take it before it is routed again.
pub(in crate::team) const REROUTE_AFTER: std::time::Duration =
    std::time::Duration::from_secs(cm_proto::REROUTE_AFTER_MINUTES as u64 * 60);

/// What dispatch says about a task of a role, as the scheduler reads it.
#[derive(Debug, Clone, Default)]
pub(in crate::team) struct Said {
    /// Its kind, or the one it was routed by.
    pub(in crate::team) kind: Option<cm_proto::WorkKind>,
    pub(in crate::team) size: cm_proto::TaskSize,
    pub(in crate::team) engine: Option<cm_proto::WorkerEngine>,
    /// The platform it must work on (`docs/team-dispatch.md`〈平台〉).
    pub(in crate::team) platform: cm_proto::TaskPlatform,
    pub(in crate::team) step: Option<TeamFallbackStep>,
    /// The member the person pinned it to.
    pub(in crate::team) pinned: Option<TeamMemberName>,
    /// The member the person handed it to without pinning it, until it next starts.
    pub(in crate::team) preferred: Option<WorkerKey>,
}

impl Said {
    pub(in crate::team) fn of(entry: &Entry) -> Self {
        let place = entry.job.place.as_ref();
        let work = place.and_then(|place| place.work.as_ref());
        let placement = place.and_then(|place| place.placement.as_ref());
        let pinned = placement
            .filter(|placement| placement.is_pinned)
            .and_then(|placement| placement.worker.clone());
        let preferred = placement
            .filter(|placement| {
                placement.step == TeamFallbackStep::Owner
                    && !placement.is_pinned
                    && entry
                        .job
                        .run_started_at
                        .is_none_or(|started| started < placement.at)
            })
            .and_then(|placement| placement.worker.as_ref())
            .map(|worker| WorkerKey::from(&worker.worker));
        Self {
            kind: work
                .and_then(|work| work.kind)
                .or_else(|| placement.and_then(|placement| placement.kind)),
            size: work.and_then(|work| work.size).unwrap_or_default(),
            engine: work.and_then(|work| work.engine),
            platform: work.and_then(|work| work.platform).unwrap_or_default(),
            step: placement.map(|placement| placement.step),
            pinned,
            preferred,
        }
    }

    /// What it needs of its member: the engine it asks for, and its platform unless the person
    /// placed or pinned it (theirs to decide, `docs/team-dispatch.md`〈平台〉).
    pub(in crate::team) fn needs(&self) -> super::super::dispatch::profile::Needs {
        super::super::dispatch::profile::Needs {
            engine: self.engine,
            platform: if self.may_reroute() {
                self.platform
            } else {
                cm_proto::TaskPlatform::Any
            },
        }
    }

    /// Whether Claude Manager may move it to another role on its own: not when the person
    /// placed or pinned it.
    pub(in crate::team) fn may_reroute(&self) -> bool {
        self.pinned.is_none() && self.step != Some(TeamFallbackStep::Owner)
    }
}

pub(in crate::team) fn placement_mut(entry: &mut Entry) -> Option<&mut TeamPlacement> {
    entry
        .job
        .place
        .as_mut()
        .and_then(|place| place.placement.as_mut())
}

/// Whether a task waits in a role it was lent to (`docs/team-dispatch.md`〈借調〉).
pub(in crate::team) fn is_borrowed(entry: &Entry) -> bool {
    entry
        .job
        .place
        .as_ref()
        .and_then(|place| place.placement.as_ref())
        .is_some_and(|placement| placement.step == TeamFallbackStep::Borrowed)
}

/// The member a task is pinned to, if it is.
pub(in crate::team) fn pinned_member(entry: &Entry) -> Option<TeamMemberName> {
    Said::of(entry).pinned
}
