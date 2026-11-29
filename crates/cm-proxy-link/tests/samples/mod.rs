//! Realistic links of every supported kind (all keys, UUIDs and passwords made up) and the
//! Xray fragment each must become. Shared by the parsing tests and the Xray check.

#![allow(dead_code, reason = "each test file uses a different part")]

use cm_model::ProxyProtocol;
use serde_json::{Value, json};

pub const UUID: &str = "b831381d-6324-4d53-ad4f-8cda48b30811";
pub const REALITY_KEY: &str = "tEYttPbFbQuecaV3oBNbFrnM0oFn8PnzKxodnLZeKjc";
pub const VLESS_ENCRYPTION_KEY: &str = "ww-LKPqdpCczfcSX4ibUV1dV27kx-oGDL9I-JIHMZEM";
pub const WG_PRIVATE: &str = "SDAS2cLqYO9txuevpyXnh6vRV7myDsQXogTENJ56+0s=";
pub const WG_PUBLIC: &str = "DFaAZXfIMjntGbtVogXHCWMTKQqlGWcdsuOdDo8hAcs=";
pub const WG_PRESHARED: &str = "yHHeAj3QSDjg6OXaQ/uqlsOqAGvwt1PEU9DHASqsWm8=";
pub const WG_PRIVATE_2: &str = "Nxjx1PYvO4BasrpqU4sGN3AGOM7tJ9YZeKcQ57vi7GA=";
pub const SS2022_KEY: &str = "1ueXlKjXmMFS0U6TTva9cA==";
pub const ECH_CONFIG: &str = "AEr+DQBGAAAgACBpAzRnOsZBmvSAGzPsUGNhpULnyR8knlj+2hm9nF2cSwAMAAEAAQABAAIAAQADAA9lY2guZXhhbXBsZS5jb20AAA==";
pub const CERT_HASH: &str = "4C:5C:79:08:0A:66:5D:4B:26:B3:AC:64:1B:A8:80:4D:A1:C5:4A:F8:74:80:59:54:9C:C4:C9:4D:0D:C7:E0:5C";
pub const CERT_HASH_HEX: &str = "4c5c79080a665d4b26b3ac641ba8804da1c54af8748059549cc4c94d0dc7e05c";

mod json;
mod others;
mod socks;
mod v2ray;
mod wireguard;

pub use json::pasted_json;
pub use others::{http, hysteria, shadowsocks};
pub use socks::socks_links;
pub use v2ray::{trojan, vless, vmess};
pub use wireguard::wireguard;

pub enum Expected {
    /// The fragment, as JSON.
    Core(Value),
    /// Native SOCKS5 with these credentials.
    Socks(Option<(&'static str, &'static str)>),
}

pub struct Sample {
    pub case: &'static str,
    pub input: String,
    pub protocol: ProxyProtocol,
    pub host: &'static str,
    pub port: u16,
    pub detail: Option<&'static str>,
    pub name: Option<&'static str>,
    pub is_insecure: bool,
    pub expected: Expected,
}

/// A node reached through Xray.
pub struct Core {
    pub case: &'static str,
    pub input: String,
    pub protocol: ProxyProtocol,
    pub address: (&'static str, u16),
    pub detail: Option<&'static str>,
    pub name: Option<&'static str>,
    pub fragment: Value,
}

impl Core {
    pub fn insecure(self) -> Sample {
        let mut sample = self.sample();
        sample.is_insecure = true;
        sample
    }

    pub fn sample(self) -> Sample {
        Sample {
            case: self.case,
            input: self.input,
            protocol: self.protocol,
            host: self.address.0,
            port: self.address.1,
            detail: self.detail,
            name: self.name,
            is_insecure: false,
            expected: Expected::Core(self.fragment),
        }
    }
}

pub fn socks(
    case: &'static str,
    input: impl Into<String>,
    (host, port): (&'static str, u16),
    name: Option<&'static str>,
    credentials: Option<(&'static str, &'static str)>,
) -> Sample {
    Sample {
        case,
        input: input.into(),
        protocol: ProxyProtocol::Socks5,
        host,
        port,
        detail: None,
        name,
        is_insecure: false,
        expected: Expected::Socks(credentials),
    }
}

/// `{"outbounds": [outbound]}`.
pub fn single(outbound: Value) -> Value {
    json!({ "outbounds": [outbound] })
}

pub fn all() -> Vec<Sample> {
    let mut samples = Vec::new();
    samples.extend(vless());
    samples.extend(vmess());
    samples.extend(trojan());
    samples.extend(shadowsocks());
    samples.extend(hysteria());
    samples.extend(http());
    samples.extend(wireguard());
    samples.extend(socks_links());
    samples.extend(pasted_json());
    samples
}
