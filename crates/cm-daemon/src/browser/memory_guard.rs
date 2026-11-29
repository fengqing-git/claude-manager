//! Decides what to do when an account browser's processes together use too much memory: warn
//! first, then end the largest renderer (the page shows a crashed tab and the browser stays up),
//! and close the whole browser when that is not enough or not possible.

use std::collections::VecDeque;
use std::io;
use std::time::Duration;

use tokio::time::Instant;

/// The smallest limit, whatever the installed memory.
pub(super) const MINIMUM_LIMIT: u64 = 4 << 30;
/// Time for a killed renderer's memory to be returned before deciding again.
const COOLDOWN: Duration = Duration::from_secs(5);
/// More renderer kills than this within [`KILL_WINDOW`] close the browser instead.
const MAX_KILLS: usize = 3;
const KILL_WINDOW: Duration = Duration::from_secs(60);
/// How long the total may stay over the limit, whatever was ended meanwhile.
const OVER_LIMIT_GRACE: Duration = Duration::from_secs(20);

/// What a browser process is, from Chromium's `--type` switch; the main process has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Main,
    Renderer,
    Gpu,
    Utility,
    Other,
}

impl Role {
    pub(super) fn of_helper(kind: &str) -> Self {
        match kind {
            "renderer" => Self::Renderer,
            "gpu-process" => Self::Gpu,
            "utility" => Self::Utility,
            _ => Self::Other,
        }
    }

    /// A helper's role from its Windows command line.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub(super) fn from_command_line(line: &str) -> Self {
        line.split_ascii_whitespace()
            .find_map(|word| word.trim_matches('"').strip_prefix("--type="))
            .map_or(Self::Other, Self::of_helper)
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Renderer => "renderer",
            Self::Gpu => "gpu",
            Self::Utility => "utility",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sample {
    pub(super) pid: u32,
    pub(super) role: Role,
    pub(super) bytes: u64,
}

/// A quarter of the installed memory, and never less than [`MINIMUM_LIMIT`].
pub(super) fn limit_for(physical: u64) -> u64 {
    (physical / 4).max(MINIMUM_LIMIT)
}

/// Measures each process; ones that exited or could not be read meanwhile are left out.
pub(super) fn measure(
    processes: impl IntoIterator<Item = (u32, Role)>,
    mut footprint: impl FnMut(u32) -> io::Result<Option<u64>>,
) -> Vec<Sample> {
    processes
        .into_iter()
        .filter_map(|(pid, role)| {
            let bytes = footprint(pid).ok().flatten()?;
            Some(Sample { pid, role, bytes })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    /// The total reached most of the limit; nothing is ended yet.
    Warn,
    KillRenderer(u32),
    Close(CloseReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CloseReason {
    /// The largest process is one the browser cannot lose: main, GPU, a utility or unknown.
    LargestIsNotRenderer,
    RepeatedRendererKills,
    OverLimitTooLong,
}

impl CloseReason {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::LargestIsNotRenderer => "largest_is_not_renderer",
            Self::RepeatedRendererKills => "repeated_renderer_kills",
            Self::OverLimitTooLong => "over_limit_too_long",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Verdict {
    pub(super) action: Action,
    pub(super) total: u64,
    pub(super) largest: Sample,
}

pub(super) struct Guard {
    limit: u64,
    is_warned: bool,
    over_since: Option<Instant>,
    quiet_until: Option<Instant>,
    kills: VecDeque<Instant>,
}

impl Guard {
    pub(super) fn new(limit: u64) -> Self {
        Self {
            limit,
            is_warned: false,
            over_since: None,
            quiet_until: None,
            kills: VecDeque::new(),
        }
    }

    /// Warns at 80% of the limit, and again only after the total fell below 70%.
    fn warning_level(&self) -> u64 {
        self.limit / 10 * 8
    }

    fn rearm_level(&self) -> u64 {
        self.limit / 10 * 7
    }

    pub(super) fn decide(&mut self, samples: &[Sample], now: Instant) -> Option<Verdict> {
        let total = samples
            .iter()
            .fold(0u64, |sum, sample| sum.saturating_add(sample.bytes));
        let largest = samples.iter().copied().max_by_key(|sample| sample.bytes)?;
        let verdict = |action| {
            Some(Verdict {
                action,
                total,
                largest,
            })
        };
        if total < self.rearm_level() {
            self.is_warned = false;
        }
        if total <= self.limit {
            self.over_since = None;
            if self.is_warned || total < self.warning_level() {
                return None;
            }
            self.is_warned = true;
            return verdict(Action::Warn);
        }
        // Ending something tells the user more than a warning would.
        self.is_warned = true;
        let since = *self.over_since.get_or_insert(now);
        if now.duration_since(since) >= OVER_LIMIT_GRACE {
            return verdict(Action::Close(CloseReason::OverLimitTooLong));
        }
        if self.quiet_until.is_some_and(|until| now < until) {
            return None;
        }
        if largest.role != Role::Renderer {
            return verdict(Action::Close(CloseReason::LargestIsNotRenderer));
        }
        while self
            .kills
            .front()
            .is_some_and(|at| now.duration_since(*at) >= KILL_WINDOW)
        {
            self.kills.pop_front();
        }
        if self.kills.len() >= MAX_KILLS {
            return verdict(Action::Close(CloseReason::RepeatedRendererKills));
        }
        self.kills.push_back(now);
        self.quiet_until = Some(now + COOLDOWN);
        verdict(Action::KillRenderer(largest.pid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;
    const LIMIT: u64 = 10 * GIB;

    fn sample(pid: u32, role: Role, gib: u64) -> Sample {
        Sample {
            pid,
            role,
            bytes: gib * GIB,
        }
    }

    /// A browser at `renderer` GiB in its largest renderer, plus 1 GiB of main process.
    fn browser(renderer: u64) -> Vec<Sample> {
        vec![
            sample(1, Role::Main, 1),
            sample(2, Role::Renderer, renderer),
        ]
    }

    fn action(guard: &mut Guard, samples: &[Sample], now: Instant) -> Option<Action> {
        guard.decide(samples, now).map(|verdict| verdict.action)
    }

    #[test]
    fn limit_is_a_quarter_of_memory_but_at_least_four_gib() {
        assert_eq!(limit_for(8 * GIB), 4 * GIB);
        assert_eq!(limit_for(16 * GIB), 4 * GIB);
        assert_eq!(limit_for(36 * GIB), 9 * GIB);
        assert_eq!(limit_for(128 * GIB), 32 * GIB);
        assert_eq!(limit_for(0), MINIMUM_LIMIT);
    }

    #[test]
    fn does_nothing_while_well_under_the_limit() {
        let mut guard = Guard::new(LIMIT);
        assert_eq!(action(&mut guard, &browser(6), Instant::now()), None);
        assert_eq!(action(&mut guard, &[], Instant::now()), None);
    }

    #[test]
    fn warns_once_near_the_limit_and_again_only_after_falling_back() {
        let mut guard = Guard::new(LIMIT);
        let now = Instant::now();
        assert_eq!(action(&mut guard, &browser(7), now), Some(Action::Warn));
        assert_eq!(action(&mut guard, &browser(8), now), None);
        assert_eq!(action(&mut guard, &browser(6), now), None);
        assert_eq!(action(&mut guard, &browser(7), now), None);
        assert_eq!(action(&mut guard, &browser(5), now), None);
        assert_eq!(action(&mut guard, &browser(8), now), Some(Action::Warn));
    }

    #[test]
    fn kills_the_largest_renderer_over_the_limit() {
        let mut guard = Guard::new(LIMIT);
        let samples = [
            sample(1, Role::Main, 1),
            sample(2, Role::Renderer, 3),
            sample(3, Role::Renderer, 6),
            sample(4, Role::Gpu, 1),
        ];
        let verdict = guard.decide(&samples, Instant::now()).unwrap();
        assert_eq!(verdict.action, Action::KillRenderer(3));
        assert_eq!(verdict.total, 11 * GIB);
        assert_eq!(verdict.largest, sample(3, Role::Renderer, 6));
    }

    #[test]
    fn closes_when_the_largest_process_is_not_a_renderer() {
        for role in [Role::Main, Role::Gpu, Role::Utility, Role::Other] {
            let mut guard = Guard::new(LIMIT);
            let samples = [sample(1, role, 8), sample(2, Role::Renderer, 3)];
            assert_eq!(
                action(&mut guard, &samples, Instant::now()),
                Some(Action::Close(CloseReason::LargestIsNotRenderer)),
                "{role:?}"
            );
        }
    }

    #[test]
    fn waits_for_memory_to_be_returned_after_a_kill() {
        let mut guard = Guard::new(LIMIT);
        let start = Instant::now();
        assert_eq!(
            action(&mut guard, &browser(10), start),
            Some(Action::KillRenderer(2))
        );
        for second in 1..5 {
            let now = start + Duration::from_secs(second);
            assert_eq!(action(&mut guard, &browser(10), now), None);
        }
        let gpu = [sample(1, Role::Main, 1), sample(5, Role::Gpu, 11)];
        assert_eq!(
            action(&mut guard, &gpu, start + Duration::from_secs(4)),
            None
        );
        assert_eq!(
            action(&mut guard, &browser(10), start + COOLDOWN),
            Some(Action::KillRenderer(2))
        );
    }

    #[test]
    fn a_renderer_gone_by_the_next_sample_frees_its_memory_and_rearms_the_warning() {
        let mut guard = Guard::new(LIMIT);
        let start = Instant::now();
        assert_eq!(
            action(&mut guard, &browser(10), start),
            Some(Action::KillRenderer(2))
        );
        // The renderer exited between listing and measuring; only main is left.
        let after = measure([(1, Role::Main), (2, Role::Renderer)], |pid| {
            Ok((pid == 1).then_some(GIB))
        });
        assert_eq!(after, vec![sample(1, Role::Main, 1)]);
        assert_eq!(
            action(&mut guard, &after, start + Duration::from_secs(1)),
            None
        );
        assert_eq!(
            action(&mut guard, &browser(7), start + Duration::from_secs(30)),
            Some(Action::Warn)
        );
    }

    #[test]
    fn repeated_kills_in_a_short_time_close_the_browser() {
        let mut guard = Guard::new(LIMIT);
        let start = Instant::now();
        let mut now = start;
        for _ in 0..MAX_KILLS {
            assert_eq!(
                action(&mut guard, &browser(10), now),
                Some(Action::KillRenderer(2))
            );
            now += COOLDOWN;
            assert_eq!(action(&mut guard, &browser(1), now), None);
        }
        assert_eq!(
            action(&mut guard, &browser(10), now),
            Some(Action::Close(CloseReason::RepeatedRendererKills))
        );
    }

    #[test]
    fn kills_spread_over_time_do_not_add_up() {
        let mut guard = Guard::new(LIMIT);
        let mut now = Instant::now();
        for _ in 0..MAX_KILLS * 3 {
            assert_eq!(
                action(&mut guard, &browser(10), now),
                Some(Action::KillRenderer(2))
            );
            now += COOLDOWN;
            assert_eq!(action(&mut guard, &browser(1), now), None);
            now += KILL_WINDOW / MAX_KILLS as u32;
        }
    }

    #[test]
    fn staying_over_the_limit_too_long_closes_the_browser() {
        let mut guard = Guard::new(LIMIT);
        let start = Instant::now();
        assert_eq!(
            action(&mut guard, &browser(10), start),
            Some(Action::KillRenderer(2))
        );
        assert_eq!(
            action(&mut guard, &browser(10), start + OVER_LIMIT_GRACE),
            Some(Action::Close(CloseReason::OverLimitTooLong))
        );
    }

    #[test]
    fn measuring_skips_processes_that_exited_or_cannot_be_read() {
        let samples = measure(
            [(1, Role::Main), (2, Role::Renderer), (3, Role::Gpu)],
            |pid| match pid {
                1 => Ok(Some(5)),
                2 => Ok(None),
                _ => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
            },
        );
        assert_eq!(
            samples,
            vec![Sample {
                pid: 1,
                role: Role::Main,
                bytes: 5
            }]
        );
    }

    #[test]
    fn reads_roles_from_chromium_switches() {
        assert_eq!(Role::of_helper("renderer"), Role::Renderer);
        assert_eq!(Role::of_helper("gpu-process"), Role::Gpu);
        assert_eq!(Role::of_helper("utility"), Role::Utility);
        assert_eq!(Role::of_helper("crashpad-handler"), Role::Other);
        assert_eq!(
            Role::from_command_line(
                r#""C:\Program Files\Core\chrome.exe" --type=renderer --lang=zh-TW"#
            ),
            Role::Renderer
        );
        assert_eq!(
            Role::from_command_line(
                "chrome.exe --type=utility --utility-sub-type=network.mojom.NetworkService"
            ),
            Role::Utility
        );
        assert_eq!(
            Role::from_command_line("chrome.exe --user-data-dir=x"),
            Role::Other
        );
    }
}
