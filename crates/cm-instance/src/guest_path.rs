//! Host paths inside Linux; the mapping lives in `cm-model`, shared with `cm-hostctl`.

#[cfg(windows)]
pub(crate) use cm_model::guest_path_from_host as from_host;
pub use cm_model::{guest_path, host_path};
