//! The cases of `runsWith.test.ts`, so that a phone reads what the app shows.

use cm_proto::AgentTier;
use pretty_assertions::assert_eq;

use super::*;
use crate::remote::testing::crew as sample;
use crate::team::agents::catalog;

fn task(model: Option<&str>, effort: Option<&str>, tier: Option<&str>) -> CrewTask {
    let mut task = sample::task("t1a2b3", "working", "member");
    task.model = model.map(str::to_owned);
    task.effort = effort.map(str::to_owned);
    task.tier = tier.map(str::to_owned);
    task
}

fn model(id: &str, label: &str, efforts: &[&str]) -> AgentModel {
    AgentModel {
        id: id.into(),
        model: None,
        label: label.into(),
        description: None,
        efforts: efforts.iter().map(|&effort| effort.to_owned()).collect(),
        default_effort: None,
        tiers: Vec::new(),
        is_default: false,
    }
}

fn codex() -> AgentReading {
    AgentReading {
        models: vec![
            AgentModel {
                default_effort: Some("medium".into()),
                tiers: vec![AgentTier {
                    id: "ultrafast".into(),
                    label: "Ultrafast!".into(),
                    description: None,
                }],
                is_default: true,
                ..model("gpt-5.5-codex", "GPT-5.5-Codex", &["low", "medium", "high"])
            },
            model("gpt-5.5-mini", "GPT-5.5-Mini", &[]),
        ],
        ..AgentReading::default()
    }
}

/// The model's name, the effort, whether it takes one, and the speed's name.
fn shown(
    task: &CrewTask,
    agent: Option<&AgentReading>,
) -> (Option<String>, Option<String>, bool, Option<String>) {
    let runs = runs_with(task, &[], agent);
    assert_eq!(runs.model.is_some(), runs.model_name.is_some());
    assert_eq!(runs.tier.is_some(), runs.tier_name.is_some());
    (
        runs.model_name,
        runs.effort,
        runs.takes_effort,
        runs.tier_name,
    )
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[test]
fn what_only_its_worker_knows_is_left_out() {
    let nothing = (None, None, true, None);
    assert_eq!(shown(&task(None, None, None), None), nothing);
    let left = task(Some("default"), Some(" auto "), None);
    assert_eq!(shown(&left, None), nothing);
    // An agent that listed nothing and has nothing set, or is gone.
    let unset = AgentReading::default();
    assert_eq!(shown(&task(None, None, None), Some(&unset)), nothing);
}

#[test]
fn a_claude_model_is_named_however_it_is_spelled() {
    let given = task(Some("claude-opus-5-5[1m]"), Some("xhigh"), None);
    assert_eq!(
        shown(&given, None),
        (some("Opus 5.5"), some("xhigh"), true, None)
    );
    for (id, name) in [
        ("sonnet", "Sonnet"),
        ("claude-opus-5", "Opus 5"),
        ("claude-haiku-4-5-20251001", "Haiku 4.5"),
        ("claude-3-5-sonnet-20241022", "Sonnet 3.5"),
        ("my-gateway-model", "my-gateway-model"),
    ] {
        assert_eq!(model_name(id, &[]), name, "{id}");
    }
    // No speed for an account, whatever came along.
    let fast = task(None, None, Some("priority"));
    assert_eq!(shown(&fast, None), (None, None, true, None));
}

/// What the account's Claude Code offers says which model an alias stands for.
#[test]
fn an_accounts_model_goes_by_what_its_claude_code_offers() {
    let choice = |id: &str, label: &str, model: &str, efforts: &[&str]| ModelChoice {
        id: id.into(),
        label: label.into(),
        model: some(model),
        efforts: Some(efforts.iter().map(|&effort| effort.into()).collect()),
        ..ModelChoice::default()
    };
    let offered = [
        choice("opus", "Opus 6", "claude-opus-6", &["low", "ultra"]),
        choice("haiku", "Haiku 6", "claude-haiku-6", &[]),
    ];
    for (id, name, takes_effort) in [
        ("opus", "Opus 6", true),
        ("claude-opus-6[1m]", "Opus 6", true),
        ("haiku", "Haiku 6", false),
        ("claude-opus-5-6", "Opus 5.6", true),
    ] {
        let runs = runs_with(&task(Some(id), None, None), &offered, None);
        assert_eq!(runs.model.as_deref(), Some(id));
        assert_eq!(runs.model_name.as_deref(), Some(name), "{id}");
        assert_eq!(runs.takes_effort, takes_effort, "{id}");
    }
}

#[test]
fn an_agents_model_and_speed_go_by_its_own_names() {
    let fast = task(Some("gpt-5.5-codex"), Some("high"), Some("ultrafast"));
    assert_eq!(
        shown(&fast, Some(&codex())),
        (
            some("GPT-5.5-Codex"),
            some("high"),
            true,
            some("Ultrafast!")
        )
    );
    let standard = task(None, None, Some("default"));
    assert_eq!(shown(&standard, Some(&codex())).3, None);
    let unread = AgentReading::default();
    let named = |tier| shown(&task(None, None, Some(tier)), Some(&unread)).3;
    assert_eq!(named("priority"), some("Fast"));
    assert_eq!(named("warp"), some("Warp"));
}

#[test]
fn what_a_task_does_not_say_its_agent_and_its_list_fill_in() {
    let unsaid = task(None, None, None);
    assert_eq!(
        shown(&unsaid, Some(&codex())),
        (some("GPT-5.5-Codex"), some("medium"), true, None)
    );
    let set = AgentReading {
        model: some("gpt-5.5-mini-x"),
        effort: some("low"),
        ..AgentReading::default()
    };
    assert_eq!(
        shown(&unsaid, Some(&set)),
        (some("gpt-5.5-mini-x"), some("low"), true, None)
    );
    // Claude Code's own default is no model's name.
    let claude = AgentReading {
        models: vec![AgentModel {
            is_default: true,
            ..model("default", "Default (recommended)", &["low", "high"])
        }],
        ..AgentReading::default()
    };
    assert_eq!(shown(&unsaid, Some(&claude)), (None, None, true, None));
}

/// As its runs are given it (`Agent::choice`).
#[test]
fn an_agent_clis_own_effort_goes_only_with_its_own_model() {
    let cli = AgentReading {
        cli: catalog::find("opencode"),
        model: some("p/own"),
        effort: some("max"),
        models: vec![AgentModel {
            default_effort: some("medium"),
            ..model("p/listed", "Listed", &["medium", "high"])
        }],
        ..AgentReading::default()
    };
    assert!(cli.cli.is_some());
    for (asked, effort, name, shown_effort) in [
        (None, None, some("p/own"), some("max")),
        (Some("p/own"), None, some("p/own"), some("max")),
        (Some("p/other"), None, some("p/other"), None),
        (Some("p/other"), Some("low"), some("p/other"), some("low")),
        (Some("p/listed"), None, some("Listed"), some("medium")),
        // A choice of its own, not the agent's model.
        (Some("auto"), None, None, None),
    ] {
        let seen = shown(&task(asked, effort, None), Some(&cli));
        assert_eq!(seen, (name, shown_effort, true, None), "{asked:?}");
    }
    // Claude Code is asked for its own model, says its full name, and keeps the effort.
    let claude = AgentReading {
        model: some("opus"),
        effort: some("max"),
        ..AgentReading::default()
    };
    let said = task(Some("claude-opus-5-6"), None, None);
    assert_eq!(
        shown(&said, Some(&claude)),
        (some("Opus 5.6"), some("max"), true, None)
    );
}

#[test]
fn a_model_that_takes_no_effort_says_so_unless_one_is_named() {
    let mini = task(Some("gpt-5.5-mini"), None, None);
    assert_eq!(
        shown(&mini, Some(&codex())),
        (some("GPT-5.5-Mini"), None, false, None)
    );
    let off = task(Some("gpt-5.5-codex"), Some("none"), None);
    assert_eq!(
        shown(&off, Some(&codex())),
        (some("GPT-5.5-Codex"), some("none"), true, None)
    );
}
