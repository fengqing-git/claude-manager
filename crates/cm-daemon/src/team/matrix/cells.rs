//! Which cells a goal's final acceptance runs (`docs/team-dispatch.md`〈總驗收怎麼跑〉): the
//! matrix's cells in order, then the project's final checks no cell names, each on its own
//! platform. The matrix only adds: 監工 cannot take the person's final checks away.

use std::collections::BTreeSet;

use cm_proto::{TaskPlatform, TeamCheckDef, TeamCheckWhen, TeamMatrixCell, WorkPlatform};

use crate::team::checks::list::{self, Check};

/// One cell to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Planned {
    pub(in crate::team) platform: WorkPlatform,
    pub(in crate::team) id: String,
    /// `None`: the project's list no longer has it.
    pub(in crate::team) check: Option<Check>,
}

/// The cells with `matrix`, in the order their results are kept: the matrix's, then the
/// project's final checks as phase 2 picks them (those marked `final`, else those marked
/// `task`), each on its own platform (Linux, the git account's, for one that names none) unless
/// a cell names it there already. A final check this computer cannot run (`runnable`) is left
/// out, as phase 2 holds nothing against one that did not run. The matrix only adds: no cell
/// takes a final check of the person's away. `None` without a matrix: the final acceptance is
/// phase 2's.
pub(in crate::team) fn effective(
    list: &[TeamCheckDef],
    matrix: &[TeamMatrixCell],
    runnable: &[WorkPlatform],
) -> Option<Vec<Planned>> {
    if matrix.is_empty() {
        return None;
    }
    let mut planned: Vec<Planned> = matrix
        .iter()
        .map(|cell| Planned {
            platform: cell.platform,
            id: cell.check.clone(),
            check: list
                .iter()
                .find(|def| def.id == cell.check)
                .map(Check::from),
        })
        .collect();
    for check in list::for_site(list, TeamCheckWhen::Final) {
        let platform = check.platform.unwrap_or(WorkPlatform::Linux);
        let is_named = matrix
            .iter()
            .any(|cell| cell.platform == platform && cell.check == check.id);
        if is_named || !runnable.contains(&platform) {
            continue;
        }
        planned.push(Planned {
            platform,
            id: check.id.clone(),
            check: Some(check),
        });
    }
    Some(planned)
}

/// The platforms a goal's final acceptance checks the end result on: its cells', or without a
/// matrix those of phase 2's final checks (Linux for a check that names no platform); a check
/// this computer cannot run covers nothing.
pub(in crate::team) fn covered(
    list: &[TeamCheckDef],
    matrix: &[TeamMatrixCell],
    runnable: &[WorkPlatform],
) -> BTreeSet<WorkPlatform> {
    match effective(list, matrix, runnable) {
        Some(planned) => planned
            .iter()
            .filter(|cell| cell.check.is_some())
            .map(|cell| cell.platform)
            .filter(|platform| runnable.contains(platform))
            .collect(),
        None => list::for_site(list, TeamCheckWhen::Final)
            .iter()
            .map(|check| check.platform.unwrap_or(WorkPlatform::Linux))
            .filter(|platform| runnable.contains(platform))
            .collect(),
    }
}

/// The platforms a task's result must work on: none for `any`, both for `linux_and_mac`.
pub(in crate::team) fn platforms_of(platform: TaskPlatform) -> &'static [WorkPlatform] {
    match platform {
        TaskPlatform::Any => &[],
        TaskPlatform::Linux => &[WorkPlatform::Linux],
        TaskPlatform::Mac => &[WorkPlatform::Mac],
        TaskPlatform::Windows => &[WorkPlatform::Windows],
        TaskPlatform::LinuxAndMac => &[WorkPlatform::Linux, WorkPlatform::Mac],
    }
}

/// The task platform of one platform, for a debugging task of a cell that failed there.
pub(in crate::team) fn task_platform(platform: WorkPlatform) -> TaskPlatform {
    match platform {
        WorkPlatform::Linux => TaskPlatform::Linux,
        WorkPlatform::Mac => TaskPlatform::Mac,
        WorkPlatform::Windows => TaskPlatform::Windows,
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn def(id: &str, platform: Option<WorkPlatform>, when: &[TeamCheckWhen]) -> TeamCheckDef {
        TeamCheckDef {
            id: id.into(),
            name: None,
            command: format!("just {id}"),
            timeout_minutes: 3,
            platform,
            when: when.to_vec(),
        }
    }

    fn cell(platform: WorkPlatform, check: &str) -> TeamMatrixCell {
        TeamMatrixCell {
            platform,
            check: check.into(),
        }
    }

    fn shown(planned: &[Planned]) -> Vec<(WorkPlatform, &str, bool)> {
        planned
            .iter()
            .map(|cell| (cell.platform, cell.id.as_str(), cell.check.is_some()))
            .collect()
    }

    const HERE: [WorkPlatform; 2] = [WorkPlatform::Linux, WorkPlatform::Mac];

    #[test]
    fn the_matrix_adds_to_the_projects_final_checks() {
        use TeamCheckWhen::{Final, Merge, Task};
        use WorkPlatform::{Linux, Mac};
        let list = [
            def("unit", None, &[Task]),
            def("lint", None, &[Final]),
            def("e2e", None, &[Merge, Final]),
            def("e2e-mac", Some(Mac), &[Final]),
        ];
        assert_eq!(effective(&list, &[], &HERE), None, "no matrix: phase 2's");
        let planned = effective(
            &list,
            &[cell(Mac, "e2e"), cell(Linux, "unit"), cell(Linux, "gone")],
            &HERE,
        )
        .unwrap();
        assert_eq!(
            shown(&planned),
            [
                (Mac, "e2e", true),
                (Linux, "unit", true),
                (Linux, "gone", false),
                (Linux, "lint", true),
                (Linux, "e2e", true),
                (Mac, "e2e-mac", true),
            ],
            "e2e on Mac does not take the person's e2e on Linux away"
        );
        assert_eq!(planned[0].check.as_ref().unwrap().command, "just e2e");
        assert_eq!(
            planned[0].check.as_ref().unwrap().limit,
            std::time::Duration::from_secs(180)
        );
        let named = effective(&list, &[cell(Linux, "lint")], &HERE).unwrap();
        assert_eq!(
            shown(&named),
            [
                (Linux, "lint", true),
                (Linux, "e2e", true),
                (Mac, "e2e-mac", true)
            ],
            "a cell naming a final check where it runs anyway runs it once"
        );
    }

    #[test]
    fn a_project_without_a_final_check_keeps_its_task_checks_at_the_end() {
        use WorkPlatform::{Linux, Mac};
        // As migration 0061 left every project: one check, `default`, marked task.
        let list = [def("default", None, &[TeamCheckWhen::Task])];
        let planned = effective(&list, &[cell(Mac, "default")], &HERE).unwrap();
        assert_eq!(
            shown(&planned),
            [(Mac, "default", true), (Linux, "default", true)]
        );
        assert_eq!(
            covered(&list, &[cell(Mac, "default")], &HERE),
            BTreeSet::from([Linux, Mac])
        );
    }

    #[test]
    fn a_final_check_this_computer_cannot_run_is_left_out() {
        use TeamCheckWhen::Final;
        use WorkPlatform::{Linux, Windows};
        let list = [
            def("unit", None, &[Final]),
            def("installer", Some(Windows), &[Final]),
        ];
        let planned = effective(&list, &[cell(Linux, "unit")], &HERE).unwrap();
        assert_eq!(shown(&planned), [(Linux, "unit", true)]);
        assert_eq!(
            covered(&list, &[], &HERE),
            BTreeSet::from([Linux]),
            "it checks nothing here"
        );
    }

    #[test]
    fn covered_platforms_are_what_the_end_checks() {
        use TeamCheckWhen::{Final, Task};
        use WorkPlatform::{Linux, Mac};
        let list = [def("unit", None, &[Task]), def("ui", Some(Mac), &[Task])];
        assert_eq!(
            covered(&list, &[], &HERE),
            BTreeSet::from([Linux, Mac]),
            "no final check: those marked task"
        );
        assert!(covered(&[], &[], &HERE).is_empty());
        let list = [def("unit", None, &[Task]), def("lint", None, &[Final])];
        assert_eq!(covered(&list, &[], &HERE), BTreeSet::from([Linux]));
        assert_eq!(
            covered(&list, &[cell(Mac, "unit"), cell(Linux, "gone")], &HERE),
            BTreeSet::from([Linux, Mac]),
            "Linux from lint; a check that is gone covers nothing"
        );
    }

    #[test]
    fn a_task_platform_names_the_platforms_it_must_work_on() {
        assert!(platforms_of(TaskPlatform::Any).is_empty());
        assert_eq!(
            platforms_of(TaskPlatform::LinuxAndMac),
            [WorkPlatform::Linux, WorkPlatform::Mac]
        );
        for platform in [
            WorkPlatform::Linux,
            WorkPlatform::Mac,
            WorkPlatform::Windows,
        ] {
            assert_eq!(platforms_of(task_platform(platform)), [platform]);
        }
    }
}
