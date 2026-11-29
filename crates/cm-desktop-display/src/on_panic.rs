//! Something to do when a thread panics, for threads the session cannot go on without.

/// Runs its action when dropped while the thread unwinds from a panic, never otherwise.
pub(crate) struct OnPanic<F: FnMut()>(pub F);

impl<F: FnMut()> Drop for OnPanic<F> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            (self.0)();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn acts_when_the_thread_panics() {
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _guard = OnPanic(|| {
                let _ = sender.send("ended");
            });
            panic!("a frame writer bug");
        });
        assert!(thread.join().is_err());
        assert_eq!(receiver.try_recv(), Ok("ended"));
    }

    #[test]
    fn does_nothing_on_a_normal_return() {
        let (sender, receiver) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let _guard = OnPanic(|| {
                let _ = sender.send(());
            });
        })
        .join()
        .unwrap();
        assert!(receiver.try_recv().is_err());
    }
}
