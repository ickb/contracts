//! Seeded random numbers, so that every run of a check draws the same inputs.

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64, name: &str) -> Random {
        Random(name.bytes().fold(seed, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)))
    }

    /// SplitMix64.
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    pub fn between(&mut self, low: i64, high: i64) -> i64 {
        low + self.below((high - low + 1) as u64) as i64
    }

    pub fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    pub fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize].clone()
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }

    pub fn hash(&mut self) -> [u8; 32] {
        self.bytes(32).try_into().unwrap()
    }

    /// A number of up to `bits` bits, all lengths equally often.
    pub fn number(&mut self, bits: u32) -> u128 {
        let whole = (self.next() as u128) << 64 | self.next() as u128;
        whole >> (128 - 1 - self.below(bits as u64) as u32)
    }

    /// A number where overflows and carries are near.
    pub fn edge(&mut self) -> u64 {
        const EDGES: [u64; 12] =
            [0, 1, 2, 31, 63, u64::MAX, u64::MAX - 1, 1 << 63, i64::MAX as u64, 1 << 32, u32::MAX as u64, 1 << 31];
        if self.one_in(2) {
            self.pick(&EDGES)
        } else {
            self.next()
        }
    }
}
