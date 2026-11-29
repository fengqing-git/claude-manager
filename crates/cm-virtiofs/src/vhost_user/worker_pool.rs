//! The threads that run request-queue chains.
//!
//! The channel itself is unbounded; [`super::in_flight::InFlight`] is what keeps the number of
//! queued jobs at or below the number of workers.

use std::io;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use parking_lot::Mutex;

use super::runner::Job;

pub(super) struct WorkerPool {
    sender: mpsc::Sender<Job>,
    threads: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    pub(super) fn new(workers: usize) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<Job>();
        let receiver = Arc::new(Mutex::new(receiver));
        let threads = (0..workers)
            .map(|index| {
                let receiver = Arc::clone(&receiver);
                thread::Builder::new()
                    .name(format!("virtiofs-worker-{index}"))
                    .spawn(move || {
                        loop {
                            let job = receiver.lock().recv();
                            match job {
                                Ok(job) => job.run(),
                                Err(mpsc::RecvError) => return,
                            }
                        }
                    })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self { sender, threads })
    }

    pub(super) fn sender(&self) -> mpsc::Sender<Job> {
        self.sender.clone()
    }

    /// Waits for the workers. Every other sender has to be gone, or this never returns.
    pub(super) fn join(self) {
        drop(self.sender);
        for thread in self.threads {
            if thread.join().is_err() {
                tracing::error!("a virtio-fs worker panicked");
            }
        }
    }
}
