//! An "installed" base image: a 1 MiB sparse `disk.raw` with its metadata,
//! enough for `create` to clone it.

use std::path::Path;

use cm_vm::image::{ImageCache, ImageSource};

pub const IMAGE_VERSION: &str = "20260101-1";
const BASE_DISK_BYTES: u64 = 1 << 20;

/// Installs the fake image in `<components>/<version>/` and makes it current.
/// Partial downloads would go to `downloads`.
pub fn fake_image(components: &Path, downloads: &Path) -> ImageCache {
    let version_dir = components.join(IMAGE_VERSION);
    std::fs::create_dir_all(&version_dir).unwrap();
    std::fs::File::create(version_dir.join("disk.raw"))
        .unwrap()
        .set_len(BASE_DISK_BYTES)
        .unwrap();
    let digest = "0".repeat(128);
    let info = serde_json::json!({
        "version": IMAGE_VERSION,
        "archive_url": "https://example.invalid/image.tar.xz",
        "archive_sha512": digest,
        "raw_sha512": digest,
        "raw_checksum_verified": true,
        "disk_size": BASE_DISK_BYTES,
    });
    std::fs::write(version_dir.join("image.json"), info.to_string()).unwrap();
    std::fs::write(components.join("current"), format!("{IMAGE_VERSION}\n")).unwrap();
    ImageCache::new(
        components.to_owned(),
        downloads.to_owned(),
        ImageSource::default(),
    )
    .unwrap()
}
