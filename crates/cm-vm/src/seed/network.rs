//! Netplan v2 `network-config`: one static IPv4 link, no IPv6 at all.

use serde_json::json;

use super::{GuestNetwork, SeedError};
use crate::spec::MacAddress;

pub(super) fn render(mac: MacAddress, network: &GuestNetwork) -> Result<Vec<u8>, SeedError> {
    let document = json!({
        "network": {
            "version": 2,
            "ethernets": {
                "cm0": {
                    "match": { "macaddress": mac.to_string() },
                    "addresses": [format!("{}/{}", network.address, network.prefix_len)],
                    "routes": [{ "to": "default", "via": network.gateway.to_string() }],
                    "nameservers": { "addresses": [network.dns.to_string()] },
                    "mtu": network.mtu,
                    "dhcp4": false,
                    "dhcp6": false,
                    "accept-ra": false,
                    "link-local": [],
                }
            }
        }
    });
    serde_json::to_vec_pretty(&document).map_err(|error| SeedError::Io {
        context: "encoding network-config",
        source: error.into(),
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn matches_the_nic_and_disables_ipv6() {
        let mac = MacAddress::for_instance("x");
        let rendered = render(mac, &GuestNetwork::default()).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&rendered).unwrap();
        let link = &value["network"]["ethernets"]["cm0"];
        assert_eq!(link["match"]["macaddress"], mac.to_string());
        assert_eq!(link["addresses"], json!(["10.98.0.2/24"]));
        assert_eq!(link["routes"][0]["via"], "10.98.0.1");
        assert_eq!(link["nameservers"]["addresses"], json!(["10.98.0.1"]));
        assert_eq!(link["dhcp6"], false);
        assert_eq!(link["accept-ra"], false);
        assert_eq!(link["link-local"], json!([]));
        assert_eq!(link["mtu"], 1500);
    }
}
