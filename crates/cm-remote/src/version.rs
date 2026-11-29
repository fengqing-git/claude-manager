use crate::error::FormatError;

/// The protocol versions one side speaks: the contract the two apps follow inside a channel.
/// Each session agrees on the highest version both sides list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolVersions(Vec<u16>);

impl ProtocolVersions {
    pub const MAX_COUNT: usize = 16;

    /// Versions are listed from lowest to highest; 0 is not a version.
    pub fn new(versions: &[u16]) -> Result<Self, FormatError> {
        let is_ascending = versions.windows(2).all(|pair| pair[0] < pair[1]);
        if versions.is_empty()
            || versions.len() > Self::MAX_COUNT
            || versions.contains(&0)
            || !is_ascending
        {
            return Err(FormatError::Value("protocol versions"));
        }
        Ok(Self(versions.to_vec()))
    }

    pub fn as_slice(&self) -> &[u16] {
        &self.0
    }

    pub fn contains(&self, version: u16) -> bool {
        self.0.contains(&version)
    }

    pub fn highest_common(&self, other: &Self) -> Option<u16> {
        self.0
            .iter()
            .rev()
            .find(|version| other.contains(**version))
            .copied()
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        self.0
            .iter()
            .flat_map(|version| version.to_be_bytes())
            .collect()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, FormatError> {
        let (pairs, rest) = bytes.as_chunks::<2>();
        if !rest.is_empty() {
            return Err(FormatError::Length {
                what: "protocol versions",
                actual: bytes.len(),
            });
        }
        let versions: Vec<u16> = pairs.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
        Self::new(&versions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrees_on_the_highest_version_both_speak() {
        let phone = ProtocolVersions::new(&[1, 2, 3]).unwrap();
        let computer = ProtocolVersions::new(&[2, 3, 4]).unwrap();
        assert_eq!(phone.highest_common(&computer), Some(3));
        assert_eq!(computer.highest_common(&phone), Some(3));
        let other = ProtocolVersions::new(&[5]).unwrap();
        assert_eq!(phone.highest_common(&other), None);
    }

    #[test]
    fn refuses_lists_that_are_empty_unordered_or_too_long() {
        assert!(ProtocolVersions::new(&[]).is_err());
        assert!(ProtocolVersions::new(&[2, 1]).is_err());
        assert!(ProtocolVersions::new(&[1, 1]).is_err());
        assert!(ProtocolVersions::new(&[0, 1]).is_err());
        let seventeen: Vec<u16> = (1..=17).collect();
        assert!(ProtocolVersions::new(&seventeen).is_err());
        assert!(ProtocolVersions::new(&seventeen[..16]).is_ok());
    }

    #[test]
    fn round_trips_and_refuses_odd_lengths() {
        let versions = ProtocolVersions::new(&[1, 258]).unwrap();
        assert_eq!(versions.encode(), vec![0, 1, 1, 2]);
        assert_eq!(
            ProtocolVersions::decode(&versions.encode()).unwrap(),
            versions
        );
        assert!(ProtocolVersions::decode(&[0, 1, 0]).is_err());
    }
}
