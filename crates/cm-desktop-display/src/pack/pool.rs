//! Threads that wait between frames, each with its own worker: no thread is started or
//! stopped per frame. A frame gives them shared clones of the canvases it draws (`Shared`),
//! dropped before they report back, so the canvases are the caller's alone again afterwards.

use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use super::worker::{Band, Worker};
use crate::canvas::{Layer, Shared};
use crate::on_panic::OnPanic;

/// A frame for the helpers.
pub(super) struct Job {
    pub bands: Vec<Band>,
    pub layers: Vec<Shared>,
    pub next: AtomicUsize,
    pub timed: bool,
    /// Makes the helper's thread panic outside the band work.
    #[cfg(test)]
    pub dies: bool,
}

impl Job {
    pub fn new(bands: Vec<Band>, layers: Vec<Shared>, timed: bool) -> Self {
        Self {
            bands,
            layers,
            next: AtomicUsize::new(0),
            timed,
            #[cfg(test)]
            dies: false,
        }
    }
}

#[derive(Default)]
pub(super) struct Slot {
    job: Option<Arc<Job>>,
    /// Away while its helper works on a frame.
    pub worker: Option<Worker>,
    is_busy: bool,
    /// Given the current frame, so `finish` waits for it.
    took: bool,
    is_closing: bool,
    /// Its thread ended: it takes no more frames.
    is_gone: bool,
}

#[derive(Default)]
struct Shelf {
    slot: Mutex<Slot>,
    wake: Condvar,
    done: Condvar,
}

struct Helper {
    shelf: Arc<Shelf>,
    thread: Option<JoinHandle<()>>,
}

pub(super) struct Pool {
    helpers: Vec<Helper>,
}

impl Pool {
    /// Up to `count` helpers; a thread that cannot start is left out.
    pub fn new(count: usize) -> Self {
        let helpers = (0..count)
            .filter_map(|_| {
                let shelf = Arc::new(Shelf::default());
                let theirs = Arc::clone(&shelf);
                let thread = std::thread::Builder::new()
                    .name("cm-pack".into())
                    .spawn(move || serve(&theirs))
                    .ok()?;
                Some(Helper {
                    shelf,
                    thread: Some(thread),
                })
            })
            .collect();
        Self { helpers }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.helpers.len()
    }

    /// Gives `job` to up to `count` helpers whose threads still run; returns how many took it.
    pub fn start(&self, job: &Arc<Job>, count: usize) -> usize {
        let mut started = 0;
        for helper in &self.helpers {
            if started == count {
                break;
            }
            let mut slot = lock(&helper.shelf.slot);
            if slot.is_gone {
                continue;
            }
            slot.job = Some(Arc::clone(job));
            slot.is_busy = true;
            slot.took = true;
            helper.shelf.wake.notify_one();
            started += 1;
        }
        started
    }

    /// Waits for the helpers `start` gave the frame; holds their slots, workers inside.
    pub fn finish(&self) -> Vec<MutexGuard<'_, Slot>> {
        self.helpers
            .iter()
            .filter_map(|helper| {
                let mut slot = lock(&helper.shelf.slot);
                if !slot.took {
                    return None;
                }
                while slot.is_busy {
                    slot = helper
                        .shelf
                        .done
                        .wait(slot)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                slot.took = false;
                Some(slot)
            })
            .collect()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        for helper in &self.helpers {
            lock(&helper.shelf.slot).is_closing = true;
            helper.shelf.wake.notify_one();
        }
        for helper in &mut self.helpers {
            if let Some(thread) = helper.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

fn serve(shelf: &Shelf) {
    // A thread that ends for any reason must not leave the caller waiting for it.
    let _gone = OnPanic(|| {
        let mut slot = lock(&shelf.slot);
        slot.job = None;
        slot.is_busy = false;
        slot.is_gone = true;
        shelf.done.notify_all();
    });
    let mut slot = lock(&shelf.slot);
    loop {
        while slot.job.is_none() && !slot.is_closing {
            slot = shelf
                .wake
                .wait(slot)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if slot.is_closing {
            return;
        }
        let Some(job) = slot.job.take() else {
            continue;
        };
        let mut worker = slot.worker.take().unwrap_or_default();
        drop(slot);
        #[cfg(test)]
        if job.dies {
            panic!("a helper thread dies");
        }
        // A band that panics is missing from the frame; the caller packs its rectangle alone.
        let ran = catch_unwind(AssertUnwindSafe(|| {
            worker.reset();
            let layers: Vec<Layer<'_>> = job.layers.iter().map(Shared::layer).collect();
            worker.run(&job.bands, &layers, &job.next, job.timed);
        }));
        if ran.is_err() {
            // Stderr may be gone; that must not end this thread.
            let _ = writeln!(
                std::io::stderr(),
                "cm-desktop-display: a frame band failed to compress"
            );
        }
        // The canvases are the caller's alone again before it hears back.
        drop(job);
        let _ = catch_unwind(AssertUnwindSafe(|| worker.trim()));
        slot = lock(&shelf.slot);
        slot.worker = Some(worker);
        slot.is_busy = false;
        shelf.done.notify_one();
    }
}

fn lock(slot: &Mutex<Slot>) -> MutexGuard<'_, Slot> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_whose_thread_ends_is_not_waited_for_again() {
        let pool = Pool::new(2);
        let mut dying = Job::new(Vec::new(), Vec::new(), false);
        dying.dies = true;
        let dying = Arc::new(dying);
        assert_eq!(pool.start(&dying, 1), 1);
        let slots = pool.finish();
        assert_eq!(slots.len(), 1);
        assert!(slots[0].worker.is_none());
        drop(slots);
        // The other helper takes frames from now on, and only it.
        let job = Arc::new(Job::new(Vec::new(), Vec::new(), false));
        assert_eq!(pool.start(&job, 2), 1);
        let slots = pool.finish();
        assert_eq!(slots.len(), 1);
        assert!(slots[0].worker.is_some());
        drop(slots);
        assert_eq!(pool.start(&dying, 2), 1);
        assert_eq!(pool.finish().len(), 1);
        assert_eq!(pool.start(&job, 2), 0);
        assert!(pool.finish().is_empty());
    }
}
