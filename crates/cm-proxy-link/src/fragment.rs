//! What the link readers produce: Xray outbounds, before validation.

use std::num::NonZeroU16;

use cm_model::Host;
use serde_json::{Map, Value, json};

use crate::ENTRY_TAG;

pub(crate) type Object = Map<String, Value>;

#[derive(Default)]
pub(crate) struct Fragment {
    pub(crate) outbounds: Vec<Value>,
}

impl Fragment {
    pub(crate) fn outbound(outbound: Object) -> Self {
        Self {
            outbounds: vec![Value::Object(outbound)],
        }
    }

    pub(crate) fn into_value(self) -> Value {
        json!({ "outbounds": self.outbounds })
    }
}

/// An outbound tagged as the entry, with its settings and, when the link needs any, its
/// stream settings.
pub(crate) fn outbound(protocol: &str, settings: Object, stream: Option<Value>) -> Object {
    let mut outbound = Map::new();
    outbound.insert("protocol".into(), json!(protocol));
    outbound.insert("tag".into(), json!(ENTRY_TAG));
    outbound.insert("settings".into(), Value::Object(settings));
    put(&mut outbound, "streamSettings", stream);
    outbound
}

/// Settings naming the server, in Xray's flat form.
pub(crate) fn server(host: &Host, port: NonZeroU16) -> Object {
    let mut settings = Map::new();
    settings.insert("address".into(), json!(host.to_string()));
    settings.insert("port".into(), json!(port.get()));
    settings
}

/// Inserts `value` when present.
pub(crate) fn put(object: &mut Object, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        object.insert(key.into(), value);
    }
}
