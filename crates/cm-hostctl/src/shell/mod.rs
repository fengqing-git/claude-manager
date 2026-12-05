//! Running commands on this computer: one at a time to completion, or in the background.

mod capture;
mod command;
mod detached;
mod job_types;
mod jobs;
mod log;
mod processes;
mod recording;
mod run;
mod tree;
mod wrapper;

pub(crate) use capture::shorten;
pub(crate) use command::{Priority, shell_name};
pub(crate) use detached::DetachedStore;
pub(crate) use jobs::{JobError, JobSignal, JobState, Jobs, StartRequest};
pub(crate) use processes::{Processes, watch};
pub(crate) use run::{Exit, RunRequest, run};
