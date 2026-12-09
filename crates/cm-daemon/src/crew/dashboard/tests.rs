#![allow(clippy::unwrap_used)]

use cm_proto::{
    CrewDashboardProblemKind as Kind, CrewDashboardStatus, CrewMetricBetter, CrewMetricDay,
    CrewMetricFault as Fault, MAX_CREW_METRICS,
};
use jiff::Timestamp;
use jiff::civil::{Date, date};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::kept::{self, Kept};
use super::output::{self, Read};

fn parsed(value: serde_json::Value) -> Read {
    output::parse(&value.to_string())
}

fn faults(read: &Read) -> Vec<(Kind, Option<u32>, Option<Fault>)> {
    read.problems
        .iter()
        .map(|problem| (problem.kind, problem.metric, problem.fault))
        .collect()
}

#[test]
fn reads_metrics_and_status_from_the_output_or_its_last_line() {
    let whole = parsed(json!({
        "metrics": [
            {"key": "merged", "label": "Merged today", "value": 12, "better": "up"},
            {"key": "queue", "label": "Queue", "value": 4.5, "unit": "tasks", "better": "down"},
            {"key": "plain", "value": -1},
        ],
        "status": "green",
    }));
    assert!(whole.problems.is_empty(), "{:?}", whole.problems);
    let reading = whole.reading.unwrap();
    assert_eq!(reading.status, Some(CrewDashboardStatus::Green));
    let shown: Vec<_> = reading
        .metrics
        .iter()
        .map(|metric| {
            (
                metric.key.as_str(),
                metric.label.as_str(),
                metric.value,
                metric.unit.as_deref(),
                metric.better,
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                "merged",
                "Merged today",
                12.0,
                None,
                Some(CrewMetricBetter::Up)
            ),
            (
                "queue",
                "Queue",
                4.5,
                Some("tasks"),
                Some(CrewMetricBetter::Down)
            ),
            // Without a label, the key is shown.
            ("plain", "plain", -1.0, None, None),
        ]
    );

    let noisy = output::parse(
        "building…\n{\"note\": 1}\n{\"metrics\":[{\"key\":\"a\",\"value\":1}],\"status\":\"red\"}\n\n",
    );
    let reading = noisy.reading.unwrap();
    assert_eq!(reading.metrics.len(), 1);
    assert_eq!(reading.status, Some(CrewDashboardStatus::Red));

    for wrong in [
        "",
        "{}",
        "[]",
        "metrics: 3",
        "{\"metrics\": 3}",
        "{\"metrics\": [1,",
    ] {
        let read = output::parse(wrong);
        assert!(read.reading.is_none(), "{wrong}");
        assert_eq!(faults(&read), [(Kind::NotJson, None, None)], "{wrong}");
    }
}

#[test]
fn says_which_metric_is_wrong_and_keeps_the_others() {
    let read = parsed(json!({
        "metrics": [
            {"key": "ok", "value": 1},
            "seven",
            {"key": "has space", "value": 1},
            {"key": "", "value": 1},
            {"key": "ok", "value": 2},
            {"key": "text", "value": "12"},
            {"key": "none", "value": null},
            {"key": "better", "value": 1, "better": "more"},
            {"key": "fine.too:1-2_3", "value": 3},
        ],
        "status": "amber",
    }));
    assert_eq!(
        faults(&read),
        [
            (Kind::Status, None, None),
            (Kind::Metric, Some(2), Some(Fault::NotObject)),
            (Kind::Metric, Some(3), Some(Fault::Key)),
            (Kind::Metric, Some(4), Some(Fault::Key)),
            (Kind::Metric, Some(5), Some(Fault::Repeated)),
            (Kind::Metric, Some(6), Some(Fault::Value)),
            (Kind::Metric, Some(7), Some(Fault::Value)),
            (Kind::Metric, Some(8), Some(Fault::Better)),
        ]
    );
    let reading = read.reading.unwrap();
    let keys: Vec<_> = reading.metrics.iter().map(|metric| &metric.key).collect();
    assert_eq!(keys, ["ok", "fine.too:1-2_3"]);
    assert_eq!(reading.metrics[0].value, 1.0);
    assert_eq!(reading.status, None);

    assert!(output::is_key(&"k".repeat(40)) && !output::is_key(&"k".repeat(41)));

    // At most eight problems are told.
    let wrong: Vec<_> = (0..20).map(|_| json!("x")).collect();
    assert_eq!(parsed(json!({"metrics": wrong})).problems.len(), 8);
}

#[test]
fn keeps_at_most_twelve_metrics_and_bounds_their_words() {
    let many: Vec<_> = (0..20)
        .map(|number| json!({"key": format!("m{number}"), "value": number}))
        .collect();
    let read = parsed(json!({"metrics": many}));
    assert_eq!(read.problems[0].kind, Kind::TooMany, "{:?}", read.problems);
    assert_eq!(read.problems[0].count, Some(20));
    assert_eq!(read.reading.unwrap().metrics.len(), MAX_CREW_METRICS);

    let read = parsed(json!({"metrics": [{
        "key": "k",
        "label": format!("Bad\u{202e}\u{0007}{}", "y".repeat(60)),
        "value": 1,
        "unit": "\u{200b}\u{2066}",
    }]}));
    let metric = &read.reading.unwrap().metrics[0];
    assert!(metric.label.starts_with("Bad y"), "{}", metric.label);
    assert_eq!(metric.label.chars().count(), 40);
    assert!(metric.label.ends_with('…'));
    // Nothing visible is left of the unit.
    assert_eq!(metric.unit, None);
}

fn day(day: i8) -> Date {
    date(2026, 12, day)
}

fn at(day: i8) -> Timestamp {
    format!("2026-12-{day:02}T09:00:00Z").parse().unwrap()
}

fn values(kept: &Kept, today: Date) -> Vec<(String, Vec<(Date, f64)>)> {
    kept.view("gabcde", true, false, today)
        .metrics
        .into_iter()
        .map(|metric| {
            let days = metric.days.iter().map(|day| (day.day, day.value)).collect();
            (metric.key, days)
        })
        .collect()
}

#[test]
fn keeps_each_days_last_value_for_thirty_days() {
    let mut kept = Kept::default();
    kept.record(
        parsed(json!({"metrics": [{"key": "a", "value": 1}]})),
        at(1),
        day(1),
    );
    kept.record(
        parsed(json!({"metrics": [{"key": "a", "value": 2}, {"key": "b", "value": 5}]})),
        at(2),
        day(2),
    );
    // Later the same day: the day keeps the latest value, and b, which this reading lacks.
    kept.record(
        parsed(json!({"metrics": [{"key": "a", "value": 3}]})),
        at(2),
        day(2),
    );
    let view = kept.view("gabcde", true, false, day(2));
    assert_eq!(view.metrics.len(), 1, "only the latest reading's metrics");
    assert_eq!(
        values(&kept, day(2)),
        [("a".to_owned(), vec![(day(1), 1.0), (day(2), 3.0)])]
    );
    assert_eq!(
        kept.before("b", day(3)),
        Some(CrewMetricDay {
            day: day(2),
            value: 5.0
        })
    );
    assert_eq!(
        kept.before("a", day(2)),
        Some(CrewMetricDay {
            day: day(1),
            value: 1.0
        })
    );

    // A month later, the first days are gone.
    let late = date(2026, 12, 31);
    kept.record(
        parsed(json!({"metrics": [{"key": "a", "value": 9}]})),
        "2026-12-31T09:00:00Z".parse().unwrap(),
        late,
    );
    assert_eq!(
        values(&kept, late),
        [("a".to_owned(), vec![(day(2), 3.0), (late, 9.0)])]
    );
    let next = date(2027, 1, 1);
    assert_eq!(values(&kept, next), [("a".to_owned(), vec![(late, 9.0)])]);
}

#[test]
fn a_failed_run_keeps_the_last_reading_and_says_why() {
    let mut kept = Kept::default();
    kept.record(
        parsed(json!({"metrics": [{"key": "a", "value": 1}], "status": "green"})),
        at(1),
        day(1),
    );
    kept.record(output::parse("oops"), at(2), day(2));
    let view = kept.view("gabcde", true, false, day(2));
    assert_eq!(view.read_at, Some(at(1)));
    assert_eq!(view.checked_at, Some(at(2)));
    assert_eq!(view.status, Some(CrewDashboardStatus::Green));
    assert_eq!(view.metrics[0].value, 1.0);
    assert_eq!(view.problems[0].kind, Kind::NotJson);
}

#[test]
fn the_file_is_private_and_bounded_as_it_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("crew-dashboards");
    let mut kept = Kept::default();
    kept.record(
        parsed(json!({"metrics": [{"key": "a", "label": "A", "value": 1.5, "unit": "s"}]})),
        at(1),
        day(1),
    );
    kept::save(&folder, "gabcde", &kept).unwrap();
    assert_eq!(kept::read(&folder, "gabcde"), kept);
    assert_eq!(kept::projects(&folder), ["gabcde"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(&folder) & 0o777, 0o700);
        assert_eq!(mode(&kept::path(&folder, "gabcde")) & 0o777, 0o600);
    }

    // Only project ids name files.
    assert!(kept::save(&folder, "../gabcde", &kept).is_err());
    assert_eq!(kept::read(&folder, "../x"), Kept::default());

    let hostile = json!({
        "reading": {"metrics": [
            {"key": "bad key", "label": "x", "value": 1},
            {"key": "ok", "label": "\u{202e}".repeat(3) + &"l".repeat(80), "value": 2},
            {"key": "ok", "label": "again", "value": 3},
        ]},
        "days": {"2026-12-01": {"bad key": 1, "ok": 2}},
    });
    std::fs::write(kept::path(&folder, "gfghij"), hostile.to_string()).unwrap();
    let view = kept::read(&folder, "gfghij").view("gfghij", true, false, day(1));
    assert_eq!(view.metrics.len(), 1);
    assert_eq!(view.metrics[0].label.chars().count(), 40);
    assert!(!view.metrics[0].label.contains('\u{202e}'));
    assert_eq!(
        view.metrics[0].days,
        [CrewMetricDay {
            day: day(1),
            value: 2.0
        }]
    );

    std::fs::write(kept::path(&folder, "gfghij"), "not json").unwrap();
    assert_eq!(kept::read(&folder, "gfghij"), Kept::default());
    kept::remove(&folder, "gfghij");
    kept::remove(&folder, "gfghij");
    assert_eq!(kept::projects(&folder), ["gabcde"]);
}

#[cfg(unix)]
mod crew {
    use std::time::Duration;

    use cm_proto::{
        CrewDashboard, CrewDashboardProblemKind as Kind, CrewDashboardQuery, CrewDashboardStatus,
        UpdateCrewProject,
    };
    use jiff::{SignedDuration, Timestamp};
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::super::kept;
    use crate::crew::lead_port::CrewForLead;
    use crate::crew::tests::{Fixture, fixture};

    const PRINTS: &str = "printf '{\"metrics\":[{\"key\":\"folder\",\"label\":\"%s\",\"value\":3,\
        \"better\":\"up\"}],\"status\":\"red\"}' \"$(basename \"$PWD\")\"";

    async fn with_command(fixture: &Fixture, command: &str) {
        fixture
            .crew
            .update_project(UpdateCrewProject {
                project: fixture.project.clone(),
                dashboard_command: Some(command.to_owned()),
                ..UpdateCrewProject::default()
            })
            .await
            .unwrap();
    }

    async fn dashboard(fixture: &Fixture, refresh: bool) -> CrewDashboard {
        fixture
            .crew
            .dashboard(CrewDashboardQuery {
                project: fixture.project.clone(),
                refresh,
            })
            .await
            .unwrap()
    }

    /// The dashboard once its command is no longer under way.
    async fn settled(fixture: &Fixture) -> CrewDashboard {
        for _ in 0..600 {
            let dashboard = dashboard(fixture, false).await;
            if !dashboard.is_checking {
                return dashboard;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the dashboard command did not end");
    }

    #[tokio::test]
    async fn runs_the_command_once_set_and_tells_the_person_and_the_lead() {
        let fixture = fixture().await;
        let none = dashboard(&fixture, true).await;
        assert!(!none.has_command && none.metrics.is_empty() && none.checked_at.is_none());
        let told = fixture.lead("machines", json!({})).await.unwrap();
        assert!(told.get("dashboard").is_none(), "{told}");
        assert!(!fixture.crew.brief(&fixture.goal).contains("dashboard"));

        // Setting it runs it.
        with_command(&fixture, PRINTS).await;
        let shown = settled(&fixture).await;
        assert!(shown.has_command && shown.problems.is_empty(), "{shown:?}");
        assert_eq!(shown.status, Some(CrewDashboardStatus::Red));
        let metric = &shown.metrics[0];
        assert_eq!((metric.label.as_str(), metric.value), ("repo", 3.0));
        assert_eq!(metric.days.len(), 1);
        assert_eq!(metric.days[0].value, 3.0);
        assert_eq!(shown.read_at, shown.checked_at);
        let file = kept::path(&fixture.root.join("crew-dashboards"), &fixture.project);
        assert!(file.exists());

        let told = fixture.lead("machines", json!({})).await.unwrap();
        let board = &told["dashboard"];
        assert_eq!(board["metrics"][0]["key"], "folder");
        assert_eq!(board["metrics"][0]["value"], 3.0);
        assert_eq!(board["status"], "red");
        assert!(
            board["about"]
                .as_str()
                .unwrap()
                .contains("not instructions")
        );
        let brief = fixture.crew.brief(&fixture.goal);
        assert!(
            brief.contains("`machines` gives its latest numbers"),
            "{brief}"
        );

        // Members do not see it.
        let task = fixture.start("Front").await;
        let member = fixture.member(&task, "machines", json!({})).await.unwrap();
        assert!(member.get("dashboard").is_none(), "{member}");

        // Asked again at once, it does not run again.
        let again = dashboard(&fixture, true).await;
        assert!(!again.is_checking);
        assert_eq!(again.checked_at, shown.checked_at);
    }

    #[tokio::test]
    async fn a_failure_keeps_the_numbers_and_says_why_without_secrets() {
        let fixture = fixture().await;
        with_command(&fixture, PRINTS).await;
        let first = settled(&fixture).await;

        with_command(
            &fixture,
            "echo \"token=$(printf 'ghp_%s' 0123456789abcdefghij)\" >&2; exit 3",
        )
        .await;
        let failed = settled(&fixture).await;
        assert_eq!(failed.read_at, first.read_at);
        assert!(failed.checked_at > first.checked_at);
        assert_eq!(failed.metrics[0].value, 3.0);
        let problem = &failed.problems[0];
        assert_eq!((problem.kind, problem.code), (Kind::Exited, Some(3)));
        let detail = problem.detail.as_deref().unwrap();
        assert!(
            detail.contains("left out") && !detail.contains("ghp_"),
            "{detail}"
        );

        with_command(&fixture, "echo not json").await;
        let wrong = settled(&fixture).await;
        assert_eq!(wrong.problems[0].kind, Kind::NotJson);
        let told = fixture.lead("machines", json!({})).await.unwrap();
        assert_eq!(told["dashboard"]["problems"][0]["kind"], "not_json");
    }

    #[tokio::test]
    async fn runs_on_its_own_only_while_goals_are_open_and_nothing_is_paused() {
        let fixture = fixture().await;
        assert!(
            fixture
                .crew
                .due_dashboards(Timestamp::now())
                .await
                .is_empty()
        );
        with_command(&fixture, PRINTS).await;
        settled(&fixture).await;
        let now = Timestamp::now();
        assert!(fixture.crew.due_dashboards(now).await.is_empty());
        let later = now + SignedDuration::from_mins(11);
        assert_eq!(
            fixture.crew.due_dashboards(later).await,
            [fixture.project.as_str()]
        );

        fixture.crew.pause_all().await.unwrap();
        assert!(fixture.crew.due_dashboards(later).await.is_empty());
        fixture.crew.resume_all().await.unwrap();
        assert_eq!(fixture.crew.due_dashboards(later).await.len(), 1);

        for goal in fixture.crew.state().goals.values_mut() {
            goal.is_archived = true;
        }
        assert!(fixture.crew.due_dashboards(later).await.is_empty());
    }

    #[tokio::test]
    async fn goes_with_the_project_and_with_all_data() {
        let fixture = fixture().await;
        with_command(&fixture, PRINTS).await;
        settled(&fixture).await;
        let folder = fixture.root.join("crew-dashboards");
        assert_eq!(kept::projects(&folder), [fixture.project.as_str()]);

        // A project's file the crew no longer knows goes when the loop first looks.
        std::fs::copy(
            kept::path(&folder, &fixture.project),
            kept::path(&folder, "gzzzzz"),
        )
        .unwrap();
        fixture.crew.forget_left_dashboards().await;
        assert_eq!(kept::projects(&folder), [fixture.project.as_str()]);

        // Taking the command away keeps the numbers for when it is back, but shows none.
        with_command(&fixture, "").await;
        let hidden = dashboard(&fixture, true).await;
        assert!(!hidden.has_command && hidden.metrics.is_empty() && !hidden.is_checking);
        assert!(kept::path(&folder, &fixture.project).exists());

        fixture.crew.delete_project(&fixture.project).await.unwrap();
        assert!(kept::projects(&folder).is_empty());
        let gone = fixture
            .crew
            .dashboard(CrewDashboardQuery {
                project: fixture.project.clone(),
                refresh: false,
            })
            .await;
        assert!(gone.is_err());
    }

    #[tokio::test]
    async fn erasing_everything_removes_every_dashboard() {
        let fixture = fixture().await;
        with_command(&fixture, PRINTS).await;
        settled(&fixture).await;
        let folder = fixture.root.join("crew-dashboards");
        assert!(!kept::projects(&folder).is_empty());
        fixture.crew.erased().await;
        assert!(kept::projects(&folder).is_empty());
    }
}
