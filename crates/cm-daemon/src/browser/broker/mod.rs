mod registry;
mod server;
#[cfg(test)]
#[path = "server/proxy.rs"]
pub(crate) mod test_proxy;
mod wire;

#[cfg(test)]
pub(crate) use server::test_counters;
pub(crate) use server::{serve_endpoint, serve_endpoint_with_local};
pub(crate) use wire::Vocabulary;

const MAX_CONNECTIONS: usize = 64;
const MAX_PENDING: usize = 256;
