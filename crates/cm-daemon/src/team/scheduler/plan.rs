//! Who a run is of.

use cm_model::InstanceId;

/// An account, or an agent on this computer by id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum WorkerKey {
    Account(InstanceId),
    Agent(String),
}
