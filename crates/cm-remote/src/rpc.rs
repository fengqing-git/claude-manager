//! Bookkeeping on top of a [`Channel`](crate::Channel) for both ends: requests a side sent,
//! requests it is serving, the event streams it follows, and keep-alive. Nothing here keeps
//! time; the caller passes the current time in and asks when to call again.

mod keepalive;
mod requests;
mod serving;
mod subscriptions;

pub use keepalive::{KeepAlive, KeepAliveAction};
pub use requests::Requests;
pub use serving::{Admission, MAX_CONCURRENT_REQUESTS, Serving};
pub use subscriptions::{EventOrder, Subscriptions};
