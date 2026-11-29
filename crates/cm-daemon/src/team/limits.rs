//! What a main account may ask for (`docs/delegation.md`「上限」), and checks of what it sends.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_model::InstanceId;
use tokio::time::Instant;

/// Tasks of one main account that run at once at least, when its limit is automatic; paused
/// ones do not count. More when its helpers can take more ([`caps`]).
pub(super) const ACTIVE_PER_LEADER: usize = 4;
/// What a helper account on automatic counts for in the automatic capacity of the main
/// accounts that list it. It has no limit of its own.
pub(super) const ACTIVE_PER_HELPER: usize = 2;
/// Ceilings that keep the scaled limits sane however large the agents' concurrency.
const MAX_ACTIVE_PER_LEADER: usize = 1_000;
const MAX_DELEGATIONS_PER_MINUTE: usize = 1_000;
/// Finished tasks kept per main account; older ones go, with their reports.
pub(super) const FINISHED_KEPT: usize = 50;
pub(super) const DELEGATIONS_PER_MINUTE: usize = 10;
pub(super) const MAX_TASK_BYTES: usize = 32 * 1024;
pub(super) const MAX_REPORT_CHARS: usize = 30_000;
pub(super) const MAX_SUMMARY_CHARS: usize = 2_000;
/// How long a pause waits for the step under way before it interrupts anyway.
pub(super) const PAUSE_GRACE: Duration = Duration::from_secs(60);
pub(super) const DEFAULT_WAIT: Duration = Duration::from_secs(30);
pub(super) const MAX_WAIT_MS: u64 = 50_000;
/// `team.job` carries a new step at most this often.
pub(super) const STEP_EVENT_EVERY: Duration = Duration::from_secs(1);

const MAX_TITLE_CHARS: usize = 120;
const MAX_NAME_CHARS: usize = 100;
const MAX_BASE_CHARS: usize = 200;

/// How many tasks an account may have going at once in one role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Limit {
    /// Automatic: only the tasks of that role count (tasks it hands out, or works on).
    Role(usize),
    /// The number the user set (`Instance::task_limit`): the sub-sessions open in the account
    /// and the tasks it hands out or works on count together.
    Total(usize),
    /// A helper account on automatic: no limit of its own; the main accounts that hand it
    /// tasks decide how many run.
    Open,
}

impl Limit {
    /// The number it allows, if any.
    pub(super) fn number(self) -> Option<usize> {
        match self {
            Self::Role(number) | Self::Total(number) => Some(number),
            Self::Open => None,
        }
    }
}

/// What one main account may do at once. Agents run as many tasks as the user lets them, so
/// these grow with what the main account's helpers can take (`docs/delegation.md`〈上限〉).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Caps {
    pub(super) active: Limit,
    pub(super) per_minute: usize,
}

/// How many tasks a helper account works on at once: the number set for it; on automatic,
/// as many as the main accounts give it.
pub(super) fn per_helper(setting: Option<u32>) -> Limit {
    setting.map_or(Limit::Open, |limit| {
        Limit::Total(usize::try_from(limit).unwrap_or(usize::MAX))
    })
}

/// From the main account's own setting, the accounts it lists and its agents' concurrency.
///
/// Automatic: tasks it hands out run up to its capacity, at least 4, where each listed
/// account counts as its own number (2 when automatic) and each agent as its concurrency;
/// delegations a minute as many (at least 10). Set to N: N for all its own work; delegations
/// scale with N, or with what its
/// helpers take when every one of them has a number and they take fewer.
pub(super) fn caps(
    setting: Option<u32>,
    helpers: impl IntoIterator<Item = Option<u32>>,
    agents: impl IntoIterator<Item = u32>,
) -> Caps {
    let helpers: Vec<Limit> = helpers.into_iter().map(per_helper).collect();
    let agents = agents
        .into_iter()
        .map(|concurrency| usize::try_from(concurrency).unwrap_or(usize::MAX));
    let (active, scale) = match setting {
        None => {
            let capacity = helpers
                .iter()
                .map(|helper| helper.number().unwrap_or(ACTIVE_PER_HELPER))
                .chain(agents)
                .fold(0, usize::saturating_add);
            (
                Limit::Role(capacity.clamp(ACTIVE_PER_LEADER, MAX_ACTIVE_PER_LEADER)),
                capacity,
            )
        }
        Some(limit) => {
            let limit = usize::try_from(limit).unwrap_or(usize::MAX);
            // A helper on automatic takes whatever this account gives it.
            let capacity = helpers
                .iter()
                .map(|helper| helper.number().unwrap_or(usize::MAX))
                .chain(agents)
                .fold(0, usize::saturating_add);
            (Limit::Total(limit), limit.min(capacity))
        }
    };
    Caps {
        active,
        per_minute: scale.clamp(DELEGATIONS_PER_MINUTE, MAX_DELEGATIONS_PER_MINUTE),
    }
}

/// Delegations (or starts) each main account, or each team, made in the last minute.
pub(super) struct RateLimit<K = InstanceId> {
    recent: HashMap<K, VecDeque<Instant>>,
}

impl<K> Default for RateLimit<K> {
    fn default() -> Self {
        Self {
            recent: HashMap::new(),
        }
    }
}

impl<K: Eq + std::hash::Hash> RateLimit<K> {
    /// How many more the minute allows.
    pub(super) fn remaining(&mut self, leader: K, now: Instant, limit: usize) -> usize {
        let recent = self.recent.entry(leader).or_default();
        while recent
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60))
        {
            recent.pop_front();
        }
        limit.saturating_sub(recent.len())
    }

    /// Counts one more delegation unless the minute already had `limit`.
    pub(super) fn admit(&mut self, leader: K, now: Instant, limit: usize) -> bool {
        let recent = self.recent.entry(leader).or_default();
        while recent
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60))
        {
            recent.pop_front();
        }
        if recent.len() >= limit {
            return false;
        }
        recent.push_back(now);
        true
    }
}

/// A task or a message for the helper: some text, at most 32 KiB.
pub(super) fn message(text: &str, what: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(format!("{what} is empty"));
    }
    if text.len() > MAX_TASK_BYTES {
        return Err(format!("{what} is longer than 32 KiB"));
    }
    if text.contains('\0') {
        return Err(format!("{what} contains a NUL character"));
    }
    Ok(())
}

/// One line of plain text.
pub(super) fn title(text: &str) -> Result<String, String> {
    let title = text.trim();
    if title.is_empty() {
        return Err("title is empty".into());
    }
    if title.chars().count() > MAX_TITLE_CHARS || title.chars().any(char::is_control) {
        return Err(format!(
            "title must be one line of at most {MAX_TITLE_CHARS} characters"
        ));
    }
    Ok(title.to_owned())
}

/// A model name or alias such as `opus`, `sonnet[1m]` or `claude-opus-4-1`.
pub(super) fn model(text: &str) -> Result<String, String> {
    let is_valid = !text.is_empty()
        && text.len() <= MAX_NAME_CHARS
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-[]".contains(&byte));
    is_valid
        .then(|| text.to_owned())
        .ok_or_else(|| "model is not a model name".into())
}

/// An effort as some helper spells it (lowercase letters); which ones fit is checked against
/// the helper's list.
pub(super) fn effort_word(text: &str) -> Result<String, String> {
    let is_word =
        !text.is_empty() && text.len() <= 20 && text.bytes().all(|byte| byte.is_ascii_lowercase());
    is_word
        .then(|| text.to_owned())
        .ok_or_else(|| "effort is not a reasoning effort".into())
}

/// Claude Code's efforts, for an account whose list was never read.
pub(super) fn effort(text: &str) -> Result<String, String> {
    cm_proto::is_claude_effort(text)
        .then(|| text.to_owned())
        .ok_or_else(|| {
            format!(
                "effort must be one of {}",
                cm_proto::CLAUDE_EFFORTS.join(", ")
            )
        })
}

/// A commit, branch or tag for `git rev-parse`; never an option.
pub(super) fn base(text: &str) -> Result<String, String> {
    let is_valid = !text.is_empty()
        && text.len() <= MAX_BASE_CHARS
        && !text.starts_with('-')
        && !text.contains("..")
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._/@^~-".contains(&byte));
    is_valid
        .then(|| text.to_owned())
        .ok_or_else(|| "base is not a commit, branch or tag name".into())
}

/// How long `wait` may wait.
pub(super) fn wait(milliseconds: Option<u64>) -> Duration {
    milliseconds.map_or(DEFAULT_WAIT, |milliseconds| {
        Duration::from_millis(milliseconds.min(MAX_WAIT_MS))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_ten_delegations_a_minute_per_main_account() {
        let mut limit = RateLimit::default();
        let (main, other) = (InstanceId::generate(), InstanceId::generate());
        let start = Instant::now();
        for _ in 0..DELEGATIONS_PER_MINUTE {
            assert!(limit.admit(main, start, DELEGATIONS_PER_MINUTE));
        }
        assert!(!limit.admit(
            main,
            start + Duration::from_secs(59),
            DELEGATIONS_PER_MINUTE
        ));
        assert!(
            limit.admit(other, start, DELEGATIONS_PER_MINUTE),
            "each account has its own minute"
        );
        assert!(limit.admit(
            main,
            start + Duration::from_secs(60),
            DELEGATIONS_PER_MINUTE
        ));
        assert!(
            limit.admit(main, start + Duration::from_secs(60), 30),
            "a larger limit"
        );
    }

    #[test]
    fn automatic_limits_grow_with_what_the_helpers_can_take() {
        let fixed = caps(None, [], []);
        assert_eq!((fixed.active, fixed.per_minute), (Limit::Role(4), 10));
        assert_eq!(caps(None, [None], []), fixed, "never below the old limits");
        let big = caps(None, [None, None], [30, 10]);
        assert_eq!((big.active, big.per_minute), (Limit::Role(44), 44));
        let huge = caps(None, [None, None], [u32::MAX, u32::MAX]);
        assert_eq!(
            (huge.active, huge.per_minute),
            (
                Limit::Role(MAX_ACTIVE_PER_LEADER),
                MAX_DELEGATIONS_PER_MINUTE
            ),
            "no overflow"
        );
    }

    #[test]
    fn a_helper_on_automatic_has_no_limit_of_its_own() {
        assert_eq!(per_helper(None), Limit::Open);
        assert_eq!(per_helper(None).number(), None);
        assert_eq!(per_helper(Some(5)), Limit::Total(5));
        assert_eq!(per_helper(Some(1024)), Limit::Total(1024));
    }

    #[test]
    fn an_automatic_main_account_counts_automatic_helpers_as_two() {
        let three = caps(None, [Some(5), None, Some(1)], [4]);
        assert_eq!(
            (three.active, three.per_minute),
            (Limit::Role(12), 12),
            "5 + 2 + 1 + 4"
        );
        assert_eq!(caps(None, [Some(1)], []), caps(None, [], []));
        assert_eq!(caps(None, [None], []), caps(None, [], []), "still 4 and 10");
    }

    #[test]
    fn a_number_set_for_the_main_account_is_its_limit() {
        let set = caps(Some(6), [None; 4], [4]);
        assert_eq!(
            (set.active, set.per_minute),
            (Limit::Total(6), 10),
            "delegations follow the 6, at least 10"
        );
        let open = caps(Some(20), [None], []);
        assert_eq!(
            (open.active, open.per_minute),
            (Limit::Total(20), 20),
            "a helper on automatic takes what it is given"
        );
        let small = caps(Some(20), [Some(2)], [1]);
        assert_eq!(
            small.per_minute, 10,
            "helpers that all set a number take 3, so the rest stay at their least"
        );
        let wide = caps(Some(20), [Some(20); 3], []);
        assert_eq!(wide.per_minute, 20);
        let one = caps(Some(1), [], []);
        assert_eq!((one.active, one.per_minute), (Limit::Total(1), 10));
        let most = caps(Some(1024), [None], []);
        assert_eq!(
            (most.active, most.per_minute),
            (Limit::Total(1024), MAX_DELEGATIONS_PER_MINUTE),
            "the ceilings still hold"
        );
    }

    #[test]
    fn tasks_must_be_text_of_at_most_32_kib() {
        assert!(message("Fix the login test", "task").is_ok());
        assert!(message("  \n", "task").is_err());
        assert!(message(&"x".repeat(MAX_TASK_BYTES), "task").is_ok());
        assert!(message(&"x".repeat(MAX_TASK_BYTES + 1), "task").is_err());
        assert!(message("a\0b", "task").is_err());
    }

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(title("  Fix login ").unwrap(), "Fix login");
        assert!(title("two\nlines").is_err());
        assert!(title("").is_err());
        assert!(title(&"x".repeat(121)).is_err());
    }

    #[test]
    fn options_never_become_command_line_flags() {
        for good in [
            "opus",
            "sonnet[1m]",
            "claude-opus-4-1",
            "us.anthropic.claude:1",
        ] {
            assert!(model(good).is_ok(), "{good}");
        }
        for bad in ["--dangerous", "op us", "a;b", ""] {
            assert!(model(bad).is_err(), "{bad}");
        }
        assert!(effort("high").is_ok());
        assert!(effort("--max").is_err());
        for good in ["HEAD", "main", "origin/main", "v1.2", "HEAD~2", "abc123^"] {
            assert!(base(good).is_ok(), "{good}");
        }
        for bad in ["--upload-pack=x", "a..b", "a b", "$(x)", ""] {
            assert!(base(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn waits_default_to_half_a_minute_and_stop_at_fifty_seconds() {
        assert_eq!(wait(None), Duration::from_secs(30));
        assert_eq!(wait(Some(120_000)), Duration::from_secs(50));
    }
}
