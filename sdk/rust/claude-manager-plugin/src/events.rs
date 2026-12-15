//! What happens in the app, as it happens.
//!
//! ```ignore
//! let mut events = events::subscribe(&[events::ACCOUNTS_STATUS]).await?;
//! while let Some(event) = events.next().await {
//!     if let Payload::AccountsStatus(change) = event.payload()? {
//!         log::info!("{} is now {:?}", change.account, change.status.state);
//!     }
//! }
//! ```

use serde_json::Value;

use crate::bindings::claude_manager::plugin::events as host;
use crate::plugin_traits::{stopping, unless_stopping};
use crate::{ApiError, FromWire, WireError};

pub use crate::bindings::claude_manager::plugin::events::Event;
pub use crate::generated::events::*;

/// Hears of the events of these names from now on, until the subscription is dropped. Each
/// needs the permission its docs name; a plugin attached to accounts hears of those alone.
pub async fn subscribe(names: &[&str]) -> Result<Subscription, ApiError> {
    let names = names.iter().map(|name| name.to_string()).collect();
    Ok(Subscription {
        stream: host::subscribe(names).await?,
    })
}

pub struct Subscription {
    stream: wit_bindgen::StreamReader<Event>,
}

impl Subscription {
    /// The next event; `None` when the plugin is stopping or the app ended the subscription.
    pub async fn next(&mut self) -> Option<Event> {
        if stopping() {
            return None;
        }
        unless_stopping(self.stream.next()).await.flatten()
    }
}

impl Event {
    /// What the event carries, read into the API's types.
    pub fn payload(&self) -> Result<Payload, WireError> {
        decode(&self.name, &self.value()?)
    }

    /// What the event carries, read into a type of your choice.
    pub fn payload_as<T: FromWire>(&self) -> Result<T, WireError> {
        T::from_wire(&self.value()?)
    }

    /// What the event carries, as the app's JSON.
    pub fn value(&self) -> Result<Value, WireError> {
        serde_json::from_str(&self.json)
            .map_err(|error| WireError::new(format!("not JSON: {error}")))
    }
}
