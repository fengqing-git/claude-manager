//! Starting QEMU with `kernel-irqchip=on` and falling back to its own APIC when that start fails.
//! The pre-checks in `linux_cpu_policy::kernel_irqchip` cannot see every failure (QEMU exits when
//! `WHvSetPartitionProperty(LocalApicEmulationMode)` is refused), so a refused start is retried
//! once without the option and the option stays off for the rest of the process.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// How a QEMU started with the option looked before the first byte of its QMP greeting.
pub(crate) enum Start {
    Running,
    /// `stderr` is what it had written, taken without consuming it.
    Exited {
        stderr: String,
    },
}

/// QEMU's own wording (`whpx-all.c`), printed when the option is required and cannot be had.
pub(crate) fn refused(stderr: &str) -> bool {
    stderr.contains("kernel irqchip requested, but unavailable")
        || stderr.contains("Failed to enable kernel irqchip")
}

/// The end of `bytes`, at most `max` of them, as text; a cut inside a character is repaired.
pub(crate) fn tail(bytes: &[u8], max: usize) -> String {
    String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(max)..]).into_owned()
}

/// How many starts in a row the option must be the only difference in before it is dropped
/// without QEMU saying it refused.
const UNEXPLAINED_STRIKES: u8 = 2;

/// Remembers, for the life of the process, that the option must stay off.
pub(crate) struct Fallback {
    disabled: AtomicBool,
    strikes: AtomicU8,
}

impl Fallback {
    pub(crate) const fn new() -> Self {
        Self {
            disabled: AtomicBool::new(false),
            strikes: AtomicU8::new(0),
        }
    }

    pub(crate) fn disabled(&self) -> bool {
        self.disabled.load(Ordering::Relaxed)
    }

    /// True for the one call that turns it off, which is the one that reports it.
    fn disable(&self) -> bool {
        self.disabled
            .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }
}

fn refusal_line(stderr: &str) -> &str {
    let line = stderr
        .lines()
        .find(|line| refused(line))
        .unwrap_or_default();
    line.find("WHPX:").map_or(line, |at| &line[at..])
}

/// Starts with `decided && !disabled`; if that start exits before QEMU is ready, starts once
/// more without the option and also returns what the first start wrote to stderr, for the
/// caller to show. The option is switched off for good as soon as QEMU's stderr says it refused
/// it, or when two option starts in a row exit while the plain start after each gets ready.
/// `report` gets the reason, once per process, when that happens.
pub(crate) fn start<G>(
    decided: bool,
    fallback: &Fallback,
    mut spawn: impl FnMut(bool) -> io::Result<G>,
    mut probe: impl FnMut(&mut G) -> Start,
    mut report: impl FnMut(&str),
) -> io::Result<(G, Option<String>)> {
    let on = decided && !fallback.disabled();
    let mut guest = spawn(on)?;
    if !on {
        return Ok((guest, None));
    }
    let Start::Exited { stderr } = probe(&mut guest) else {
        fallback.strikes.store(0, Ordering::Relaxed);
        return Ok((guest, None));
    };
    drop(guest);
    let mut retry = spawn(false)?;
    let reason = if refused(&stderr) {
        Some(format!(
            "QEMU refused kernel-irqchip=on; Linux guests start without it until the service \
             restarts: {}",
            refusal_line(&stderr).chars().take(300).collect::<String>()
        ))
    } else if matches!(probe(&mut retry), Start::Running)
        && fallback.strikes.fetch_add(1, Ordering::Relaxed) + 1 >= UNEXPLAINED_STRIKES
    {
        Some(
            "QEMU exited at startup with kernel-irqchip=on twice in a row but started without \
             it; Linux guests start without it until the service restarts"
                .to_owned(),
        )
    } else {
        None
    };
    if let Some(reason) = reason
        && fallback.disable()
    {
        report(&reason);
    }
    Ok((retry, Some(stderr)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const REFUSAL: &str =
        "C:\\Program Files\\x\\cm-sandbox.exe: WHPX: kernel irqchip requested, but unavailable\n";

    struct Run {
        result: io::Result<(bool, Option<String>)>,
        spawned: Vec<bool>,
        reports: Vec<String>,
    }

    fn run(decided: bool, fallback: &Fallback, outcomes: &[Start]) -> Run {
        let spawned = RefCell::new(Vec::new());
        let reports = RefCell::new(Vec::new());
        let mut next = outcomes.iter();
        let result = start(
            decided,
            fallback,
            |on| {
                spawned.borrow_mut().push(on);
                Ok(on)
            },
            |_| match next.next() {
                Some(Start::Running) | None => Start::Running,
                Some(Start::Exited { stderr }) => Start::Exited {
                    stderr: stderr.clone(),
                },
            },
            |reason| reports.borrow_mut().push(reason.to_owned()),
        );
        Run {
            result,
            spawned: spawned.into_inner(),
            reports: reports.into_inner(),
        }
    }

    fn exited(text: &str) -> Start {
        Start::Exited {
            stderr: text.to_owned(),
        }
    }

    #[test]
    fn a_start_that_runs_keeps_the_option() {
        let fallback = Fallback::new();
        let run = run(true, &fallback, &[Start::Running]);
        assert_eq!(run.result.unwrap(), (true, None));
        assert_eq!(run.spawned, [true]);
        assert!(run.reports.is_empty() && !fallback.disabled());
    }

    #[test]
    fn a_refusal_is_remembered_at_once_and_reported_with_only_qemus_line() {
        let fallback = Fallback::new();
        let first = run(true, &fallback, &[exited(REFUSAL)]);
        assert_eq!(first.spawned, [true, false]);
        assert_eq!(first.result.unwrap(), (false, Some(REFUSAL.to_owned())));
        assert_eq!(
            first.reports,
            [
                "QEMU refused kernel-irqchip=on; Linux guests start without it until the \
                 service restarts: WHPX: kernel irqchip requested, but unavailable"
            ]
        );
        assert!(fallback.disabled());
        let next = run(true, &fallback, &[]);
        assert_eq!(next.spawned, [false]);
        assert!(next.reports.is_empty());
    }

    #[test]
    fn an_unexplained_exit_needs_two_in_a_row_and_the_report_has_no_stderr() {
        let fallback = Fallback::new();
        let one = run(
            true,
            &fallback,
            &[exited("C:\\Users\\someone\\x\n"), Start::Running],
        );
        assert_eq!(one.spawned, [true, false]);
        assert!(one.reports.is_empty() && !fallback.disabled());
        let two = run(true, &fallback, &[exited("boom\n"), Start::Running]);
        assert_eq!(two.spawned, [true, false]);
        assert_eq!(two.reports.len(), 1);
        assert!(!two.reports[0].contains("boom") && !two.reports[0].contains("someone"));
        assert!(fallback.disabled());
        assert_eq!(run(true, &fallback, &[]).spawned, [false]);
    }

    #[test]
    fn a_start_that_runs_in_between_resets_the_count() {
        let fallback = Fallback::new();
        run(true, &fallback, &[exited("boom\n"), Start::Running]);
        run(true, &fallback, &[Start::Running]);
        run(true, &fallback, &[exited("boom\n"), Start::Running]);
        assert!(!fallback.disabled());
    }

    #[test]
    fn a_failure_the_option_did_not_cause_leaves_it_on_and_keeps_the_first_stderr() {
        let fallback = Fallback::new();
        let run = run(
            true,
            &fallback,
            &[exited("bad disk\n"), exited("bad disk, again\n")],
        );
        assert_eq!(run.spawned, [true, false]);
        assert_eq!(run.result.unwrap().1.as_deref(), Some("bad disk\n"));
        assert!(run.reports.is_empty() && !fallback.disabled());
    }

    #[test]
    fn the_report_is_made_once_even_if_the_option_fails_again_before_it_is_seen_off() {
        let fallback = Fallback::new();
        let a = run(true, &fallback, &[exited(REFUSAL)]);
        assert_eq!(a.reports.len(), 1);
        assert!(!fallback.disable());
    }

    #[test]
    fn nothing_changes_where_the_option_was_not_chosen() {
        let fallback = Fallback::new();
        let run = run(false, &fallback, &[exited(REFUSAL)]);
        assert_eq!(run.result.unwrap(), (false, None));
        assert_eq!(run.spawned, [false]);
        assert!(run.reports.is_empty() && !fallback.disabled());
    }

    #[test]
    fn only_qemus_refusal_wording_counts() {
        assert!(refused(REFUSAL));
        assert!(refused("WHPX: Failed to enable kernel irqchip hr=80070057"));
        assert!(!refused("WHPX: No accelerator found"));
    }

    #[test]
    fn the_tail_keeps_the_end_and_repairs_a_cut_character() {
        assert_eq!(tail(b"abcdef", 3), "def");
        assert_eq!(tail(b"abc", 10), "abc");
        let text = "错误";
        assert!(tail(text.as_bytes(), 4).ends_with('误'));
    }
}
