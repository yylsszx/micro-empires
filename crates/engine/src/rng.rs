//! Deterministic random numbers: xoshiro256++ with a splitmix64 seeder,
//! plus coordinate hashes for stable per-tile variation.
//!
//! There is exactly one stream per world and every consumer draws from it in
//! a fixed order, which is what makes whole-simulation runs reproducible.

pub struct Rng {
    s: [u64; 4],
}

fn splitmix(x: &mut u64) -> u64 {
    *x = x.wrapping_add(0x9E3779B97F4A7C15);
    let mut z = *x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

impl Rng {
    pub fn seeded(seed: u64) -> Rng {
        let mut x = seed;
        Rng {
            s: [
                splitmix(&mut x),
                splitmix(&mut x),
                splitmix(&mut x),
                splitmix(&mut x),
            ],
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let result = self.s[0]
            .wrapping_add(self.s[3])
            .rotate_left(23)
            .wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    /// Uniform integer in `0..n` (n > 0), rejection-sampled so no modulo bias.
    pub fn below(&mut self, n: u32) -> u32 {
        assert!(n > 0, "rng.below(0)");
        let zone = u32::MAX - (u32::MAX - n + 1) % n;
        loop {
            let v = (self.next_u64() >> 32) as u32;
            if v <= zone {
                return v % n;
            }
        }
    }

    pub fn usize_below(&mut self, n: usize) -> usize {
        self.below(n as u32) as usize
    }

    /// Uniform f32 in `[0, 1)`.
    pub fn f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / 16777216.0)
    }

    /// Uniform f32 in `[-1, 1)`.
    pub fn f32_sym(&mut self) -> f32 {
        self.f32() * 2.0 - 1.0
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }

    /// Sign: -1, 0 or +1 with roughly equal odds (used for wander offsets).
    pub fn ternary(&mut self) -> i32 {
        match self.below(3) {
            0 => -1,
            2 => 1,
            _ => 0,
        }
    }

    /// Standard-normal sample (Box–Muller). Deterministic per call site.
    pub fn gauss(&mut self) -> f32 {
        let u = 1.0 - self.f32();
        let v = self.f32();
        (-2.0 * (u).ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }

    pub fn pick<'a, T>(&mut self, slice: &'a [T]) -> &'a T {
        &slice[self.usize_below(slice.len())]
    }

    /// True with probability `p` that already failed once before.
    pub fn state(&self) -> [u64; 4] {
        self.s
    }
    pub fn set_state(&mut self, s: [u64; 4]) {
        self.s = s;
    }
}

/// A stable 64-bit hash of a tile coordinate pair and the world seed:
/// the source of all per-tile dither and decor variation.
pub fn hash2(x: i32, y: i32, seed: u64) -> u64 {
    let mut z = (x as u64 as u128).wrapping_mul(0x9E3779B97F4A7C15)
        ^ (y as u64 as u128).wrapping_mul(0xC2B2AE3D27D4EB4F)
        ^ ((seed as u128) << 1);
    z = z.wrapping_add(0x165667B19E3779F9);
    let mut z = z as u64;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

/// hash2 mapped to `0..1`.
pub fn hash01(x: i32, y: i32, seed: u64) -> f32 {
    (hash2(x, y, seed) >> 40) as f32 * (1.0 / 16777216.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_sequence() {
        let mut a = Rng::seeded(42);
        let mut b = Rng::seeded(42);
        for _ in 0..1000 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut c = Rng::seeded(43);
        assert_ne!(a.next_u64(), c.next_u64());
    }

    #[test]
    fn below_stays_in_range() {
        let mut r = Rng::seeded(7);
        for _ in 0..10_000 {
            let v = r.below(7);
            assert!(v < 7);
        }
    }

    #[test]
    fn below_is_reasonably_uniform() {
        let mut r = Rng::seeded(9);
        let mut bins = [0u32; 5];
        for _ in 0..50_000 {
            bins[r.below(5) as usize] += 1;
        }
        for b in bins {
            assert!(b > 9_000 && b < 11_000, "bins={:?}", bins);
        }
    }

    #[test]
    fn hash_is_position_stable() {
        assert_eq!(hash2(3, 4, 5), hash2(3, 4, 5));
        assert_ne!(hash2(3, 4, 5), hash2(4, 3, 5));
        assert_ne!(hash01(3, 4, 5), hash01(3, 4, 6));
    }

    #[test]
    fn state_roundtrip() {
        let mut a = Rng::seeded(11);
        for _ in 0..100 {
            a.next_u64();
        }
        let s = a.state();
        let x1 = a.next_u64();
        let mut b = Rng::seeded(0);
        b.set_state(s);
        let x2 = b.next_u64();
        assert_eq!(x1, x2);
    }
}
