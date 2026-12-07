//! Starting QEMU with `kernel-irqchip=on` and falling back to its own APIC when that start fails.
//! The pre-checks in `linux_cpu_policy::kernel_irqchip` cannot see every failure (QEMU exits when
//! `WHvSetPartitionProperty(LocalApicEmulationMode)` is refused), so a refused start is retried
//! once without the option and the option stays off for the rest of the process.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

/// How a QEMU started with the option looked before the first byte of its QMP greeting.
pub(crate) enum Start {
    Running,
    Exited { stderr: String },
}

/// QEMU's own wording (`whpx-all.c`), printed when the option is required and cannot be had.
pub(crate) fn refused(stderr: &str) -> bool {
    stderr.contains("kernel irqchip requested, but unavailable")
        || stderr.contains("Failed to enable kernel irqchip")
}

/// Remembers, for the life of the process, that the option must stay off.
pub(crate) struct Fallback(AtomicBool);

impl Fallback {
    pub(crate) const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    pub(crate) fn disabled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Starts with `decided && !disabled`; if that start exits before QEMU is ready, starts once
/// more without the option. The option is switched off for good when QEMU said it refused it, or
/// when the plain start then gets ready (so the option, not the guest, was the problem).
/// `report` gets the reason once, when that happens.
pub(crate) fn start<G>(
    decided: bool,
    fallback: &Fallback,
    mut spawn: impl FnMut(bool) -> io::Result<G>,
    mut probe: impl FnMut(&mut G) -> Start,
    mut report: impl FnMut(&str),
) -> io::Result<G> {
    let on = decided && !fallback.disabled();
    let mut guest = spawn(on)?;
    if !on {
        return Ok(guest);
    }
    let Start::Exited { stderr } = probe(&mut guest) else {
        return Ok(guest);
    };
    drop(guest);
    let mut retry = spawn(false)?;
    let reason = if refused(&stderr) {
        Some("QEMU refused kernel-irqchip=on")
    } else if matches!(probe(&mut retry), Start::Running) {
        Some("QEMU exited at startup with kernel-irqchip=on but started without it")
    } else {
        None
    };
    if let Some(reason) = reason {
        fallback.0.store(true, Ordering::Relaxed);
        report(&format!(
            "{reason}; Linux guests start without it until the service restarts: {}",
            stderr
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("no output")
                .chars()
                .take(300)
                .collect::<String>()
        ));
    }
    Ok(retry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const REFUSAL: &str = "WHPX: kernel irqchip requested, but unavailable\n";

    fn run(
        decided: bool,
        fallback: &Fallback,
        outcomes: &[Start],
    ) -> (io::Result<bool>, Vec<bool>, Vec<String>) {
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
        (result, spawned.into_inner(), reports.into_inner())
    }

    fn exited(text: &str) -> Start {
        Start::Exited {
            stderr: text.to_owned(),
        }
    }

    #[test]
    fn a_start_that_runs_keeps_the_option() {
        let fallback = Fallback::new();
        let (result, spawned, reports) = run(true, &fallback, &[Start::Running]);
        assert!(result.unwrap());
        assert_eq!(spawned, [true]);
        assert!(reports.is_empty() && !fallback.disabled());
    }

    #[test]
    fn a_refusal_retries_without_the_option_and_remembers() {
        let fallback = Fallback::new();
        let (result, spawned, reports) = run(true, &fallback, &[exited(REFUSAL)]);
        assert!(!result.unwrap());
        assert_eq!(spawned, [true, false]);
        assert_eq!(reports.len(), 1);
        assert!(reports[0].contains("refused") && reports[0].contains("kernel irqchip requested"));
        assert!(fallback.disabled());
        let (result, spawned, reports) = run(true, &fallback, &[]);
        assert!(!result.unwrap());
        assert_eq!(spawned, [false]);
        assert!(reports.is_empty());
    }

    #[test]
    fn an_unexplained_early_exit_is_blamed_on_the_option_only_if_the_plain_start_runs() {
        let fallback = Fallback::new();
        let (result, spawned, reports) = run(true, &fallback, &[exited("boom\n"), Start::Running]);
        assert!(!result.unwrap());
        assert_eq!(spawned, [true, false]);
        assert_eq!(reports.len(), 1);
        assert!(fallback.disabled());
    }

    #[test]
    fn a_failure_the_option_did_not_cause_leaves_it_on() {
        let fallback = Fallback::new();
        let (_, spawned, reports) = run(
            true,
            &fallback,
            &[exited("bad disk\n"), exited("bad disk\n")],
        );
        assert_eq!(spawned, [true, false]);
        assert!(reports.is_empty() && !fallback.disabled());
    }

    #[test]
    fn nothing_changes_where_the_option_was_not_chosen() {
        let fallback = Fallback::new();
        let (result, spawned, reports) = run(false, &fallback, &[exited(REFUSAL)]);
        assert!(!result.unwrap());
        assert_eq!(spawned, [false]);
        assert!(reports.is_empty() && !fallback.disabled());
    }

    #[test]
    fn only_qemus_refusal_wording_counts() {
        assert!(refused(REFUSAL));
        assert!(refused("WHPX: Failed to enable kernel irqchip hr=80070057"));
        assert!(!refused("WHPX: No accelerator found"));
    }
}
