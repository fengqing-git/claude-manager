//! A reviewer's verdict (`docs/team-dispatch.md`〈結論〉): given with the members' tool
//! `review_verdict` (kept on the review task as a `cross_review` entry of its history; a later
//! call of the same task replaces it), or written as the last line of an agent's report
//! (`cm_proto::written_verdict`). The tool's wins when there are both.

use cm_proto::{
    MAX_FINDING_CHARS, MAX_REVIEW_FINDINGS, MAX_REVIEW_SUMMARY_CHARS, TeamCrossReview,
    TeamCrossReviewOutcome, TeamHistoryEntry, TeamReviewFinding, TeamReviewVerdict,
    TeamReviewVerdictInput, TeamWorker,
};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::super::Team;
use super::super::roles::secrets;

/// The tool's name.
pub(in crate::team) const TOOL: &str = "review_verdict";
/// Longest file name a finding names, in characters.
const MAX_FILE_CHARS: usize = 400;

/// What a reviewer concluded, with what it found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Verdict {
    pub(in crate::team) verdict: TeamReviewVerdict,
    pub(in crate::team) summary: Option<String>,
    pub(in crate::team) findings: Vec<TeamReviewFinding>,
}

/// The tool's definition, for a review task's `task` server.
pub(in crate::team) fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": format!("Gives your verdict on the work this review task reviews: pass, or changes with what must change. Call it once you are sure, before your final report; calling it again replaces it. findings: at most {MAX_REVIEW_FINDINGS}, each at most {MAX_FINDING_CHARS} characters, with the file (relative to the repository) and line when it is about one; summary: at most {MAX_REVIEW_SUMMARY_CHARS} characters. Do not change or commit files. Never put keys, tokens or passwords in it: lines that look like one are left out."),
        "inputSchema": {
            "type": "object",
            "properties": {
                "verdict": {"type": "string", "enum": ["pass", "changes"]},
                "summary": {"type": "string", "maxLength": MAX_REVIEW_SUMMARY_CHARS},
                "findings": {
                    "type": "array",
                    "maxItems": MAX_REVIEW_FINDINGS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "text": {"type": "string", "maxLength": MAX_FINDING_CHARS},
                            "file": {"type": "string"},
                            "line": {"type": "integer", "minimum": 1},
                        },
                        "required": ["text"],
                        "additionalProperties": false,
                    },
                },
            },
            "required": ["verdict"],
            "additionalProperties": false,
        },
    })
}

/// `input` within its limits, without lines that look like a secret; or why it is refused.
pub(in crate::team) fn checked(input: TeamReviewVerdictInput) -> Result<Verdict, String> {
    if input.findings.len() > MAX_REVIEW_FINDINGS {
        return Err(format!("give at most {MAX_REVIEW_FINDINGS} findings"));
    }
    let summary = match input.summary.as_deref().map(str::trim) {
        Some(summary) if summary.chars().count() > MAX_REVIEW_SUMMARY_CHARS => {
            return Err(format!(
                "the summary is longer than {MAX_REVIEW_SUMMARY_CHARS} characters"
            ));
        }
        Some(summary) => Some(clean(summary)).filter(|summary| !summary.is_empty()),
        None => None,
    };
    let mut findings = Vec::with_capacity(input.findings.len());
    for finding in input.findings {
        if finding.text.chars().count() > MAX_FINDING_CHARS {
            return Err(format!(
                "a finding is longer than {MAX_FINDING_CHARS} characters"
            ));
        }
        let file = finding
            .file
            .as_deref()
            .map(|file| file.trim().chars().take(MAX_FILE_CHARS).collect::<String>())
            .filter(|file| {
                !file.is_empty()
                    && !file.chars().any(char::is_control)
                    && !secrets::is_secret_line(file)
            });
        let text = clean(finding.text.trim());
        if text.is_empty() {
            continue;
        }
        findings.push(TeamReviewFinding {
            text,
            file,
            line: finding.line.filter(|line| *line > 0),
        });
    }
    if input.verdict == TeamReviewVerdict::Changes && findings.is_empty() && summary.is_none() {
        return Err("say what must change: give findings, or a summary".into());
    }
    Ok(Verdict {
        verdict: input.verdict,
        summary,
        findings,
    })
}

/// Member text as a verdict keeps it: without lines that look like a secret.
fn clean(text: &str) -> String {
    secrets::strip(text).0.trim().to_owned()
}

/// What an agent wrote at the end of its report, as a verdict.
pub(in crate::team) fn written(report: &str) -> Option<Verdict> {
    let (verdict, findings) = cm_proto::written_verdict(report)?;
    let findings = findings
        .into_iter()
        .map(|finding| TeamReviewFinding {
            text: clean(&finding.text),
            ..finding
        })
        .filter(|finding| !finding.text.is_empty())
        .collect();
    Some(Verdict {
        verdict,
        summary: None,
        findings,
    })
}

/// The latest verdict review task `id` gave with the tool, from its history.
pub(in crate::team) fn given(entries: &[TeamHistoryEntry], id: &str) -> Option<Verdict> {
    entries.iter().rev().find_map(|entry| match entry {
        TeamHistoryEntry::CrossReview(review) if review.job.as_deref() == Some(id) => {
            let verdict = match review.outcome {
                TeamCrossReviewOutcome::Pass => TeamReviewVerdict::Pass,
                TeamCrossReviewOutcome::Changes => TeamReviewVerdict::Changes,
                TeamCrossReviewOutcome::Skipped | TeamCrossReviewOutcome::NoVerdict => {
                    return None;
                }
            };
            Some(Verdict {
                verdict,
                summary: review.summary.clone(),
                findings: review.findings.clone(),
            })
        }
        _ => None,
    })
}

pub(in crate::team) fn outcome(verdict: TeamReviewVerdict) -> TeamCrossReviewOutcome {
    match verdict {
        TeamReviewVerdict::Pass => TeamCrossReviewOutcome::Pass,
        TeamReviewVerdict::Changes => TeamCrossReviewOutcome::Changes,
    }
}

impl Team {
    /// Keeps the verdict review task `job` gives with `review_verdict`, in its history.
    pub(in crate::team) async fn give_verdict(
        &self,
        job: &str,
        input: TeamReviewVerdictInput,
    ) -> Result<Value, String> {
        let verdict = checked(input)?;
        let (round, reviewer, same_engine) = {
            let board = self.board();
            let entry = board.get(job).ok_or("the task is gone")?;
            let target = entry
                .job
                .place
                .as_ref()
                .and_then(|place| place.flow.reviews.clone())
                .ok_or("only a review task gives a verdict")?;
            let same_engine = board
                .get(&target.job)
                .and_then(|reviewed| reviewed.job.place.as_ref()?.flow.review.clone())
                .is_some_and(|link| link.same_engine);
            (
                target.round,
                TeamWorker {
                    helper: entry.job.helper,
                    agent: entry.job.agent.clone(),
                    name: entry.job.helper_name.clone(),
                },
                same_engine,
            )
        };
        let found = verdict.findings.len();
        self.add_history(
            job,
            TeamHistoryEntry::CrossReview(TeamCrossReview {
                round,
                outcome: outcome(verdict.verdict),
                reviewer: Some(reviewer),
                same_engine,
                summary: verdict.summary,
                findings: verdict.findings,
                job: Some(job.to_owned()),
                at: Timestamp::now(),
            }),
        )
        .await;
        tracing::info!(job, round, verdict = ?verdict.verdict, "a reviewer gave its verdict");
        Ok(json!({
            "recorded": true,
            "verdict": match verdict.verdict {
                TeamReviewVerdict::Pass => "pass",
                TeamReviewVerdict::Changes => "changes",
            },
            "findings": found,
            "note": "Now end with your report. Calling review_verdict again replaces this verdict.",
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(value: Value) -> TeamReviewVerdictInput {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_verdict_is_bounded_and_keeps_no_secret() {
        let verdict = checked(input(json!({
            "verdict": "changes",
            "summary": " Two problems ",
            "findings": [
                {"text": "Missing test", "file": "src/a.rs", "line": 3},
                {"text": "api_key = sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789"},
                {"text": "Rename it", "file": "\u{7}bad"},
            ],
        })))
        .unwrap();
        assert_eq!(verdict.summary.as_deref(), Some("Two problems"));
        assert_eq!(verdict.findings.len(), 2, "{:?}", verdict.findings);
        assert_eq!(verdict.findings[0].file.as_deref(), Some("src/a.rs"));
        assert_eq!(verdict.findings[1].file, None, "a control character");
        let many: Vec<Value> = (0..=MAX_REVIEW_FINDINGS)
            .map(|at| json!({"text": format!("f{at}")}))
            .collect();
        assert!(checked(input(json!({"verdict": "changes", "findings": many}))).is_err());
        let long = "x".repeat(MAX_FINDING_CHARS + 1);
        assert!(
            checked(input(
                json!({"verdict": "changes", "findings": [{"text": long}]})
            ))
            .is_err()
        );
        let long = "x".repeat(MAX_REVIEW_SUMMARY_CHARS + 1);
        assert!(checked(input(json!({"verdict": "pass", "summary": long}))).is_err());
        assert!(
            checked(input(json!({"verdict": "changes"}))).is_err(),
            "changes say what"
        );
        assert!(checked(input(json!({"verdict": "pass"}))).is_ok());
        assert!(
            serde_json::from_value::<TeamReviewVerdictInput>(json!({"verdict": "pass", "x": 1}))
                .is_err()
        );
    }

    #[test]
    fn a_written_verdict_is_the_reports_last_line() {
        let verdict = written(
            "## Review\nLooks fine overall.\n- Handle EOF\n* Add a test\nVERDICT: changes\n",
        )
        .unwrap();
        assert_eq!(verdict.verdict, TeamReviewVerdict::Changes);
        let texts: Vec<&str> = verdict
            .findings
            .iter()
            .map(|finding| finding.text.as_str())
            .collect();
        assert_eq!(texts, ["Handle EOF", "Add a test"]);
        assert_eq!(
            written("All good.\nVERDICT: PASS").unwrap().verdict,
            TeamReviewVerdict::Pass
        );
        for none in [
            "VERDICT: PASS\nthen more",
            "VERDICT: maybe",
            "",
            "verdict pass",
        ] {
            assert_eq!(written(none), None, "{none:?}");
        }
    }

    #[test]
    fn the_latest_tool_verdict_of_the_task_wins() {
        let entry = |job: &str, outcome| {
            TeamHistoryEntry::CrossReview(TeamCrossReview {
                round: 1,
                outcome,
                reviewer: None,
                same_engine: false,
                summary: None,
                findings: Vec::new(),
                job: Some(job.into()),
                at: Timestamp::UNIX_EPOCH,
            })
        };
        let entries = [
            entry("t0rev", TeamCrossReviewOutcome::Changes),
            entry("t0rev", TeamCrossReviewOutcome::Pass),
            entry("t0other", TeamCrossReviewOutcome::Changes),
        ];
        assert_eq!(
            given(&entries, "t0rev").unwrap().verdict,
            TeamReviewVerdict::Pass
        );
        assert_eq!(given(&entries, "t0none"), None);
    }
}
