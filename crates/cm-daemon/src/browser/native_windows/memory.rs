//! The Windows browser's processes as the memory watch sees them: everything in the job of its
//! main process, which Chromium's own helpers cannot leave.

use std::io;

use cm_platform::JobProcess;

use crate::browser::memory_guard::{self, Role, Sample};
use crate::browser::memory_watch::Processes;

pub(super) struct Watched {
    main: u32,
    /// The last sample's processes, held open so a kill reaches exactly the one measured.
    last: Vec<(JobProcess, Role)>,
}

impl Watched {
    pub(super) fn new(main: u32) -> Self {
        Self {
            main,
            last: Vec::new(),
        }
    }
}

impl Processes for Watched {
    fn sample(&mut self) -> io::Result<Vec<Sample>> {
        let main = self.main;
        self.last = cm_platform::job_processes(main)?
            .into_iter()
            .map(|process| {
                let role = if process.pid() == main {
                    Role::Main
                } else {
                    process
                        .command_line()
                        .map_or(Role::Other, |line| Role::from_command_line(&line))
                };
                (process, role)
            })
            .collect();
        let last = &self.last;
        Ok(memory_guard::measure(
            last.iter().map(|(process, role)| (process.pid(), *role)),
            |pid| {
                last.iter()
                    .find(|(process, _)| process.pid() == pid)
                    .map_or(Ok(None), |(process, _)| process.private_bytes())
            },
        ))
    }

    fn kill_renderer(&mut self, pid: u32) -> io::Result<bool> {
        match self
            .last
            .iter()
            .find(|(process, role)| process.pid() == pid && *role == Role::Renderer)
        {
            Some((process, _)) => process.terminate(),
            None => Ok(false),
        }
    }
}
