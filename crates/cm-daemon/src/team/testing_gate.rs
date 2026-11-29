//! A `git worktree add` that takes as long as the test says.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use cm_proto::{ExitStatus, NoticeCode, Signal};
use tokio::sync::{Semaphore, mpsc, oneshot};

use super::FakeLinux;
use crate::runtime::{SessionInput, SessionOutput};

/// A `git worktree add` held at the gate: its worktree, as Linux sees it.
pub(super) struct Held {
    gate: Arc<Semaphore>,
    worktree: String,
}

impl FakeLinux {
    /// Registers the worktree, locked as git leaves it while it works, when adds are gated.
    pub(super) fn gated_add(&self, argv: &[String]) -> Option<Held> {
        let gate = self.worktree_gate.lock().unwrap().clone()?;
        let argv = super::without_settings(argv);
        let args: Vec<&str> = argv.iter().map(String::as_str).collect();
        let [
            "git",
            "worktree",
            "add",
            "--quiet",
            "-b",
            branch,
            worktree,
            _,
        ] = args.as_slice()
        else {
            return None;
        };
        let mut worktrees = self.worktrees.lock().unwrap();
        if worktrees.iter().any(|known| known == worktree) {
            return None;
        }
        worktrees.push((*worktree).to_owned());
        self.branches
            .lock()
            .unwrap()
            .insert((*worktree).to_owned(), (*branch).to_owned());
        self.locked.lock().unwrap().push((*worktree).to_owned());
        Some(Held {
            gate,
            worktree: (*worktree).to_owned(),
        })
    }

    /// Finishes the add once it gets a permit; killed first, it leaves the worktree locked.
    pub(super) fn hold(
        &self,
        held: Held,
        mut inputs: mpsc::Receiver<SessionInput>,
        outputs: mpsc::Sender<SessionOutput>,
        ending: oneshot::Sender<NoticeCode>,
    ) {
        let (locked, killed) = (Arc::clone(&self.locked), Arc::clone(&self.killed));
        tokio::spawn(async move {
            let _ending = ending;
            let stopped = async {
                while let Some(input) = inputs.recv().await {
                    if matches!(input, SessionInput::Signal(Signal::Kill)) {
                        killed.fetch_add(1, Ordering::AcqRel);
                        return;
                    }
                }
            };
            tokio::select! {
                permit = held.gate.acquire_owned() => {
                    if let Ok(permit) = permit {
                        permit.forget();
                    }
                    locked.lock().unwrap().retain(|known| *known != held.worktree);
                    let _ = std::fs::create_dir_all(&held.worktree);
                    let _ = outputs.send(SessionOutput::Exit(ExitStatus::Code(0))).await;
                }
                () = stopped => {}
            }
        });
    }
}
