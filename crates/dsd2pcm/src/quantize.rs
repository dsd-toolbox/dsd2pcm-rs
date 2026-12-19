//! Requantising `f64` samples (digital full scale +-1.0) to 16 or 24-bit integers.
//!
//! 16-bit output is dithered with triangular (TPDF) noise of +-1 LSB: the difference of
//! two uniform draws from the 64-bit xorshift generator with the output multiplier
//! (Vigna, "An experimental exploration of Marsaglia's xorshift generators, scrambled",
//! `xorshift64*`: shifts 12, 25 and 27, multiplier 0x2545F4914F6CDD1D), seeded with the
//! 64-bit golden-ratio constant 0x9E3779B97F4A7C15. The draws are the top 53 bits of the
//! product divided by 2^53. 24-bit output is rounded without dither. Both clamp to the
//! integer range, and the output is deterministic: the same samples in the same order give
//! the same integers on every platform.
//!
//! This is the quantiser of the toolbox's converting application; the PCM that
//! [`crate::convert`] and [`crate::frames`] produce is already 24-bit and does not use it.

/// A deterministic requantiser to 16 or 24 bits; see the [module](self).
#[derive(Clone, Debug)]
pub struct Quantizer {
    bits: u32,
    state: u64,
}

const SEED: u64 = 0x9E37_79B9_7F4A_7C15;
const MULT: u64 = 0x2545_F491_4F6C_DD1D;

impl Quantizer {
    /// A quantiser to `bits` bits: 24 rounds, anything else is taken as 16 and dithers.
    pub fn new(bits: u32) -> Self {
        Quantizer { bits, state: SEED }
    }

    /// The bit depth: 24, or 16 for every other value given to [`Quantizer::new`].
    pub fn bits(&self) -> u32 {
        if self.bits == 24 {
            24
        } else {
            16
        }
    }

    /// A uniform draw in `[0, 1)`.
    fn uniform(&mut self) -> f64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        (x.wrapping_mul(MULT) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// The integer for sample `x`. Every call with 16 bits advances the generator by two
    /// draws.
    pub fn sample(&mut self, x: f64) -> i32 {
        if self.bits == 24 {
            (x * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32
        } else {
            let dither = self.uniform() - self.uniform();
            (x * 32_768.0 + dither).round().clamp(-32_768.0, 32_767.0) as i32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_four_bit_rounds_and_clamps() {
        let mut q = Quantizer::new(24);
        assert_eq!(q.sample(0.0), 0);
        assert_eq!(q.sample(1.0), 8_388_607);
        assert_eq!(q.sample(-1.0), -8_388_608);
        assert_eq!(q.sample(2.0), 8_388_607);
        assert_eq!(q.sample(0.5 / 8_388_608.0 * 3.0), 2);
    }

    #[test]
    fn sixteen_bit_dither_follows_the_generator() {
        // The generator's first draws, worked by hand from its definition.
        let mut s = SEED;
        let mut draw = || {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            (s.wrapping_mul(MULT) >> 11) as f64 / 9_007_199_254_740_992.0
        };
        let mut q = Quantizer::new(16);
        for x in [0.0, 0.25, -0.7, 1.5, -1.5] {
            let d = draw() - draw();
            let want = (x * 32_768.0 + d).round().clamp(-32_768.0, 32_767.0) as i32;
            assert_eq!(q.sample(x), want);
        }
        // Silence stays within one LSB.
        let mut q = Quantizer::new(16);
        assert!((0..1000).all(|_| q.sample(0.0).abs() <= 1));
        assert_eq!(Quantizer::new(8).bits(), 16);
    }
}
