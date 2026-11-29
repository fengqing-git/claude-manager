//! The Linux image release of the pinned version on a stand-in for GitHub Releases: a
//! `.tar.xz` holding a small `disk.raw`, and the signed component list naming it. The fake can
//! stall halfway through the download.

use std::io::Write;

use cm_daemon::auth::fake::{FakeComponent, FakeGitHub, FakeSigner};
use sha2::{Digest, Sha512};

pub struct ImageSite {
    pub github: FakeGitHub,
    /// The pinned version, which the release carries.
    pub version: String,
}

impl ImageSite {
    pub async fn start() -> Self {
        Self::signed_by(FakeSigner::Release).await
    }

    /// With the component list signed by `signer`.
    pub async fn signed_by(signer: FakeSigner) -> Self {
        let github = FakeGitHub::start().await;
        let version = FakeGitHub::linux_image_version();
        let (disk, archive) = image();
        let component = FakeComponent {
            id: "linux-base".into(),
            kind: "linux-image".into(),
            version: version.clone(),
            size: archive.len() as u64,
            sha512: Some(hex(&Sha512::digest(&archive))),
            raw_sha512: Some(hex(&Sha512::digest(&disk))),
            ..FakeComponent::default()
        };
        github.publish_linux_image(
            platform(),
            component,
            &format!("test-image-{version}.tar.xz"),
            archive,
            signer,
        );
        Self { github, version }
    }
}

pub fn platform() -> &'static str {
    if cfg!(windows) {
        "windows-x64"
    } else {
        "macos-arm64"
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The disk and the archive holding it.
fn image() -> (Vec<u8>, Vec<u8>) {
    let mut disk = vec![0u8; 3 << 20];
    disk[..4].copy_from_slice(b"GPT!");
    // Random-ish bytes keep the archive from compressing to nothing.
    for (index, byte) in disk[4096..(1 << 20)].iter_mut().enumerate() {
        *byte = u8::try_from((index * 7919) % 251).unwrap();
    }
    let mut archive = Vec::new();
    {
        let encoder = liblzma::write::XzEncoder::new(&mut archive, 1);
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(disk.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "disk.raw", disk.as_slice())
            .unwrap();
        let output = builder.into_inner().unwrap().finish().unwrap();
        Write::flush(output).unwrap();
    }
    (disk, archive)
}
