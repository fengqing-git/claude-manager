//! Claude Manager plugins in Rust.
//!
//! A plugin is a WebAssembly component (`wasm32-wasip3`) that the app runs on its own. It calls
//! the app through the interfaces here, each of which needs a permission the plugin's manifest
//! asks for, and it implements [`Plugin`]. A plugin attached to accounts (kind `account`) turns
//! on the feature `account` of this crate and implements `Tools` as well.
//!
//! ```ignore
//! use claude_manager_plugin::prelude::*;
//! use claude_manager_plugin::{accounts, types::AccountTarget};
//!
//! #[plugin::start]
//! async fn start(_config: Config) -> Result<()> {
//!     for view in accounts::list().await? {
//!         let target = AccountTarget { account: view.account.id.clone() };
//!         let quota = accounts::quota(target).await?;
//!         log::info!("{}: {:?}", view.account.name, quota.five_hour.map(|window| window.percent));
//!     }
//!     Ok(())
//! }
//! ```
//!
//! Every call answers `Err(ApiError)` when it fails: [`ApiError::code`] is one of six kinds,
//! and [`ApiError::app_code`] the app's own code that the docs of the call speak of.

extern crate self as claude_manager_plugin;

#[doc(hidden)]
pub mod bindings {
    // One world at a time: both export `lifecycle` and `ui-messages`, and wit-bindgen names the
    // macros that export an interface after the interface alone.
    #[cfg(not(feature = "account"))]
    wit_bindgen::generate!({
        world: "app",
        path: "wit",
        // Events carry types that no function takes or returns.
        generate_unused_types: true,
        pub_export_macro: true,
        export_macro_name: "__export_world",
        default_bindings_module: "::claude_manager_plugin::bindings",
        runtime_path: "::claude_manager_plugin::__private::wit_bindgen::rt",
    });

    #[cfg(feature = "account")]
    wit_bindgen::generate!({
        world: "account",
        path: "wit",
        generate_unused_types: true,
        pub_export_macro: true,
        export_macro_name: "__export_world",
        default_bindings_module: "::claude_manager_plugin::bindings",
        runtime_path: "::claude_manager_plugin::__private::wit_bindgen::rt",
    });
}

// Written by scripts/gen.py, whose --check compares them byte for byte: rustfmt leaves them be.
// An event is moved once, from the app to the plugin, so a large one costs next to nothing.
#[rustfmt::skip]
#[allow(clippy::large_enum_variant)]
mod generated {
    pub mod events;
    mod wire;
}

mod error;
mod plugin_traits;
mod wire;

pub mod clock;
pub mod events;
pub mod log;

/// The app sends the requests for the plugin, which cannot reach the network itself:
///
/// - `https` alone: other schemes are `denied` with the app code `not_https`;
/// - to the hosts the manifest names, letter for letter (a subdomain is named on its own) and
///   never to an IP address (`domain_not_declared`);
/// - the certificate is always checked against the roots the app trusts;
/// - a redirect is followed, up to 5 times, only to an `https` URL of a host the manifest
///   names; any other redirect comes back as the 3xx response it is;
/// - no cookies are kept; the headers `Host`, `Content-Length`, `Transfer-Encoding`,
///   `Connection`, `Keep-Alive`, `Upgrade`, `TE`, `Trailer` and `Proxy-*` cannot be set;
/// - up to 10 MiB each way and 60 seconds a request, 120 requests a minute;
/// - a server that cannot be reached, or whose certificate is wrong, is `unavailable` with
///   `connect_failed`, no more said.
pub use bindings::claude_manager::plugin::http;
pub use bindings::claude_manager::plugin::{
    accounts, browser, chats, crew, errors, folders, mcp, notify, proxies, settings, share_pages,
    ssh, storage, types, ui,
};
#[cfg(feature = "account")]
pub use bindings::exports::claude_manager::plugin::tools::{ToolDef, ToolError};
pub use error::{Error, Result};
pub use errors::{ApiError, ErrorCode};
#[cfg(feature = "account")]
pub use plugin_traits::Tools;
pub use plugin_traits::{Config, Plugin, stopping};
pub use serde_json;
pub use wire::{FromWire, WireError};

/// `#[plugin::start]` makes an `async fn(Config) -> Result<()>` the start of a plugin of kind
/// `app`. Implement [`Plugin`] instead for a plugin that also acts when it stops or when its
/// pages send it messages.
pub mod plugin {
    pub use claude_manager_plugin_macros::start;
}

/// What most plugins use.
pub mod prelude {
    #[cfg(feature = "account")]
    pub use crate::Tools;
    pub use crate::{Config, Error, Plugin, Result, clock, events, log, plugin, stopping};
}

#[doc(hidden)]
pub mod __private {
    pub use crate::plugin_traits::{run_start, run_stop};
    pub use wit_bindgen;
}
