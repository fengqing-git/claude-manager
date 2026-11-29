//! What 監工 says about a task's work in `create_tasks`, `delegate` and `update_task`: kind,
//! size, platform, areas, engine, checks, estimate, the tasks it never conflicts with and its
//! milestone, as one description (`TeamWork`, `docs/team-dispatch.md`〈任務描述〉).

use cm_proto::{TaskPlatform, TaskSize, TeamWork, WorkKind, WorkerEngine};

/// The description fields one call gives; each `None` where it gave nothing.
#[derive(Debug, Default)]
pub(in crate::team) struct GivenWork {
    pub(in crate::team) kind: Option<WorkKind>,
    pub(in crate::team) size: Option<TaskSize>,
    pub(in crate::team) platform: Option<TaskPlatform>,
    pub(in crate::team) areas: Option<Vec<String>>,
    pub(in crate::team) engine: Option<WorkerEngine>,
    pub(in crate::team) checks: Option<Vec<String>>,
    pub(in crate::team) estimate_minutes: Option<u32>,
    pub(in crate::team) no_conflict_with: Option<Vec<String>>,
    /// An empty one removes it.
    pub(in crate::team) milestone: Option<String>,
}

impl GivenWork {
    pub(in crate::team) fn is_empty(&self) -> bool {
        self.kind.is_none()
            && self.size.is_none()
            && self.platform.is_none()
            && self.areas.is_none()
            && self.engine.is_none()
            && self.checks.is_none()
            && self.estimate_minutes.is_none()
            && self.no_conflict_with.is_none()
            && self.milestone.is_none()
    }

    /// A new task's description; `None` when the call gave none.
    pub(in crate::team) fn new_work(self) -> Option<TeamWork> {
        (!self.is_empty()).then(|| self.over(None))
    }

    /// `current` with what the call gave in place of what it had; an empty list of areas or
    /// checks removes them.
    pub(in crate::team) fn over(self, current: Option<TeamWork>) -> TeamWork {
        let mut work = current.unwrap_or_default();
        if let Some(kind) = self.kind {
            work.kind = Some(kind);
        }
        if let Some(size) = self.size {
            work.size = Some(size);
        }
        if let Some(platform) = self.platform {
            work.platform = Some(platform);
        }
        if let Some(areas) = self.areas {
            work.areas = areas;
        }
        if let Some(engine) = self.engine {
            work.engine = Some(engine);
        }
        if let Some(checks) = self.checks {
            work.checks = checks;
        }
        if let Some(minutes) = self.estimate_minutes {
            work.estimate_minutes = Some(minutes);
        }
        if let Some(named) = self.no_conflict_with {
            work.no_conflict_with = named;
        }
        if let Some(milestone) = self.milestone {
            work.milestone = (!milestone.trim().is_empty()).then_some(milestone);
        }
        work
    }
}

/// A list a new task gives: none when it is empty.
pub(in crate::team) fn listed(given: Vec<String>) -> Option<Vec<String>> {
    (!given.is_empty()).then_some(given)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_changes_only_what_it_gives() {
        let current = TeamWork {
            kind: Some(WorkKind::Backend),
            size: Some(TaskSize::Small),
            areas: vec!["src/api".into()],
            checks: vec!["default".into()],
            ..TeamWork::default()
        };
        let kind = GivenWork {
            kind: Some(WorkKind::Algorithm),
            ..GivenWork::default()
        };
        let changed = kind.over(Some(current.clone()));
        assert_eq!(changed.kind, Some(WorkKind::Algorithm));
        assert_eq!(changed.size, Some(TaskSize::Small));
        assert_eq!(changed.areas, ["src/api"]);
        let cleared = GivenWork {
            areas: Some(Vec::new()),
            checks: Some(Vec::new()),
            ..GivenWork::default()
        }
        .over(Some(current));
        assert!(cleared.areas.is_empty() && cleared.checks.is_empty());
        assert_eq!(cleared.kind, Some(WorkKind::Backend));
        assert!(GivenWork::default().is_empty());
        assert_eq!(GivenWork::default().new_work(), None);
        assert_eq!(listed(Vec::new()), None);
    }
}
