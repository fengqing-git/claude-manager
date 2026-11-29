//! `SHA512SUMS` files as published next to Debian cloud images.

use std::collections::BTreeMap;

use super::ImageError;
use super::digest::Sha512Digest;

/// File name → digest. Accepts both text (`hash  name`) and binary (`hash *name`) lines.
pub(crate) fn parse(text: &str) -> Result<BTreeMap<String, Sha512Digest>, ImageError> {
    let mut sums = BTreeMap::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (hash, name) = line
            .split_once(' ')
            .ok_or_else(|| ImageError::Checksums(format!("malformed line {line:?}")))?;
        let name = name
            .strip_prefix(' ')
            .or_else(|| name.strip_prefix('*'))
            .ok_or_else(|| ImageError::Checksums(format!("malformed line {line:?}")))?;
        if name.is_empty() || name.contains('/') {
            return Err(ImageError::Checksums(format!(
                "unexpected file name {name:?}"
            )));
        }
        if sums.insert(name.to_owned(), hash.parse()?).is_some() {
            return Err(ImageError::Checksums(format!(
                "duplicate entry for {name:?}"
            )));
        }
    }
    Ok(sums)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/SHA512SUMS");

    #[test]
    fn parses_published_checksum_file() {
        let sums = parse(FIXTURE).unwrap();
        assert_eq!(sums.len(), FIXTURE.lines().count());
        assert!(sums.contains_key("debian-13-genericcloud-arm64-20261001-2618.raw"));
        let digest = sums["debian-13-genericcloud-arm64-20261001-2618.tar.xz"];
        assert!(digest.to_string().starts_with("e5db094f06e3b60c"));
        assert_eq!(digest.to_string().len(), 128);
    }

    #[test]
    fn accepts_binary_mode_marker() {
        let line = format!("{} *disk.raw\n", "ab".repeat(64));
        assert!(parse(&line).unwrap().contains_key("disk.raw"));
    }

    #[test]
    fn rejects_malformed_lines() {
        for text in [
            "abc  name",
            &format!("{}name", "ab".repeat(64)),
            &format!("{}  ../etc/passwd", "ab".repeat(64)),
            &format!("{}  x\n{}  x", "ab".repeat(64), "cd".repeat(64)),
            &format!("{}  name", "zz".repeat(64)),
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }
}
