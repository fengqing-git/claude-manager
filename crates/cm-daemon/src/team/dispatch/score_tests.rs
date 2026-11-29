//! Scoring, usage estimates and work descriptions without a daemon
//! (`docs/team-dispatch.md`〈分數〉、〈agent 的額度估計〉、〈任務描述〉).
#![cfg(unix)]

use cm_proto::{
    CostPreference, CostTier, TaskSize, TeamPlacementFactor, TeamQuotaBasis, TeamQuotaReading,
    TeamQuotaWindow, WorkKind, WorkerEngine,
};
use cm_store::AgentLimitRecord;
use jiff::Timestamp;

use super::quota::{of_account, of_agent};
use super::score::{Context, Facts, areas_overlap, cost, factors, load, need, order, score};
use crate::team::quota::Standing;

#[test]
fn the_cost_table_has_all_nine_rows_as_written() {
    use CostPreference::{Balanced, Quality, Saving};
    use TaskSize::{Large, Medium, Small};
    let table = [
        (Saving, Small, [1000, 500, 100]),
        (Saving, Medium, [800, 1000, 400]),
        (Saving, Large, [400, 1000, 600]),
        (Balanced, Small, [1000, 700, 300]),
        (Balanced, Medium, [500, 1000, 700]),
        (Balanced, Large, [200, 700, 1000]),
        (Quality, Small, [600, 900, 1000]),
        (Quality, Medium, [300, 800, 1000]),
        (Quality, Large, [100, 600, 1000]),
    ];
    for (preference, size, row) in table {
        let got = [CostTier::Low, CostTier::Medium, CostTier::High]
            .map(|tier| cost(preference, size, tier));
        assert_eq!(got, row, "{preference:?} {size:?}");
    }
}

#[test]
fn the_order_part_and_the_load_are_per_mille() {
    assert_eq!(order(0, 1), 1000);
    assert_eq!(order(0, 3), 1000);
    assert_eq!(order(1, 3), 500);
    assert_eq!(order(2, 3), 0);
    assert_eq!(load(&[(1, 2), (1, 4)]), 500, "the fullest counts");
    assert_eq!(load(&[(0, 1), (3, 4)]), 750);
    assert_eq!(load(&[(5, 2)]), 1000, "never more than full");
    assert_eq!(load(&[(1, 0)]), 0, "no cap, no load");
    assert_eq!(
        [TaskSize::Small, TaskSize::Medium, TaskSize::Large].map(need),
        [0, 100, 250]
    );
}

fn facts(kind: WorkKind, is_capable: bool, tier: CostTier) -> Facts {
    Facts {
        kind: Some(kind),
        is_capable,
        tier,
        preference: CostPreference::Balanced,
        size: TaskSize::Medium,
        headroom: 800,
        is_estimate: true,
        load: 0,
        continuity: None,
        position: 0,
        count: 2,
        learned: None,
        platform: (1000, None),
    }
}

#[test]
fn the_total_weighs_each_part_as_the_table_says() {
    // 35 × 1000 + 20 × 1000 + 20 × (7 × 800 + 3 × 1000) / 10 + 10 × 0 + 10 × 1000 + 5 × 1000
    assert_eq!(
        score(facts(WorkKind::Algorithm, true, CostTier::Medium)).total,
        35_000 + 20_000 + 17_200 + 10_000 + 5_000
    );
    // Not strong at it: 450 for capability; a high cost for medium work under balanced: 700.
    assert_eq!(
        score(facts(WorkKind::Algorithm, false, CostTier::High)).total,
        15_750 + 14_000 + 17_200 + 10_000 + 5_000
    );
    let mut continued = facts(WorkKind::Algorithm, true, CostTier::Medium);
    continued.continuity = Some((700, "t0001".into()));
    assert_eq!(
        score(continued).total - score(facts(WorkKind::Algorithm, true, CostTier::Medium)).total,
        7_000
    );
    let mut short = facts(WorkKind::Algorithm, true, CostTier::Medium);
    short.size = TaskSize::Large;
    short.headroom = 200;
    assert!(score(short).is_short());
}

#[test]
fn a_reason_lists_at_most_four_factors_most_telling_first() {
    let scored = score(facts(WorkKind::Algorithm, true, CostTier::Medium));
    assert_eq!(
        factors(&scored, Context::default()),
        [
            TeamPlacementFactor::Strength {
                kind: WorkKind::Algorithm
            },
            TeamPlacementFactor::Headroom {
                percent: 80,
                is_estimate: true
            },
            TeamPlacementFactor::Cost {
                tier: CostTier::Medium,
                preference: CostPreference::Balanced
            },
        ]
    );
    let every = Context {
        is_only: true,
        engine: Some(WorkerEngine::Codex),
        is_owner_order: true,
        is_light: true,
    };
    assert_eq!(
        factors(&scored, every),
        [
            TeamPlacementFactor::OnlyChoice,
            TeamPlacementFactor::Engine {
                engine: WorkerEngine::Codex
            },
            TeamPlacementFactor::Strength {
                kind: WorkKind::Algorithm
            },
            TeamPlacementFactor::Headroom {
                percent: 80,
                is_estimate: true
            },
        ]
    );
    let mut without_kind = facts(WorkKind::Algorithm, false, CostTier::Medium);
    without_kind.kind = None;
    assert_eq!(
        factors(
            &score(without_kind),
            Context {
                is_light: true,
                ..Context::default()
            }
        ),
        [
            TeamPlacementFactor::Headroom {
                percent: 80,
                is_estimate: true
            },
            TeamPlacementFactor::LightLoad,
        ],
        "no strength or cost without a kind"
    );
}

#[test]
fn areas_overlap_by_whole_path_segments() {
    let areas = |list: &[&str]| {
        list.iter()
            .map(|area| (*area).to_owned())
            .collect::<Vec<_>>()
    };
    assert!(areas_overlap(&areas(&["src/a"]), &areas(&["src/a/b"])));
    assert!(areas_overlap(&areas(&["src/a/b"]), &areas(&["src/a"])));
    assert!(areas_overlap(
        &areas(&["docs", "src/a"]),
        &areas(&["src/a"])
    ));
    assert!(!areas_overlap(&areas(&["src/a"]), &areas(&["src/ab"])));
    assert!(!areas_overlap(&areas(&[]), &areas(&["src"])));
}

const NOW: i64 = 2_000_000_000;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(NOW + seconds).unwrap()
}

fn limit(seconds_ago: i64, resets_in: Option<i64>) -> AgentLimitRecord {
    AgentLimitRecord {
        agent: "a0cdx".into(),
        at: at(-seconds_ago),
        resets_at: resets_in.map(at),
        window: None,
    }
}

const HOUR: i64 = 3600;

#[test]
fn an_agent_without_recent_limits_counts_as_unknown() {
    let now = at(0);
    let none = of_agent(&[], now);
    assert_eq!(none.permille, 800);
    assert_eq!(none.estimate.basis, TeamQuotaBasis::Unknown);
    assert_eq!(none.estimate.left_percent, 80);
    // Older than 7 days: forgotten.
    let old = of_agent(&[limit(8 * 24 * HOUR, Some(-7 * 24 * HOUR))], now);
    assert_eq!(old.permille, 800);
    assert_eq!(old.estimate.basis, TeamQuotaBasis::Unknown);
}

#[test]
fn each_recent_limit_lowers_an_agents_estimate_down_to_a_floor() {
    let now = at(0);
    // Long since reset: 800, 650, 500, 350, then 300 at least.
    for (count, expected) in [(1, 800), (2, 650), (3, 500), (4, 350), (5, 300), (9, 300)] {
        let limits: Vec<AgentLimitRecord> = (0..count)
            .map(|index| limit((10 + index) * HOUR, Some(-(9 + index) * HOUR)))
            .collect();
        let headroom = of_agent(&limits, now);
        assert_eq!(headroom.permille, expected, "{count} limits");
        assert_eq!(headroom.estimate.basis, TeamQuotaBasis::RecentLimits);
        assert_eq!(
            headroom.estimate.limits_this_week,
            u32::try_from(count).unwrap()
        );
        assert_eq!(headroom.estimate.last_limit_at, Some(at(-10 * HOUR)));
    }
}

#[test]
fn an_hour_after_its_latest_limit_reset_an_agent_counts_at_most_600() {
    let now = at(0);
    // Reset 30 minutes ago: capped.
    let recent = of_agent(&[limit(3 * HOUR, Some(-HOUR / 2))], now);
    assert_eq!(recent.permille, 600);
    assert_eq!(recent.estimate.resets_at, Some(at(-HOUR / 2)));
    // Reset 61 minutes ago: not any more.
    let later = of_agent(&[limit(3 * HOUR, Some(-HOUR - 60))], now);
    assert_eq!(later.permille, 800);
    // Not said when: it resets 2 hours after it was reached.
    let unsaid = of_agent(&[limit(2 * HOUR + HOUR / 2, None)], now);
    assert_eq!(unsaid.permille, 600, "reset 30 minutes ago");
    let unsaid = of_agent(&[limit(3 * HOUR + 60, None)], now);
    assert_eq!(unsaid.permille, 800);
    assert_eq!(unsaid.estimate.resets_at, None);
    // Two limits, the latest still capping: min(650, 600).
    let two = of_agent(
        &[limit(30 * HOUR, Some(-29 * HOUR)), limit(HOUR, Some(HOUR))],
        now,
    );
    assert_eq!(two.permille, 600);
    // Five: under the cap anyway.
    let many: Vec<AgentLimitRecord> = (0..5)
        .map(|index| limit((1 + index) * HOUR, Some(HOUR)))
        .collect();
    assert_eq!(of_agent(&many, now).permille, 300);
}

fn reading(window: TeamQuotaWindow, used: u8, resets_in: i64) -> TeamQuotaReading {
    TeamQuotaReading {
        window,
        used_percent: Some(used),
        resets_at: Some(at(resets_in)),
        is_limited: false,
        observed_at: at(-60),
    }
}

#[test]
fn an_account_counts_its_fullest_window_that_has_not_reset() {
    let now = at(0);
    assert_eq!(of_account(None, now).permille, 800);
    assert_eq!(
        of_account(None, now).estimate.basis,
        TeamQuotaBasis::Unknown
    );
    let standing = Standing {
        windows: vec![
            reading(TeamQuotaWindow::FiveHour, 30, HOUR),
            reading(TeamQuotaWindow::Weekly, 45, 24 * HOUR),
        ],
        limited: None,
        nearly_full: None,
    };
    let headroom = of_account(Some(&standing), now);
    assert_eq!(headroom.permille, 550);
    assert_eq!(headroom.estimate.basis, TeamQuotaBasis::Reading);
    assert!(!headroom.is_estimate());
    let reset = Standing {
        windows: vec![
            reading(TeamQuotaWindow::FiveHour, 90, -60),
            reading(TeamQuotaWindow::Weekly, 20, 24 * HOUR),
        ],
        limited: None,
        nearly_full: None,
    };
    assert_eq!(
        of_account(Some(&reset), now).permille,
        800,
        "the 5-hour reset"
    );
    assert_eq!(of_account(Some(&reset), now).used_tens(), 2);
}
