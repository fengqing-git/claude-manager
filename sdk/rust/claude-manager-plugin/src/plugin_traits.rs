use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::task::{Poll, Waker};

use serde_json::{Map, Value};

use crate::{Result, log};
#[cfg(feature = "account")]
use crate::{ToolDef, ToolError};

/// A plugin: what the app calls when it starts and stops the plugin, and when the plugin's
/// pages send it messages. Export it with [`export_app!`](crate::export_app), or with
/// `export_account!` for a plugin attached to accounts.
#[allow(async_fn_in_trait)]
pub trait Plugin {
    /// Called once, before anything else. It may go on for as long as the plugin runs, such as
    /// to check something every few minutes: [`clock::sleep`](crate::clock::sleep) and
    /// [`Subscription::next`](crate::events::Subscription::next) return at once when the
    /// plugin is stopping. An error ends the plugin and shows in its log.
    async fn start(config: Config) -> Result<()>;

    /// The plugin is about to end, as when it is turned off, updated or removed.
    async fn stop() {}

    /// JSON text from the plugin's page of this `id`.
    async fn on_message(page: String, json: String) {
        let _ = (page, json);
    }
}

/// The tools a plugin attached to accounts gives the Claude of those accounts.
#[cfg(feature = "account")]
#[allow(async_fn_in_trait)]
pub trait Tools {
    async fn list() -> Vec<ToolDef>;

    /// Claude calls the tool `name` in a conversation of `account`. `args` and the answer are
    /// JSON text.
    async fn call(account: String, name: String, args: String) -> Result<String, ToolError>;
}

/// What the app gives the plugin when it starts. Later versions of the app may give more; read
/// that with [`Config::get`].
#[derive(Debug, Clone, Default)]
pub struct Config(Map<String, Value>);

impl Config {
    /// The plugin's slug, as in its manifest.
    pub fn plugin(&self) -> &str {
        self.text("plugin")
    }

    pub fn version(&self) -> &str {
        self.text("version")
    }

    /// `app`, or `account` for a plugin attached to accounts.
    pub fn kind(&self) -> &str {
        self.text("kind")
    }

    /// The accounts a plugin of kind `account` is attached to, by id; none for kind `app`.
    pub fn accounts(&self) -> Vec<&str> {
        self.texts("accounts")
    }

    /// The permissions the person granted, `storage` among them.
    pub fn permissions(&self) -> Vec<&str> {
        self.texts("permissions")
    }

    /// The language the app showed when the plugin started: `zh-TW`, `zh-CN`, `en` or `ja`. The
    /// plugin is not restarted when the person changes it.
    pub fn language(&self) -> &str {
        match self.text("language") {
            "" => "en",
            language => language,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    fn text(&self, key: &str) -> &str {
        self.0.get(key).and_then(Value::as_str).unwrap_or_default()
    }

    fn texts(&self, key: &str) -> Vec<&str> {
        let items = self.0.get(key).and_then(Value::as_array);
        items
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }
}

/// Whether the app has asked the plugin to stop.
pub fn stopping() -> bool {
    STOPPING.load(Ordering::Relaxed)
}

// Statics rather than thread-locals: each call of an export is a task of its own, and on
// wasm32-wasip3 a thread-local set in `stop` is not seen by a `start` that is still running.
static STOPPING: AtomicBool = AtomicBool::new(false);
static WAKERS: Mutex<Vec<Waker>> = Mutex::new(Vec::new());

fn wakers() -> MutexGuard<'static, Vec<Waker>> {
    WAKERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `future` until it ends or the plugin is stopping, whichever comes first.
pub(crate) async fn unless_stopping<F: Future>(future: F) -> Option<F::Output> {
    let mut future = pin!(future);
    poll_fn(|cx| {
        if let Poll::Ready(output) = future.as_mut().poll(cx) {
            return Poll::Ready(Some(output));
        }
        if stopping() {
            return Poll::Ready(None);
        }
        let mut wakers = wakers();
        if !wakers.iter().any(|waker| waker.will_wake(cx.waker())) {
            wakers.push(cx.waker().clone());
        }
        Poll::Pending
    })
    .await
}

pub async fn run_start<P: Plugin>(config: String) -> Result<(), String> {
    static PANIC_HOOK: Once = Once::new();
    PANIC_HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            log::write(log::Level::Error, &format!("panicked {info}"))
        }));
    });
    let config = match serde_json::from_str(&config) {
        Ok(Value::Object(object)) => Config(object),
        Ok(_) => Config::default(),
        Err(error) => return Err(format!("the app's config is not JSON: {error}")),
    };
    P::start(config).await.map_err(|error| error.to_string())
}

pub async fn run_stop<P: Plugin>() {
    STOPPING.store(true, Ordering::Relaxed);
    let woken = std::mem::take(&mut *wakers());
    woken.into_iter().for_each(Waker::wake);
    P::stop().await;
}

/// Exports a type that implements [`Plugin`] as a plugin of kind `app`.
///
/// ```ignore
/// struct QuotaAlerts;
///
/// impl Plugin for QuotaAlerts {
///     async fn start(config: Config) -> Result<()> { Ok(()) }
/// }
///
/// claude_manager_plugin::export_app!(QuotaAlerts);
/// ```
#[cfg(not(feature = "account"))]
#[macro_export]
macro_rules! export_app {
    ($plugin:ty) => {
        const _: () = {
            struct __Exports;
            $crate::__app_exports!(__Exports, $plugin);
    $crate::bindings::__export_world!(__Exports with_types_in $crate::bindings);
        };
    };
}

#[cfg(feature = "account")]
#[macro_export]
macro_rules! export_app {
    ($plugin:ty) => {
        ::core::compile_error!(
            "the feature `account` of claude-manager-plugin is on: export a plugin of kind `account` with `export_account!`"
        );
    };
}

/// Exports a type that implements [`Plugin`] and `Tools` as a plugin of kind `account`, with
/// the feature `account` of this crate on.
#[cfg(feature = "account")]
#[macro_export]
macro_rules! export_account {
    ($plugin:ty) => {
        const _: () = {
            struct __Exports;
            $crate::__app_exports!(__Exports, $plugin);
            impl $crate::bindings::exports::claude_manager::plugin::tools::Guest for __Exports {
                async fn list() -> ::std::vec::Vec<$crate::ToolDef> {
                    <$plugin as $crate::Tools>::list().await
                }
                async fn call(
                    account: ::std::string::String,
                    name: ::std::string::String,
                    args: ::std::string::String,
                ) -> ::std::result::Result<::std::string::String, $crate::ToolError> {
                    <$plugin as $crate::Tools>::call(account, name, args).await
                }
            }
    $crate::bindings::__export_world!(__Exports with_types_in $crate::bindings);
        };
    };
}

#[cfg(not(feature = "account"))]
#[macro_export]
macro_rules! export_account {
    ($plugin:ty) => {
        ::core::compile_error!(
            "a plugin of kind `account` needs the feature `account` of claude-manager-plugin"
        );
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __app_exports {
    ($exports:ident, $plugin:ty) => {
        impl $crate::bindings::exports::claude_manager::plugin::lifecycle::Guest for $exports {
            async fn start(
                config: ::std::string::String,
            ) -> ::std::result::Result<(), ::std::string::String> {
                $crate::__private::run_start::<$plugin>(config).await
            }
            async fn stop() {
                $crate::__private::run_stop::<$plugin>().await
            }
        }
        impl $crate::bindings::exports::claude_manager::plugin::ui_messages::Guest for $exports {
            async fn on_message(page: ::std::string::String, json: ::std::string::String) {
                <$plugin as $crate::Plugin>::on_message(page, json).await
            }
        }
    };
}
