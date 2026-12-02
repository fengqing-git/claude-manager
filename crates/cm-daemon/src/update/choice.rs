//! Which file of a release the daemon downloads: the patch from this version when the release
//! lists one and the app shell applies patches on this platform, unless that patch already
//! failed (to download, to apply or to verify); otherwise the whole release. A patch fails over
//! to the whole release once, never the other way.

use super::release::{ReleaseFile, VerifiedRelease};
use super::version::Version;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) file: ReleaseFile,
    /// The version the patch applies to; `None` for the whole release.
    pub(crate) patch_from: Option<Version>,
}

pub(crate) fn choose(
    release: &VerifiedRelease,
    current: Version,
    platform: &str,
    without_patch: bool,
) -> Wanted {
    match release.patch_for(current, platform) {
        Some(patch) if !without_patch => Wanted {
            file: patch.file.clone(),
            patch_from: Some(patch.from),
        },
        _ => Wanted {
            file: release.whole.clone(),
            patch_from: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use url::Url;

    use super::super::release::{ReleaseNotes, VerifiedPatch};
    use super::*;

    fn file(name: &str, size: u64) -> ReleaseFile {
        ReleaseFile {
            url: Url::parse(&format!(
                "https://github.com/o/r/releases/download/v0.3.0/{name}"
            ))
            .unwrap(),
            file: name.into(),
            size,
            sha256: [1; 32],
        }
    }

    fn release() -> VerifiedRelease {
        let v = |text| Version::parse(text).unwrap();
        VerifiedRelease {
            version: v("0.3.0"),
            notes: ReleaseNotes::default(),
            published_at: Timestamp::now(),
            whole: file("Claude-Manager-0.3.0-macos-arm64.zip", 400),
            patches: ["0.2.0", "0.2.1"]
                .into_iter()
                .map(|from| VerifiedPatch {
                    from: v(from),
                    file: file(
                        &format!("Claude-Manager-0.3.0-macos-arm64-from-{from}.cmpatch"),
                        10,
                    ),
                })
                .collect(),
        }
    }

    #[test]
    fn this_versions_patch_until_it_fails() {
        let release = release();
        let current = Version::parse("0.2.1").unwrap();
        let wanted = choose(&release, current, "macos-arm64", false);
        assert_eq!(wanted.patch_from, Some(current));
        assert_eq!(
            wanted.file.file,
            "Claude-Manager-0.3.0-macos-arm64-from-0.2.1.cmpatch"
        );
        assert_eq!(wanted.file.size, 10);
        let fallback = choose(&release, current, "macos-arm64", true);
        assert_eq!(fallback.patch_from, None);
        assert_eq!(fallback.file, release.whole);
    }

    #[test]
    fn the_whole_release_without_a_patch_for_this_version_or_platform() {
        let release = release();
        let older = Version::parse("0.1.9").unwrap();
        assert_eq!(
            choose(&release, older, "macos-arm64", false).file,
            release.whole
        );
        // A platform whose shell applies no patches.
        let current = Version::parse("0.2.0").unwrap();
        assert_eq!(
            choose(&release, current, "linux-x64", false).file,
            release.whole
        );
    }

    #[test]
    fn windows_takes_its_patch_setup_program_until_it_fails() {
        let mut release = release();
        let from = Version::parse("0.2.1").unwrap();
        release.whole = file("Claude-Manager-0.3.0-windows-x64-setup.exe", 400);
        release.patches = vec![VerifiedPatch {
            from,
            file: file("Claude-Manager-0.3.0-windows-x64-from-0.2.1-patch.exe", 12),
        }];
        let wanted = choose(&release, from, "windows-x64", false);
        assert_eq!(wanted.patch_from, Some(from));
        assert_eq!(
            wanted.file.file,
            "Claude-Manager-0.3.0-windows-x64-from-0.2.1-patch.exe"
        );
        assert_eq!(
            choose(&release, from, "windows-x64", true).file,
            release.whole
        );
    }
}
