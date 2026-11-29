use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::teams::TeamMemberRef;
use crate::teams_integration::TeamMergeState;
use crate::{TeamHistoryEntry, TeamJobPlace};

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

fn codex() -> TeamMemberName {
    TeamMemberName {
        worker: TeamMemberRef::Agent("a0001".into()),
        name: "Codex".into(),
    }
}

fn place(flow: TeamJobFlow) -> TeamJobPlace {
    TeamJobPlace {
        team: "gaaaaa".into(),
        role: Some("coding".into()),
        goal: Some("oaaaaa".into()),
        progress: None,
        handovers: 0,
        is_legacy: false,
        work: None,
        placement: None,
        flow,
    }
}

/// The flow's fields sit beside the place's own on the wire, and none shows when there is none:
/// an older app reads a place as before.
#[test]
fn the_flow_is_flat_on_the_place_and_absent_when_empty() {
    let plain = place(TeamJobFlow::default());
    assert!(plain.flow.is_empty());
    let value = serde_json::to_value(&plain).unwrap();
    assert_eq!(
        value,
        json!({"team": "gaaaaa", "role": "coding", "goal": "oaaaaa"})
    );
    assert_eq!(
        serde_json::from_value::<TeamJobPlace>(value).unwrap(),
        plain
    );

    let reviewed = place(TeamJobFlow {
        merge: Some(crate::TeamMergeItem {
            job: "t0001".into(),
            state: TeamMergeState::Queued,
            commit: "a".repeat(40),
            queued_at: at(1),
            at: at(1),
            conflict_files: Vec::new(),
            integration_job: None,
            rounds: 0,
            merge_commit: None,
            note: None,
        }),
        review: Some(TeamReviewLink {
            reviewer: codex(),
            job: Some("t0002".into()),
            round: 2,
            verdict: Some(TeamReviewVerdict::Changes),
            same_engine: false,
            at: at(2),
        }),
        reviews: None,
        escalation: Some(TeamEscalation {
            level: 2,
            rejections: 1,
            from: Some(codex()),
            at: at(3),
        }),
        integrates: None,
    });
    let value = serde_json::to_value(&reviewed).unwrap();
    assert_eq!(value["merge"]["state"], "queued");
    assert_eq!(value["review"]["reviewer"]["name"], "Codex");
    assert_eq!(value["review"]["verdict"], "changes");
    assert_eq!(value["escalation"]["level"], 2);
    assert!(value.get("reviews").is_none());
    assert!(value.get("flow").is_none());
    assert_eq!(
        serde_json::from_value::<TeamJobPlace>(value).unwrap(),
        reviewed
    );
}

#[test]
fn the_written_verdict_is_the_last_line_with_the_list_before_it() {
    let report = "I read the diff.\n\n- not a finding: other text follows\nSo:\n\n- `parse` drops the last byte\n* no test covers it\n\nverdict: changes\n";
    let (verdict, findings) = written_verdict(report).unwrap();
    assert_eq!(verdict, TeamReviewVerdict::Changes);
    let texts: Vec<&str> = findings
        .iter()
        .map(|finding| finding.text.as_str())
        .collect();
    assert_eq!(texts, ["`parse` drops the last byte", "no test covers it"]);

    assert_eq!(
        written_verdict("Looks right.\nVERDICT: PASS").unwrap(),
        (TeamReviewVerdict::Pass, Vec::new())
    );
    assert_eq!(written_verdict("VERDICT: PASS\nthen more"), None);
    assert_eq!(written_verdict("VERDICT: maybe"), None);
    assert_eq!(written_verdict(""), None);
    assert_eq!(written_verdict("審查完畢"), None);

    let many: String = (0..30)
        .map(|index| format!("- finding {index}\n"))
        .collect();
    let (_, findings) = written_verdict(&format!("{many}VERDICT: CHANGES")).unwrap();
    assert_eq!(findings.len(), MAX_REVIEW_FINDINGS);
    assert_eq!(findings[0].text, "finding 10", "the last ones are kept");
    let long = format!("- {}\nVERDICT: CHANGES", "x".repeat(900));
    let (_, findings) = written_verdict(&long).unwrap();
    assert_eq!(findings[0].text.chars().count(), MAX_FINDING_CHARS);
}

#[test]
fn review_and_escalation_history_entries_have_their_kinds() {
    let reviewer = crate::TeamWorker {
        helper: None,
        agent: Some("a0001".into()),
        name: "Codex".into(),
    };
    let review = TeamHistoryEntry::CrossReview(TeamCrossReview {
        round: 1,
        outcome: TeamCrossReviewOutcome::NoVerdict,
        reviewer: Some(reviewer.clone()),
        same_engine: true,
        summary: None,
        findings: vec![TeamReviewFinding {
            text: "unchecked unwrap".into(),
            file: Some("src/a.rs".into()),
            line: Some(12),
        }],
        job: Some("t0002".into()),
        at: at(1),
    });
    let value = serde_json::to_value(&review).unwrap();
    assert_eq!(value["kind"], "cross_review");
    assert_eq!(value["outcome"], "no_verdict");
    assert_eq!(value["sameEngine"], true);
    assert_eq!(value["findings"][0]["line"], 12);
    assert_eq!(
        serde_json::from_value::<TeamHistoryEntry>(value).unwrap(),
        review
    );

    let escalated = TeamHistoryEntry::Escalated(TeamEscalated {
        level: 3,
        rejections: 2,
        from: reviewer,
        at: at(2),
    });
    let value = serde_json::to_value(&escalated).unwrap();
    assert_eq!(value["kind"], "escalated");
    assert_eq!(
        serde_json::from_value::<TeamHistoryEntry>(value).unwrap(),
        escalated
    );
}

#[test]
fn the_verdict_tool_takes_only_what_it_names() {
    let input: TeamReviewVerdictInput = serde_json::from_value(json!({
        "verdict": "pass",
        "findings": [{"text": "nit: naming"}],
    }))
    .unwrap();
    assert_eq!(input.verdict, TeamReviewVerdict::Pass);
    assert_eq!(input.findings.len(), 1);
    assert!(
        serde_json::from_value::<TeamReviewVerdictInput>(
            json!({"verdict": "pass", "accept": true})
        )
        .is_err()
    );
}
