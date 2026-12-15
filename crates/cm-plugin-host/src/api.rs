//! The daemon methods a plugin can import, as `api/api.json` (built into this program) describes
//! them: which public name each WIT function calls, and the types the converter goes by.

use std::collections::HashMap;

use serde_json::{Map, Value};
use thiserror::Error;

/// The WIT package of the plugin API, without its version.
pub(crate) const PACKAGE: &str = "claude-manager:plugin";

const EMBEDDED: &str = include_str!("../../../api/api.json");

#[derive(Debug, Error)]
#[error("api.json: {0}")]
pub(crate) struct ApiJsonError(String);

/// One function of a generated interface.
#[derive(Debug)]
pub(crate) struct Method {
    /// Its public name, such as `accounts.list`: what the call names.
    pub api: String,
    /// Its parameter type, `null` for none.
    pub params: Value,
    /// Its result type, `null` for none.
    pub result: Value,
}

#[derive(Debug)]
pub(crate) struct Api {
    types: Map<String, Value>,
    /// By interface, then WIT function name.
    methods: HashMap<String, HashMap<String, Method>>,
}

impl Api {
    pub(crate) fn embedded() -> Result<Self, ApiJsonError> {
        let json: Value =
            serde_json::from_str(EMBEDDED).map_err(|e| ApiJsonError(e.to_string()))?;
        Self::from_json(json)
    }

    pub(crate) fn from_json(json: Value) -> Result<Self, ApiJsonError> {
        let missing = |what: &str| ApiJsonError(format!("no {what}"));
        let types = json["types"]
            .as_object()
            .ok_or_else(|| missing("types"))?
            .clone();
        let mut methods: HashMap<String, HashMap<String, Method>> = HashMap::new();
        for interface in json["interfaces"]
            .as_array()
            .ok_or_else(|| missing("interfaces"))?
        {
            let name = interface["name"]
                .as_str()
                .ok_or_else(|| missing("interface name"))?;
            let functions = interface["functions"]
                .as_array()
                .ok_or_else(|| missing("functions"))?;
            let own = methods.entry(name.to_owned()).or_default();
            for function in functions {
                let text = |key: &str| {
                    function[key]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| missing(key))
                };
                own.insert(
                    text("wit")?,
                    Method {
                        api: text("api")?,
                        params: function["params"].clone(),
                        result: function["result"].clone(),
                    },
                );
            }
        }
        Ok(Self { types, methods })
    }

    /// The method behind `function` of `interface` (`accounts`, not the full import name).
    pub(crate) fn method(&self, interface: &str, function: &str) -> Option<&Method> {
        self.methods.get(interface)?.get(function)
    }

    pub(crate) fn definition(&self, name: &str) -> Option<&Value> {
        self.types.get(name)
    }
}

/// `claude-manager:plugin/accounts@1.0.0` → `accounts`, for the package's major version 1.
pub(crate) fn plugin_interface(import: &str) -> Option<&str> {
    let (path, version) = import.split_once('@')?;
    let interface = path.strip_prefix(PACKAGE)?.strip_prefix('/')?;
    (version.split('.').next() == Some("1")).then_some(interface)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_api_has_the_methods_by_wit_name() {
        let api = Api::embedded().unwrap();
        let list = api.method("accounts", "list").unwrap();
        assert_eq!(list.api, "accounts.list");
        assert!(list.params.is_null());
        assert!(api.definition("account-view").is_some());
        assert!(api.method("accounts", "no-such").is_none());
        assert!(api.method("crew", "send").is_some());
    }

    #[test]
    fn only_major_version_one_of_the_package_is_ours() {
        assert_eq!(
            plugin_interface("claude-manager:plugin/accounts@1.0.0"),
            Some("accounts")
        );
        assert_eq!(
            plugin_interface("claude-manager:plugin/accounts@1.4.2"),
            Some("accounts")
        );
        assert_eq!(
            plugin_interface("claude-manager:plugin/accounts@2.0.0"),
            None
        );
        assert_eq!(
            plugin_interface("claude-manager:other/accounts@1.0.0"),
            None
        );
        assert_eq!(plugin_interface("wasi:cli/stdout@0.3.0"), None);
    }
}
