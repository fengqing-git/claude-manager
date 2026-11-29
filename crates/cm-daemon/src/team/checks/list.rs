//! A project's list of checks (驗收清單, `docs/team-dispatch.md`〈任務驗收從允許清單挑〉): only the
//! person writes it; a task names checks by id, and each runs where its platform says.

use std::time::Duration;

use cm_proto::{TeamCheckDef, TeamCheckWhen, WorkPlatform};

use super::super::Team;

/// One check to run: its id, command and time limit, and where it must run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Check {
    pub(in crate::team) id: String,
    pub(in crate::team) command: String,
    pub(in crate::team) limit: Duration,
    pub(in crate::team) platform: Option<WorkPlatform>,
}

impl From<&TeamCheckDef> for Check {
    fn from(def: &TeamCheckDef) -> Self {
        Self {
            id: def.id.clone(),
            command: def.command.clone(),
            limit: Duration::from_secs(u64::from(def.timeout_minutes.max(1)) * 60),
            platform: def.platform,
        }
    }
}

/// One check a task's report runs, or one it names that the list no longer has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) enum TaskCheck {
    Run(Check),
    Gone(String),
}

/// What runs after a task's report: the checks it names, in its order, whatever their `when`;
/// else the list's checks marked `task`, in the list's order.
pub(in crate::team) fn for_task(list: &[TeamCheckDef], named: &[String]) -> Vec<TaskCheck> {
    if named.is_empty() {
        return list
            .iter()
            .filter(|def| def.when.contains(&TeamCheckWhen::Task))
            .map(|def| TaskCheck::Run(def.into()))
            .collect();
    }
    named
        .iter()
        .map(|id| match list.iter().find(|def| def.id == *id) {
            Some(def) => TaskCheck::Run(def.into()),
            None => TaskCheck::Gone(id.clone()),
        })
        .collect()
}

/// What runs on a goal's integration branch at `when`, in the list's order: for `final`, those
/// marked `task` when none is marked `final`.
pub(in crate::team) fn for_site(list: &[TeamCheckDef], when: TeamCheckWhen) -> Vec<Check> {
    let marked = |wanted: TeamCheckWhen| -> Vec<Check> {
        list.iter()
            .filter(|def| def.when.contains(&wanted))
            .map(Check::from)
            .collect()
    };
    match marked(when) {
        found if !found.is_empty() || when != TeamCheckWhen::Final => found,
        _ => marked(TeamCheckWhen::Task),
    }
}

impl Team {
    /// The project's list of checks, in order; empty when none is set or it cannot be read.
    pub(in crate::team) async fn project_checks(
        &self,
        team: &str,
        folder: &str,
    ) -> Vec<TeamCheckDef> {
        let (id, folder) = (team.to_owned(), folder.to_owned());
        match self
            .store
            .call(move |store| store.team_check_defs(&id, &folder))
            .await
        {
            Ok(records) => records
                .into_iter()
                .filter_map(crate::teams::checks::check_def_view)
                .collect(),
            Err(error) => {
                tracing::warn!(team, code = %error.code, "could not read a project's checks");
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(id: &str, when: &[TeamCheckWhen]) -> TeamCheckDef {
        TeamCheckDef {
            id: id.into(),
            name: None,
            command: format!("just {id}"),
            timeout_minutes: 5,
            platform: None,
            when: when.to_vec(),
        }
    }

    fn ids(checks: &[TaskCheck]) -> Vec<String> {
        checks
            .iter()
            .map(|check| match check {
                TaskCheck::Run(check) => check.id.clone(),
                TaskCheck::Gone(id) => format!("gone:{id}"),
            })
            .collect()
    }

    #[test]
    fn a_task_runs_what_it_names_else_the_task_checks() {
        use TeamCheckWhen::{Final, Merge, Task};
        let list = [
            def("lint", &[Task]),
            def("e2e", &[Merge, Final]),
            def("unit", &[Task, Merge]),
        ];
        assert_eq!(ids(&for_task(&list, &[])), ["lint", "unit"]);
        let named = ["e2e".to_owned(), "gone".to_owned(), "lint".to_owned()];
        assert_eq!(ids(&for_task(&list, &named)), ["e2e", "gone:gone", "lint"]);
        let TaskCheck::Run(check) = &for_task(&list, &[])[0] else {
            unreachable!()
        };
        assert_eq!(check.limit, Duration::from_secs(300));
        assert_eq!(check.command, "just lint");
    }

    #[test]
    fn final_checks_fall_back_to_task_checks() {
        use TeamCheckWhen::{Final, Merge, Task};
        let site = |list: &[TeamCheckDef], when| -> Vec<String> {
            for_site(list, when)
                .into_iter()
                .map(|check| check.id)
                .collect()
        };
        let list = [def("lint", &[Task]), def("unit", &[Task, Merge])];
        assert_eq!(site(&list, Merge), ["unit"]);
        assert_eq!(site(&list, Final), ["lint", "unit"], "none marked final");
        let list = [def("lint", &[Task]), def("e2e", &[Final])];
        assert_eq!(site(&list, Final), ["e2e"]);
        assert!(site(&list, Merge).is_empty(), "no fallback for merge");
        assert!(site(&[], Final).is_empty());
    }
}
