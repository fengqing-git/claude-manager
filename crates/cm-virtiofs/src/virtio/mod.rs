//! Split virtqueues over guest memory.

pub(crate) mod body;
pub(crate) mod chain;
pub(crate) mod guest_mapping;
pub(crate) mod guest_memory;
pub(crate) mod ring;
#[cfg(test)]
pub(crate) mod test_ring;
