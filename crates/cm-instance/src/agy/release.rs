//! The release of agy this app goes with: Google's package for Linux, one for each kind of
//! machine. Plain constants; nowhere else in the app are its number, addresses and checksums
//! written down, and `scripts/agy` reads them here too.

use super::install::Package;

/// As `agy --version` says it.
pub(crate) const VERSION: &str = "1.6.6";
/// The releases that earlier versions of the app came with and this one works with just as well:
/// an account that has one of them goes on with it until [`VERSION`] is in place.
pub(super) const EARLIER: &[&str] = &[];
/// Where the packages of [`VERSION`] are.
pub(super) const DOWNLOADS: &str =
    "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.6.6-5246849309868032";
/// What a package takes on the disk once unpacked, rounded up.
pub(super) const UNPACKED_BYTES: u64 = 400_000_000;

/// Sizes and SHA-512 as Google's own manifest gives them.
pub(super) const PACKAGES: [Package<'static>; 2] = [
    Package {
        machine: "aarch64",
        path: "linux-arm/cli_linux_arm64.tar.gz",
        bytes: 122_913_570,
        sha512: "cadbc20a94043e7fd7d0c5441bdb98f8545171e8f9aa4f6cd68656278e12d6a9b1853928e26e334133bd6f0ecf25aaa74622f2f76960ee92f308c342e648e900",
    },
    Package {
        machine: "x86_64",
        path: "linux-x64/cli_linux_x64.tar.gz",
        bytes: 134_035_597,
        sha512: "c094bc26f28e5fe1808ad9dc68362cb1e3d3baa02ddbc7431da85aee76a240887556cb34f412810cc953851b32e5cb9667013795d574b1bcfbb637c89f49c96a",
    },
];
