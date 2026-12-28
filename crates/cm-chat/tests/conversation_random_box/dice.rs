/// The same throws for the same seed.
pub(super) struct Dice(u64);

impl Dice {
    pub(super) fn new(seed: u64) -> Self {
        let mut dice = Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        for _ in 0..8 {
            dice.throw();
        }
        dice
    }

    fn throw(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub(super) fn between(&mut self, from: i64, to: i64) -> i64 {
        let range = u64::try_from(to - from).expect("a range");
        from + i64::try_from(self.throw() % range).expect("small")
    }

    pub(super) fn is_in(&mut self, percent: u64) -> bool {
        self.throw() % 100 < percent
    }
}
