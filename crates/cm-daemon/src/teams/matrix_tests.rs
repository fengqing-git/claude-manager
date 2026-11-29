use cm_model::InstanceId;
use cm_proto::{
    CostTier, ProfileClass, TeamCheckWhen, TeamMemberRef, TeamWorkerProfile, WorkerEngine,
};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::*;

fn check(id: &str, platform: Option<WorkPlatform>) -> TeamCheckDef {
    TeamCheckDef {
        id: id.to_owned(),
        name: None,
        command: "just test".to_owned(),
        timeout_minutes: 10,
        platform,
        when: vec![TeamCheckWhen::Final],
    }
}

fn cell(platform: WorkPlatform, check: &str) -> TeamMatrixCell {
    TeamMatrixCell {
        platform,
        check: check.to_owned(),
    }
}

fn refusal(
    cells: &[TeamMatrixCell],
    served: Option<&BTreeSet<WorkPlatform>>,
) -> (Option<usize>, CellReason) {
    let list = [
        check("unit", None),
        check("e2e", None),
        check("e2e-mac", Some(WorkPlatform::Mac)),
    ];
    let runnable = [WorkPlatform::Linux, WorkPlatform::Mac];
    let refused = checked_cells(cells, &list, &runnable, served).unwrap_err();
    (refused.index, refused.reason)
}

#[test]
fn cells_come_from_the_projects_list_on_platforms_that_can_run_them() {
    use WorkPlatform::{Linux, Mac, Windows};
    let list = [check("unit", None), check("e2e-mac", Some(Mac))];
    let both = BTreeSet::from([Linux, Mac]);
    assert!(
        checked_cells(
            &[cell(Linux, "unit"), cell(Mac, "unit"), cell(Mac, "e2e-mac")],
            &list,
            &[Linux, Mac],
            Some(&both),
        )
        .is_ok()
    );
    assert!(checked_cells(&[], &list, &[Linux, Mac], Some(&both)).is_ok());

    let many: Vec<_> = (0..17).map(|_| cell(Linux, "unit")).collect();
    assert_eq!(refusal(&many, None), (None, CellReason::TooMany));
    assert_eq!(
        refusal(&[cell(Linux, "unit"), cell(Linux, "Unit!")], None),
        (Some(1), CellReason::BadId)
    );
    assert_eq!(
        refusal(&[cell(Linux, "lint")], None),
        (Some(0), CellReason::UnknownCheck)
    );
    assert_eq!(
        refusal(
            &[cell(Mac, "unit"), cell(Linux, "unit"), cell(Mac, "unit")],
            None
        ),
        (Some(2), CellReason::Repeated)
    );
    assert_eq!(
        refusal(&[cell(Linux, "e2e-mac")], None),
        (Some(0), CellReason::PlatformMismatch)
    );
    assert_eq!(
        refusal(&[cell(Windows, "unit")], None),
        (Some(0), CellReason::PlatformUnavailable)
    );
    let linux_only = BTreeSet::from([Linux]);
    assert_eq!(
        refusal(&[cell(Linux, "unit"), cell(Mac, "e2e")], Some(&linux_only)),
        (Some(1), CellReason::NoMemberForPlatform),
        "監工 is held to what its team can build and test on"
    );
    assert!(
        checked_cells(&[cell(Mac, "e2e-mac")], &list, &[Linux, Mac], None).is_ok(),
        "the person is not"
    );

    let error = CellRefusal {
        index: Some(1),
        reason: CellReason::Repeated,
        message: "cell 2: linux / unit is named twice".to_owned(),
    }
    .api_error();
    assert_eq!(error.params["field"], "cells");
    assert_eq!(error.params["index"], "1");
    assert_eq!(error.params["reason"], "repeated");
}

fn profile(worker: TeamMemberRef, platforms: Vec<WorkPlatform>) -> TeamWorkerProfile {
    TeamWorkerProfile {
        worker,
        name: "x".to_owned(),
        engine: WorkerEngine::Claude,
        class: ProfileClass::ClaudeOpus,
        strengths: Vec::new(),
        cost: CostTier::High,
        runs_on: platforms[0],
        platforms,
        custom: None,
    }
}

#[test]
fn a_team_serves_the_platforms_its_members_build_on_but_not_its_leads() {
    let lead = InstanceId::generate();
    let builder = InstanceId::generate();
    let team: Team = serde_json::from_value(serde_json::json!({
        "id": "gaaaaa",
        "name": "Editor",
        "folders": [],
        "rules": {"fiveHourSwitches": false, "failuresSwitch": true, "failuresBeforeSwitch": 3},
        "factoryRunning": true,
        "roles": [
            {"id": "lead", "preset": "lead", "name": "監工", "duty": "d",
             "avatar": {"kind": "text", "text": "監", "color": "amber"},
             "members": [{"worker": {"account": lead.to_string()}, "name": "Lead",
                          "concurrency": 1, "running": 0}]},
            {"id": "coding", "preset": "coding", "name": "Coding", "duty": "d",
             "avatar": {"kind": "text", "text": "程", "color": "blue"},
             "members": [{"worker": {"account": builder.to_string()}, "name": "Builder",
                          "concurrency": 1, "running": 0}]},
        ],
        "createdAt": "2027-01-15T08:00:00Z",
        "updatedAt": "2027-01-15T08:00:00Z",
    }))
    .unwrap();
    let profiles = [
        profile(
            TeamMemberRef::Account(lead),
            vec![WorkPlatform::Linux, WorkPlatform::Windows],
        ),
        profile(
            TeamMemberRef::Account(builder),
            vec![WorkPlatform::Linux, WorkPlatform::Mac],
        ),
    ];
    assert_eq!(
        served_platforms(&team, &profiles),
        BTreeSet::from([WorkPlatform::Linux, WorkPlatform::Mac])
    );
}

#[test]
fn a_matrix_reads_as_kept_and_leaves_out_words_it_does_not_know() {
    let at = Timestamp::from_second(1_800_000_000).unwrap();
    let result = |platform: &str, outcome: &str| TeamMatrixResultRecord {
        platform: platform.to_owned(),
        check: "unit".to_owned(),
        outcome: outcome.to_owned(),
        exit_code: Some(0),
        output: String::new(),
        commit: "c".repeat(40),
        started_at: at,
        ended_at: at,
    };
    let view = matrix_view(TeamGoalMatrixRecord {
        team: "gaaaaa".to_owned(),
        goal: "oaaaaa".to_owned(),
        cells: vec![
            TeamMatrixCellRecord {
                platform: "linux".to_owned(),
                check: "unit".to_owned(),
            },
            TeamMatrixCellRecord {
                platform: "plan9".to_owned(),
                check: "unit".to_owned(),
            },
        ],
        set_by: Some("leader".to_owned()),
        updated_at: Some(at),
        results: vec![result("linux", "passed"), result("linux", "flaky")],
    });
    assert_eq!(view.cells, [cell(WorkPlatform::Linux, "unit")]);
    assert_eq!(view.set_by, Some(cm_proto::TeamSpeaker::Leader));
    assert_eq!(view.results.len(), 1);
    assert_eq!(stored_result(&view.results[0]), result("linux", "passed"));
    assert_eq!(
        stored_cells(&view.cells),
        [TeamMatrixCellRecord {
            platform: "linux".to_owned(),
            check: "unit".to_owned(),
        }]
    );
}
