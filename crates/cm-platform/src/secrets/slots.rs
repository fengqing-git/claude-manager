//! A secret larger than one credential, replaced all or nothing. Windows Credential Manager
//! keeps at most 2,560 bytes per credential, so the value goes in pieces to whichever of two
//! sets (`<item>:a:<n>`, `<item>:b:<n>`) is not in use; then the index `<item>`, a single
//! credential naming the set, its length and its SHA-256, switches to them; the old set goes
//! last. A write cut short anywhere before the switch leaves the previous value readable.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::SecretError;

const PIECE: usize = 2048;

/// One namespace of a credential store, by item name. Deleting a missing item succeeds.
pub(super) trait Credentials {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError>;
    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError>;
    fn delete(&self, name: &str) -> Result<(), SecretError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Set {
    A,
    B,
}

impl Set {
    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    set: Set,
    length: usize,
    sha256: String,
}

/// `item` holds at most `limit` bytes.
pub(super) struct Slots<'a> {
    pub(super) item: &'a str,
    pub(super) limit: usize,
}

impl Slots<'_> {
    pub(super) fn read(
        &self,
        credentials: &dyn Credentials,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        let Some(index) = self.index(credentials)? else {
            return Ok(None);
        };
        if index.length > self.limit {
            return Err(SecretError::Damaged);
        }
        // Reserved up front so the secret is never copied by a growing vector.
        let mut value = Zeroizing::new(Vec::with_capacity(index.length));
        for number in 0..index.length.div_ceil(PIECE) {
            let piece = credentials
                .get(&self.piece(index.set, number))?
                .ok_or(SecretError::Damaged)?;
            if piece.len() != PIECE.min(index.length - value.len()) {
                return Err(SecretError::Damaged);
            }
            value.extend_from_slice(&piece);
        }
        if digest(&value) != index.sha256 {
            return Err(SecretError::Damaged);
        }
        Ok(Some(value))
    }

    pub(super) fn write(
        &self,
        credentials: &dyn Credentials,
        value: &[u8],
    ) -> Result<(), SecretError> {
        if value.len() > self.limit {
            return Err(SecretError::TooLarge { limit: self.limit });
        }
        let current = match self.index(credentials) {
            Ok(index) => index.map(|index| index.set),
            // Unreadable already; the new index replaces it.
            Err(SecretError::Malformed(_)) => None,
            Err(error) => return Err(error),
        };
        let next = current.map_or(Set::A, Set::other);
        self.clear(credentials, next)?;
        for (number, piece) in value.chunks(PIECE).enumerate() {
            credentials.set(&self.piece(next, number), piece)?;
        }
        let index = Index {
            set: next,
            length: value.len(),
            sha256: digest(value),
        };
        let index = serde_json::to_vec(&index).map_err(SecretError::Malformed)?;
        credentials.set(self.item, &index)?;
        // The new value is in place; what is left over goes with the next write or delete.
        if let Err(error) = self.clear(credentials, next.other()) {
            tracing::warn!(%error, "could not remove a replaced secret's pieces");
        }
        Ok(())
    }

    pub(super) fn delete(&self, credentials: &dyn Credentials) -> Result<(), SecretError> {
        credentials.delete(self.item)?;
        self.clear(credentials, Set::A)?;
        self.clear(credentials, Set::B)
    }

    fn index(&self, credentials: &dyn Credentials) -> Result<Option<Index>, SecretError> {
        let Some(bytes) = credentials.get(self.item)? else {
            return Ok(None);
        };
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(SecretError::Malformed)
    }

    fn clear(&self, credentials: &dyn Credentials, set: Set) -> Result<(), SecretError> {
        for number in 0..self.limit.div_ceil(PIECE) {
            credentials.delete(&self.piece(set, number))?;
        }
        Ok(())
    }

    fn piece(&self, set: Set, number: usize) -> String {
        format!("{}:{}:{number}", self.item, set.name())
    }
}

fn digest(value: &[u8]) -> String {
    Sha256::digest(value)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use super::*;

    const LIMIT: usize = 16 * 1024;
    const SLOTS: Slots<'static> = Slots {
        item: "remote:pairings",
        limit: LIMIT,
    };

    /// Credentials in a map; `budget` changes succeed before every later one fails.
    #[derive(Default)]
    struct Fake {
        items: RefCell<BTreeMap<String, Vec<u8>>>,
        budget: Cell<Option<usize>>,
    }

    impl Fake {
        fn spend(&self) -> Result<(), SecretError> {
            match self.budget.get() {
                Some(0) => Err(SecretError::Damaged),
                Some(left) => {
                    self.budget.set(Some(left - 1));
                    Ok(())
                }
                None => Ok(()),
            }
        }

        fn names(&self) -> Vec<String> {
            self.items.borrow().keys().cloned().collect()
        }
    }

    impl Credentials for Fake {
        fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
            Ok(self.items.borrow().get(name).cloned().map(Zeroizing::new))
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
            assert!(value.len() <= 2560, "one credential holds 2,560 bytes");
            self.spend()?;
            self.items
                .borrow_mut()
                .insert(name.to_owned(), value.to_vec());
            Ok(())
        }

        fn delete(&self, name: &str) -> Result<(), SecretError> {
            self.spend()?;
            self.items.borrow_mut().remove(name);
            Ok(())
        }
    }

    fn value(length: usize, seed: u8) -> Vec<u8> {
        (0..length)
            .map(|index| seed.wrapping_add(index as u8))
            .collect()
    }

    fn read(fake: &Fake) -> Option<Vec<u8>> {
        SLOTS.read(fake).unwrap().map(|value| value.to_vec())
    }

    #[test]
    fn round_trips_every_size_up_to_the_limit() {
        for length in [0, 1, PIECE - 1, PIECE, PIECE + 1, 3 * PIECE, LIMIT] {
            let fake = Fake::default();
            assert_eq!(read(&fake), None);
            SLOTS.write(&fake, &value(length, 7)).unwrap();
            assert_eq!(read(&fake), Some(value(length, 7)), "length {length}");
        }
    }

    #[test]
    fn replacing_keeps_only_the_new_pieces() {
        let fake = Fake::default();
        SLOTS.write(&fake, &value(LIMIT, 1)).unwrap();
        SLOTS.write(&fake, &value(PIECE + 5, 2)).unwrap();
        assert_eq!(read(&fake), Some(value(PIECE + 5, 2)));
        assert_eq!(
            fake.names(),
            [
                "remote:pairings",
                "remote:pairings:b:0",
                "remote:pairings:b:1"
            ]
        );
        SLOTS.write(&fake, &value(10, 3)).unwrap();
        assert_eq!(read(&fake), Some(value(10, 3)));
        assert_eq!(fake.names(), ["remote:pairings", "remote:pairings:a:0"]);
    }

    #[test]
    fn refuses_more_than_the_limit_before_touching_anything() {
        let fake = Fake::default();
        SLOTS.write(&fake, &value(100, 1)).unwrap();
        let before = fake.items.borrow().clone();
        fake.budget.set(Some(0));
        assert!(matches!(
            SLOTS.write(&fake, &value(LIMIT + 1, 2)),
            Err(SecretError::TooLarge { limit: LIMIT })
        ));
        assert_eq!(*fake.items.borrow(), before);
    }

    #[test]
    fn a_write_cut_short_anywhere_leaves_the_old_or_the_new_value() {
        let old = value(2 * PIECE + 9, 1);
        let new = value(3 * PIECE, 2);
        for budget in 0.. {
            let fake = Fake::default();
            SLOTS.write(&fake, &old).unwrap();
            fake.budget.set(Some(budget));
            let written = SLOTS.write(&fake, &new);
            fake.budget.set(None);
            let expected = if written.is_ok() { &new } else { &old };
            assert_eq!(read(&fake).as_ref(), Some(expected), "budget {budget}");
            if fake.names().len() == 4 && written.is_ok() {
                break;
            }
            assert!(budget < 100, "the write never completed");
        }
    }

    #[test]
    fn deleting_removes_every_piece_and_succeeds_when_empty() {
        let fake = Fake::default();
        SLOTS.delete(&fake).unwrap();
        SLOTS.write(&fake, &value(LIMIT, 1)).unwrap();
        SLOTS.write(&fake, &value(PIECE * 2, 2)).unwrap();
        SLOTS.delete(&fake).unwrap();
        assert!(fake.names().is_empty());
        assert_eq!(read(&fake), None);
    }

    #[test]
    fn a_delete_cut_short_reads_as_nothing_and_the_next_write_cleans_up() {
        let fake = Fake::default();
        SLOTS.write(&fake, &value(PIECE * 3, 1)).unwrap();
        fake.budget.set(Some(1));
        assert!(SLOTS.delete(&fake).is_err());
        fake.budget.set(None);
        assert_eq!(read(&fake), None);
        SLOTS.write(&fake, &value(5, 2)).unwrap();
        assert_eq!(read(&fake), Some(value(5, 2)));
        assert_eq!(fake.names(), ["remote:pairings", "remote:pairings:a:0"]);
    }

    #[test]
    fn notices_pieces_that_do_not_match_their_index() {
        let fake = Fake::default();
        SLOTS.write(&fake, &value(PIECE + 1, 1)).unwrap();
        fake.items
            .borrow_mut()
            .get_mut("remote:pairings:a:1")
            .unwrap()[0] ^= 1;
        assert!(matches!(SLOTS.read(&fake), Err(SecretError::Damaged)));
        fake.items.borrow_mut().remove("remote:pairings:a:1");
        assert!(matches!(SLOTS.read(&fake), Err(SecretError::Damaged)));
        fake.items
            .borrow_mut()
            .insert("remote:pairings:a:1".into(), vec![0; 2]);
        assert!(matches!(SLOTS.read(&fake), Err(SecretError::Damaged)));
    }

    #[test]
    fn an_unreadable_index_reads_as_malformed_and_is_overwritten() {
        let fake = Fake::default();
        fake.items
            .borrow_mut()
            .insert("remote:pairings".into(), b"not json".to_vec());
        assert!(matches!(SLOTS.read(&fake), Err(SecretError::Malformed(_))));
        SLOTS.write(&fake, b"{}").unwrap();
        assert_eq!(read(&fake), Some(b"{}".to_vec()));
    }

    #[test]
    fn an_index_claiming_more_than_the_limit_is_damaged() {
        let fake = Fake::default();
        let index = format!(
            r#"{{"set":"a","length":{},"sha256":"{}"}}"#,
            LIMIT + 1,
            digest(b"")
        );
        fake.items
            .borrow_mut()
            .insert("remote:pairings".into(), index.into_bytes());
        assert!(matches!(SLOTS.read(&fake), Err(SecretError::Damaged)));
    }
}
