use cm_model::{BrowserLocalServiceTarget, InstanceId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLocalService {
    pub instance_id: InstanceId,
    pub target: BrowserLocalServiceTarget,
    pub port: u16,
    pub enabled: bool,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserLocalServicesQuery {
    pub instance: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetBrowserLocalService {
    pub instance: String,
    pub target: BrowserLocalServiceTarget,
    pub port: u16,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveBrowserLocalService {
    pub instance: String,
    pub target: BrowserLocalServiceTarget,
    pub port: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_write_requires_an_explicit_switch_and_cannot_choose_an_address() {
        for value in [
            json!({"instance":"demo","target":"host","port":3000}),
            json!({"instance":"demo","target":"host","port":3000,"enabled":true,"host":"10.0.0.1"}),
            json!({"instance":"demo","target":"host","port":"3000-4000","enabled":true}),
            json!({"instance":"demo","target":"host","port":65536,"enabled":true}),
        ] {
            assert!(serde_json::from_value::<SetBrowserLocalService>(value).is_err());
        }
        let request: SetBrowserLocalService = serde_json::from_value(json!({
            "instance":"demo","target":"guest","port":3000,"enabled":false,
        }))
        .unwrap();
        assert!(!request.enabled);
    }
}
