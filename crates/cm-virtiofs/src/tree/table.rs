//! A hash table in many small parts. Growing or shrinking moves one part at a time, so no single
//! request waits for the whole table, and a part that empties gives its memory back.

use std::hash::{Hash, RandomState};

use hashbrown::HashMap;

use super::pages::Pages;

const PARTS: usize = 64;
/// A part keeps room for this many entries once it had it.
const KEPT: usize = 448;

type Part<K, V> = HashMap<K, V, RandomState, Pages>;

pub(super) trait Key: Eq + Hash {
    /// Decides the key's part. Only needs to differ between most keys.
    fn number(&self) -> u64;
}

pub(super) struct Table<K, V> {
    parts: Box<[Part<K, V>]>,
}

impl<K, V> Default for Table<K, V> {
    fn default() -> Self {
        Self {
            parts: std::iter::repeat_with(Part::default).take(PARTS).collect(),
        }
    }
}

/// Fibonacci hashing: neighbours spread evenly, and so do numbers with a common factor.
fn part_of(number: u64) -> usize {
    (number.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (u64::BITS - PARTS.ilog2())) as usize
}

/// Halves a part once it is no more than a quarter full. It is at most half full then, so it has
/// to change a good deal before it moves again.
fn give_room_back<K: Key, V>(part: &mut Part<K, V>) {
    part.shrink_to((part.len() * 2).max(KEPT));
}

impl<K: Key, V> Table<K, V> {
    fn part(&self, key: &K) -> &Part<K, V> {
        &self.parts[part_of(key.number())]
    }

    fn part_mut(&mut self, key: &K) -> &mut Part<K, V> {
        &mut self.parts[part_of(key.number())]
    }

    pub(super) fn len(&self) -> usize {
        self.parts.iter().map(HashMap::len).sum()
    }

    pub(super) fn contains_key(&self, key: &K) -> bool {
        self.part(key).contains_key(key)
    }

    pub(super) fn get(&self, key: &K) -> Option<&V> {
        self.part(key).get(key)
    }

    pub(super) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.part_mut(key).get_mut(key)
    }

    pub(super) fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.part_mut(&key).insert(key, value)
    }

    pub(super) fn remove(&mut self, key: &K) -> Option<V> {
        let part = self.part_mut(key);
        let removed = part.remove(key);
        give_room_back(part);
        removed
    }

    pub(super) fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        for part in &mut self.parts {
            part.retain(&mut keep);
            give_room_back(part);
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.parts.iter().flatten()
    }

    /// The bytes each part holds, used or not.
    #[cfg(test)]
    pub(super) fn room(&self) -> Vec<usize> {
        self.parts.iter().map(HashMap::allocation_size).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(count: u64) -> Table<u64, u64> {
        let mut table = Table::default();
        for number in 0..count {
            assert_eq!(table.insert(number, number + 1), None);
        }
        table
    }

    fn total(table: &Table<u64, u64>) -> usize {
        table.room().iter().sum()
    }

    #[test]
    fn it_gives_its_room_back_as_it_empties() {
        let mut table = filled(400_000);
        let full = total(&table);
        for number in 1_000..400_000 {
            assert_eq!(table.remove(&number), Some(number + 1));
        }
        assert!(total(&table) < full / 8, "{} of {full}", total(&table));
        assert_eq!(table.len(), 1_000);
        assert!((0..1_000).all(|number| table.get(&number) == Some(&(number + 1))));

        let mut table = filled(400_000);
        table.retain(|&number, _| number < 1_000);
        assert!(total(&table) < full / 8, "{} of {full}", total(&table));
        assert_eq!(table.iter().map(|(number, _)| number).sum::<u64>(), 499_500);
    }

    #[test]
    fn coming_and_going_does_not_resize_it_over_and_over() {
        let mut table = filled(400_000);
        for number in 105_000..400_000 {
            table.remove(&number);
        }
        let settled = table.room();
        // Every part is less than half full by now, and passes that line each time.
        for _ in 0..5 {
            for number in 105_000..125_000 {
                table.insert(number, number);
            }
            assert_eq!(table.room(), settled);
            for number in 105_000..125_000 {
                table.remove(&number);
            }
            assert_eq!(table.room(), settled);
        }
    }

    #[test]
    fn one_change_moves_only_a_small_share_of_it() {
        const LARGE: usize = 10_000;
        let mut table = Table::default();
        let mut before = table.room();
        let mut moves = 0;
        let mut check = |table: &Table<u64, u64>| {
            let now = table.room();
            let changed = now.iter().zip(&before).filter(|(now, was)| now != was);
            let moved: usize = changed.map(|(now, _)| now).sum();
            if table.len() > LARGE && moved > 0 {
                let whole: usize = now.iter().sum();
                assert!(moved <= whole / 16, "{moved} of {whole} bytes at once");
                moves += 1;
            }
            before = now;
        };
        for number in 0..60_000 {
            table.insert(number, number);
            check(&table);
        }
        for number in 0..60_000 {
            table.remove(&number);
            check(&table);
        }
        assert!(moves > PARTS * 2, "only {moves} moves");
    }

    #[test]
    fn numbers_that_share_a_factor_still_fill_every_part_alike() {
        for step in [1, 2, 64, 4096] {
            let mut sizes = [0; PARTS];
            for number in 0..64_000 {
                sizes[part_of(1_000_000_007 + number * step)] += 1;
            }
            assert!(
                sizes.iter().all(|size| (500..2_000).contains(size)),
                "every {step}th number: {sizes:?}"
            );
        }
    }
}
