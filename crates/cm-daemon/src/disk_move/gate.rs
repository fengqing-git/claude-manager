//! Points where tests of the `fake` build stop a move: to look at what is there, to let the step
//! fail, or to end the daemon there. Elsewhere nothing ever stops here.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::daemon::Daemon;

/// What a move, or going back on one, just did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovePoint {
    /// It is this move's turn.
    Waiting,
    /// The disk is kept from starting.
    Holding,
    /// The place takes the disk, and nothing is in the way.
    Checking,
    /// Some of the files' content is written.
    Copying,
    Copied,
    Verified,
    /// The copy is about to get its final name.
    Naming,
    /// The copy has its final name.
    Renamed,
    /// The copy is about to say what it is about to be, whether or not the move is given up on
    /// meanwhile.
    Marking,
    /// The copy says what it is about to be; the account's disk is still the original.
    Marked,
    /// The account's disk is the copy. Failing here is a change that was made and reported as
    /// failed.
    Switched,
    /// Linux started from the copy and stopped again.
    Confirmed,
    /// The original stays for now, and clients are about to hear how much it takes.
    Measuring,
    /// A folder that nothing needs is about to get another name, if somebody still waits for that.
    Discarding,
    /// It has another name, and nobody heard of that yet.
    Discarded,
    /// The original has another name and waits to be erased.
    Trashed,
    /// One file of a folder nothing needs is erased.
    Erasing,
    /// Going back: the original is about to lose its marker, if somebody still waits for that.
    BackMarking,
    /// Going back: the original has no marker any more, and the account's disk is still the copy.
    BackMarked,
    /// Going back: the account's disk is the original again. Fails like [`Self::Switched`].
    WentBack,
    /// Going back: the database knows that the copy is to go.
    BackRecorded,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Gates {
    #[cfg_attr(
        not(all(feature = "fake", unix)),
        expect(dead_code, reason = "only tests of the fake build stop a move")
    )]
    data: PathBuf,
    shutdown: CancellationToken,
}

impl Gates {
    pub(super) fn of(daemon: &Daemon) -> Self {
        Self {
            data: daemon.paths.data_dir().to_owned(),
            shutdown: daemon.shutdown.clone(),
        }
    }

    /// How long file work may hang that is given up on after `limit`.
    pub(super) fn patience(&self, limit: Duration) -> Duration {
        #[cfg(all(feature = "fake", unix))]
        if closed::gives_up_soon(&self.data) {
            return Duration::from_millis(200);
        }
        limit
    }

    /// Fails with `Interrupted` when the daemon ends: everything is to stay as it is.
    pub(super) async fn pass(&self, point: MovePoint) -> io::Result<()> {
        #[cfg(all(feature = "fake", unix))]
        if let Some(gate) = closed::take(&self.data, point) {
            gate.reached.cancel();
            tokio::select! {
                () = gate.open.cancelled() => {}
                () = self.shutdown.cancelled() => {}
            }
            gate.outcome()?;
        }
        let _ = point;
        self.check()
    }

    /// [`Self::pass`] for file work. Blocks.
    pub(super) fn pass_blocking(&self, point: MovePoint) -> io::Result<()> {
        #[cfg(all(feature = "fake", unix))]
        if let Some(gate) = closed::take(&self.data, point) {
            gate.reached.cancel();
            while !gate.open.is_cancelled() && !self.shutdown.is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            gate.outcome()?;
        }
        let _ = point;
        self.check()
    }

    fn check(&self) -> io::Result<()> {
        if self.shutdown.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }
}

/// Whether a copy of `home` in `there` can share its blocks. `data` is the data folder.
pub(super) fn clones_for_free(data: &Path, home: &Path, there: &Path) -> bool {
    #[cfg(all(feature = "fake", unix))]
    if closed::copies_in_full(data) {
        return false;
    }
    let _ = data;
    cm_vm::disk::clones_for_free(home, there)
}

/// Fails where a test lets waiting for `folder` to be on its disk fail.
pub(super) fn check_flush(folder: &Path) -> io::Result<()> {
    #[cfg(all(feature = "fake", unix))]
    closed::check_flush(folder)?;
    let _ = folder;
    Ok(())
}

#[cfg(all(feature = "fake", unix))]
pub use closed::{
    FlushFault, Impatience, MoveGate, copy_in_full, fail_flushes_of, give_up_soon, stop_moves_at,
};

#[cfg(all(feature = "fake", unix))]
mod closed {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

    use tokio_util::sync::CancellationToken;

    use super::MovePoint;

    static CLOSED: Mutex<Vec<(PathBuf, MovePoint, Arc<Gate>)>> = Mutex::new(Vec::new());
    static FAULTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    static COPYING_IN_FULL: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    static GIVING_UP_SOON: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    #[derive(Default)]
    pub(super) struct Gate {
        pub(super) reached: CancellationToken,
        pub(super) open: CancellationToken,
        failure: OnceLock<io::ErrorKind>,
    }

    impl Gate {
        pub(super) fn outcome(&self) -> io::Result<()> {
            self.failure
                .get()
                .map_or(Ok(()), |kind| Err((*kind).into()))
        }
    }

    /// Holds a move at one point; see [`stop_moves_at`].
    pub struct MoveGate(Arc<Gate>);

    impl MoveGate {
        /// Waits until a move stands at the point.
        pub async fn reached(&self) {
            self.0.reached.cancelled().await;
        }

        pub fn go_on(self) {
            self.0.open.cancel();
        }

        /// Lets what was done at the point fail with `kind`.
        pub fn fail(self, kind: io::ErrorKind) {
            let _ = self.0.failure.set(kind);
            self.0.open.cancel();
        }
    }

    /// The next move that gets to `point`, on the daemon whose data folder is `data`, waits there
    /// until [`MoveGate::go_on`] or [`MoveGate::fail`]. A daemon that ends meanwhile leaves
    /// everything as it is then.
    pub fn stop_moves_at(data: &Path, point: MovePoint) -> MoveGate {
        let gate = Arc::new(Gate::default());
        lock(&CLOSED).push((data.to_owned(), point, Arc::clone(&gate)));
        MoveGate(gate)
    }

    pub(super) fn take(data: &Path, point: MovePoint) -> Option<Arc<Gate>> {
        let mut closed = lock(&CLOSED);
        let at = closed
            .iter()
            .position(|(folder, at, _)| folder == data && *at == point)?;
        Some(closed.remove(at).2)
    }

    /// From now on moves of the daemon whose data folder is `data` copy every byte, as from one
    /// disk to another.
    pub fn copy_in_full(data: &Path) {
        lock(&COPYING_IN_FULL).push(data.to_owned());
    }

    pub(super) fn copies_in_full(data: &Path) -> bool {
        lock(&COPYING_IN_FULL).iter().any(|folder| folder == data)
    }

    /// Until it is dropped, [`give_up_soon`] holds.
    pub struct Impatience(PathBuf);

    impl Drop for Impatience {
        fn drop(&mut self) {
            lock(&GIVING_UP_SOON).retain(|folder| *folder != self.0);
        }
    }

    /// Lets moves of the daemon whose data folder is `data` not wait for minutes before they give
    /// up on a disk that does not answer.
    pub fn give_up_soon(data: &Path) -> Impatience {
        lock(&GIVING_UP_SOON).push(data.to_owned());
        Impatience(data.to_owned())
    }

    pub(super) fn gives_up_soon(data: &Path) -> bool {
        lock(&GIVING_UP_SOON).iter().any(|folder| folder == data)
    }

    /// Until it is dropped, [`fail_flushes_of`] holds.
    pub struct FlushFault(PathBuf);

    impl Drop for FlushFault {
        fn drop(&mut self) {
            lock(&FAULTS).retain(|folder| *folder != self.0);
        }
    }

    /// Lets every wait for `folder` to be on its disk fail, as when the disk goes bad. With the
    /// data folder, that is the wait for the database.
    pub fn fail_flushes_of(folder: &Path) -> FlushFault {
        lock(&FAULTS).push(folder.to_owned());
        FlushFault(folder.to_owned())
    }

    pub(super) fn check_flush(folder: &Path) -> io::Result<()> {
        if lock(&FAULTS).iter().any(|faulty| faulty == folder) {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        Ok(())
    }

    fn lock<T>(list: &Mutex<T>) -> MutexGuard<'_, T> {
        list.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
