//! Deterministic random draws (SplitMix64): the same seed replays the same experiment on any machine.

#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// A generator for one (village, step): independent of the order villages are processed in.
    pub fn for_step(seed: i64, village: u128, step: u64) -> Self {
        let mut r = Self((seed as u64) ^ (village as u64).rotate_left(17) ^ ((village >> 64) as u64).rotate_left(41) ^ step.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        r.next_u64(); // decorrelate nearby seeds
        r
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Standard normal (Box-Muller).
    fn normal(&mut self) -> f64 {
        let u1 = self.unit().max(f64::MIN_POSITIVE);
        let u2 = self.unit();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    /// Number of events for an expected `lambda` (whole people, never fractions: a village of 250 has
    /// about 0.01 births per 5-minute tick).
    pub fn poisson(&mut self, lambda: f64) -> i64 {
        if lambda <= 0.0 || !lambda.is_finite() {
            return 0;
        }
        if lambda > 30.0 {
            return (lambda + lambda.sqrt() * self.normal()).round().max(0.0) as i64;
        }
        let limit = (-lambda).exp();
        let (mut k, mut p) = (0i64, 1.0);
        loop {
            p *= self.unit();
            if p <= limit {
                return k;
            }
            k += 1;
        }
    }

    /// Successes among `n` trials of probability `p`.
    pub fn binomial(&mut self, n: i64, p: f64) -> i64 {
        if n <= 0 || p <= 0.0 {
            return 0;
        }
        if p >= 1.0 {
            return n;
        }
        let (mean, var) = (n as f64 * p, n as f64 * p * (1.0 - p));
        if n > 50 {
            // Rare events among many: Poisson (exact enough, and unbiased where a rounded normal is not).
            if p < 0.05 {
                return self.poisson(mean).min(n);
            }
            if var > 20.0 {
                return (mean + var.sqrt() * self.normal()).round().clamp(0.0, n as f64) as i64;
            }
        }
        (0..n).filter(|_| self.unit() < p).count() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::Rng;

    #[test]
    fn same_seed_same_draws() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        assert!((0..50).all(|_| a.next_u64() == b.next_u64()));
        assert_ne!(Rng::new(7).next_u64(), Rng::new(8).next_u64());
    }

    #[test]
    fn steps_and_villages_are_independent() {
        let first = Rng::for_step(1, 10, 0).next_u64();
        assert_ne!(first, Rng::for_step(1, 11, 0).next_u64());
        assert_ne!(first, Rng::for_step(1, 10, 1).next_u64());
        assert_eq!(first, Rng::for_step(1, 10, 0).next_u64());
    }

    #[test]
    fn poisson_mean_is_close() {
        for lambda in [0.01, 0.5, 4.0, 80.0] {
            let mut r = Rng::new(42);
            let n = 20_000;
            let mean = (0..n).map(|_| r.poisson(lambda)).sum::<i64>() as f64 / n as f64;
            assert!((mean - lambda).abs() < lambda * 0.1 + 0.01, "lambda {lambda}: mean {mean}");
        }
    }

    #[test]
    fn binomial_bounds_and_mean() {
        let mut r = Rng::new(3);
        assert_eq!(r.binomial(0, 0.5), 0);
        assert_eq!(r.binomial(10, 0.0), 0);
        assert_eq!(r.binomial(10, 1.0), 10);
        for n in [20, 1000] {
            let mean = (0..5000).map(|_| r.binomial(n, 0.1)).sum::<i64>() as f64 / 5000.0;
            assert!((mean - n as f64 * 0.1).abs() < n as f64 * 0.01 + 0.2, "n {n}: {mean}");
        }
    }
}
