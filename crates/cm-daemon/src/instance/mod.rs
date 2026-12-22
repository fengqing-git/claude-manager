//! One actor per account. It serializes start, stop, and delete, and owns the account's
//! runtime state: boot progress, the running machine, sessions, and the idle timer.

mod activity;
mod actor;
mod command;
mod registry;
mod running_stop;
mod sessions;

pub(crate) use command::Moving;
pub(crate) use registry::{
    ActorContext, InstanceHandle, InstanceRegistry, OpenedSession, SessionOpen,
};
