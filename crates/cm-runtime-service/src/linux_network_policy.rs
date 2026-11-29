use std::io;

use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Layer {
    ConnectV4,
    ConnectV6,
    AcceptV4,
    AcceptV6,
    ListenV4,
    ListenV6,
}

pub(crate) const DENIED_LAYERS: [Layer; 6] = [
    Layer::ConnectV4,
    Layer::ConnectV6,
    Layer::AcceptV4,
    Layer::AcceptV6,
    Layer::ListenV4,
    Layer::ListenV6,
];

pub(crate) fn valid_sublayer(
    persistent: bool,
    provider_matches: bool,
    _assigned_weight: u16,
) -> bool {
    // BFE assigns the nearest free weight; identity and persistence remain mandatory.
    persistent && provider_matches
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Allow {
    pub layer: Layer,
    pub protocol: u8,
    pub local_address: u32,
    pub remote_address: u32,
    pub remote_port: u16,
}

pub(crate) fn allows(ports: &[u16]) -> io::Result<Vec<Allow>> {
    if ports.is_empty() || ports.len() > 16 || ports.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Linux loopback endpoints",
        ));
    }
    let mut unique = std::collections::BTreeSet::new();
    ports
        .iter()
        .map(|&port| {
            if !unique.insert(port) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "duplicate Linux loopback endpoint",
                ));
            }
            Ok(Allow {
                layer: Layer::ConnectV4,
                protocol: 6,
                local_address: 0x7f000001,
                remote_address: 0x7f000001,
                remote_port: port,
            })
        })
        .collect()
}

pub(crate) fn deny_key(app_id: &[u8], layer: Layer) -> [u8; 16] {
    scoped_key(b"ClaudeManager.Linux.Network.v1\0", app_id, layer)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn browser_deny_key(app_id: &[u8], layer: Layer) -> [u8; 16] {
    scoped_key(b"ClaudeManager.Browser.Network.v1\0", app_id, layer)
}

fn scoped_key(scope: &[u8], app_id: &[u8], layer: Layer) -> [u8; 16] {
    let mut hash = Sha256::new();
    hash.update(scope);
    hash.update(app_id);
    hash.update([layer as u8]);
    hash.finalize()[..16]
        .try_into()
        .expect("SHA-256 has 16 bytes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_bfe_adjusted_sublayer_weights() {
        for weight in [0, 0x7ffd, 0x7fff, u16::MAX] {
            assert!(valid_sublayer(true, true, weight), "weight={weight}");
        }
    }

    #[test]
    fn sublayer_identity_and_persistence_are_required_at_every_weight() {
        for weight in [0x7ffd, 0x7fff] {
            for (persistent, provider_matches) in [(false, true), (true, false), (false, false)] {
                assert!(!valid_sublayer(persistent, provider_matches, weight));
            }
        }
    }

    #[test]
    fn every_family_and_direction_has_a_default_deny() {
        assert_eq!(DENIED_LAYERS.len(), 6);
        for layer in DENIED_LAYERS {
            assert_eq!(
                DENIED_LAYERS.iter().filter(|&&item| item == layer).count(),
                1
            );
        }
        assert!(DENIED_LAYERS.contains(&Layer::ConnectV4));
        assert!(DENIED_LAYERS.contains(&Layer::ConnectV6));
        assert!(DENIED_LAYERS.contains(&Layer::AcceptV4));
        assert!(DENIED_LAYERS.contains(&Layer::AcceptV6));
        assert!(DENIED_LAYERS.contains(&Layer::ListenV4));
        assert!(DENIED_LAYERS.contains(&Layer::ListenV6));
    }

    #[test]
    fn allows_only_the_requested_ipv4_tcp_loopback_endpoints() {
        let rules = allows(&[3123, 4567]).unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(
            rules
                .iter()
                .map(|rule| rule.remote_port)
                .collect::<Vec<_>>(),
            [3123, 4567]
        );
        for rule in rules {
            assert_eq!(rule.layer, Layer::ConnectV4);
            assert_eq!(rule.protocol, 6);
            assert_eq!(rule.local_address, 0x7f000001);
            assert_eq!(rule.remote_address, 0x7f000001);
        }
    }

    #[test]
    fn invalid_endpoint_sets_do_not_create_partial_policy() {
        for ports in [vec![], vec![0], vec![80, 0], vec![80, 80], vec![80; 17]] {
            assert!(allows(&ports).is_err(), "{ports:?}");
        }
    }

    #[test]
    fn persistent_deny_is_bound_to_image_and_layer() {
        let first = deny_key(b"\\device\\volume1\\qemu.exe", Layer::ConnectV4);
        assert_eq!(
            first,
            deny_key(b"\\device\\volume1\\qemu.exe", Layer::ConnectV4)
        );
        assert_ne!(
            first,
            deny_key(b"\\device\\volume2\\qemu.exe", Layer::ConnectV4)
        );
        let keys: std::collections::HashSet<_> = DENIED_LAYERS
            .map(|layer| deny_key(b"\\device\\volume1\\qemu.exe", layer))
            .into_iter()
            .collect();
        assert_eq!(keys.len(), DENIED_LAYERS.len());
    }
}
