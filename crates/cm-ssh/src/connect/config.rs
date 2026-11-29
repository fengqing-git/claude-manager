//! The russh client settings, tuned for throughput (see `scripts/ssh-bench/`).

use std::borrow::Cow;

use russh::client;
use russh::{Preferred, cipher, kex};

use crate::route::ConnectOptions;

/// Our receive window per channel. Downloads run at up to about `WINDOW / 2 / RTT` per
/// channel (measured: 16 MiB → 90 MB/s, 32 MiB → 171 MB/s at 80 ms); the vendored russh
/// reopens it only as the application reads, so unread data per channel stays below it.
/// Transfers get their speed from many channels instead of a bigger window.
pub(crate) const WINDOW: u32 = 16 * 1024 * 1024;
/// Largest channel data packet we accept. 32 KiB, 64 KiB and 256 KiB measured the same
/// (1 GiB both ways at 0 ms: 4.4 GB/s down, 3.1 GB/s up); russh warns above 64 KiB.
pub(crate) const MAX_PACKET: u32 = 32 * 1024;

const KEX: &[kex::Name] = &[
    kex::CURVE25519,
    kex::CURVE25519_PRE_RFC_8731,
    kex::MLKEM768X25519_SHA256,
    kex::ECDH_SHA2_NISTP256,
    kex::ECDH_SHA2_NISTP384,
    kex::ECDH_SHA2_NISTP521,
    kex::DH_GEX_SHA256,
    kex::DH_G16_SHA512,
    kex::DH_G14_SHA256,
    kex::EXTENSION_SUPPORT_AS_CLIENT,
    kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT,
];

// AES-GCM first: hardware AES through aws-lc beats ChaCha20 on every CPU we run on.
const CIPHERS: &[cipher::Name] = &[
    cipher::AES_128_GCM,
    cipher::AES_256_GCM,
    cipher::CHACHA20_POLY1305,
    cipher::AES_128_CTR,
    cipher::AES_256_CTR,
    cipher::AES_192_CTR,
];

pub(crate) fn client_config(options: &ConnectOptions) -> client::Config {
    client::Config {
        window_size: WINDOW,
        maximum_packet_size: MAX_PACKET,
        preferred: Preferred {
            kex: Cow::Borrowed(KEX),
            cipher: Cow::Borrowed(CIPHERS),
            ..Preferred::DEFAULT
        },
        keepalive_interval: Some(options.keepalive),
        keepalive_max: 3,
        inactivity_timeout: None,
        nodelay: true,
        ..client::Config::default()
    }
}
