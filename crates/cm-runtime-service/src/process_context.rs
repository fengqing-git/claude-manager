use std::io;

use crate::startup_diagnostics::StartupStage;

pub(crate) fn with_context<G, T>(
    enter: impl FnOnce() -> io::Result<G>,
    operation: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    let _context = enter().at("impersonate process owner")?;
    operation().at("CreateProcessAsUserW suspended")
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    struct Context<'a> {
        events: &'a RefCell<Vec<&'static str>>,
        last_error: &'a Cell<i32>,
    }

    impl Drop for Context<'_> {
        fn drop(&mut self) {
            self.events.borrow_mut().push("restore");
            self.last_error.set(999);
        }
    }

    #[test]
    fn failed_entry_never_launches_a_process() {
        let called = Cell::new(false);
        let error = with_context(
            || Err::<(), _>(io::Error::from_raw_os_error(5)),
            || {
                called.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert!(!called.get());
        assert!(
            error
                .to_string()
                .contains("impersonate process owner: Windows error 5")
        );
    }

    #[test]
    fn a_successful_launch_restores_context_before_returning() {
        let events = RefCell::new(Vec::new());
        let last_error = Cell::new(0);
        let value = with_context(
            || {
                events.borrow_mut().push("enter");
                Ok(Context {
                    events: &events,
                    last_error: &last_error,
                })
            },
            || {
                events.borrow_mut().push("launch");
                Ok(42)
            },
        )
        .unwrap();
        events.borrow_mut().push("after");
        assert_eq!(value, 42);
        assert_eq!(*events.borrow(), ["enter", "launch", "restore", "after"]);
    }

    #[test]
    fn a_failed_launch_keeps_its_error_before_restoring_context() {
        let events = RefCell::new(Vec::new());
        let last_error = Cell::new(0);
        let error = with_context(
            || {
                events.borrow_mut().push("enter");
                Ok(Context {
                    events: &events,
                    last_error: &last_error,
                })
            },
            || {
                events.borrow_mut().push("launch");
                last_error.set(2);
                Err::<(), _>(io::Error::from_raw_os_error(last_error.get()))
            },
        )
        .unwrap_err();
        events.borrow_mut().push("after");
        assert_eq!(last_error.get(), 999);
        assert_eq!(*events.borrow(), ["enter", "launch", "restore", "after"]);
        let detail = error.to_string();
        assert!(detail.contains("CreateProcessAsUserW suspended: Windows error 2 (0x00000002)"));
        assert!(!detail.contains("999"));
    }
}
