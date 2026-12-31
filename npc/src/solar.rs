//! The hour of the sun: what a planet's clock must add to the turns it has made for noon to be when the star is at its
//! highest over the colony. The game counts the same (`planet_body.gd::solar_shift_s`, `kepler_orbit.gd`), so that its
//! crowds and the NPCs are up at the same time, by daylight; both are pinned by the same figures.
//!
//! The orbit is a pure function of time: nothing is asked of anybody once the elements are known.

use std::f64::consts::TAU;

const AU_M: f64 = 1.495978707e11;
const G: f64 = 6.6743e-11;

/// A planet's way round its star, as resourcesDynamic states it. Angles in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    pub periapsis_au: f64,
    pub apoapsis_au: f64,
    pub inc: f64,
    pub node: f64,
    pub arg_peri: f64,
    pub mean_anomaly: f64,
    pub tilt: f64,
    pub mass_kg: f64,
    pub star_kg: f64,
}

type V = [f64; 3];

/// Turned by `a` radians about an axis of the reference frame (Y up).
fn about_x([x, y, z]: V, a: f64) -> V {
    [x, y * a.cos() - z * a.sin(), y * a.sin() + z * a.cos()]
}

fn about_z([x, y, z]: V, a: f64) -> V {
    [x * a.cos() - y * a.sin(), x * a.sin() + y * a.cos(), z]
}

impl Orbit {
    /// Where the planet is from its star, in metres, at the Unix second `t`.
    fn position_at(&self, t: f64) -> V {
        let (rp, ra) = (self.periapsis_au.min(self.apoapsis_au), self.periapsis_au.max(self.apoapsis_au));
        let a = 0.5 * (rp + ra) * AU_M;
        let e = ((ra - rp) / (ra + rp).max(1e-12)).max(0.0);
        let mean_motion = (G * (self.star_kg + self.mass_kg) / a.powi(3)).sqrt();
        let m = (self.mean_anomaly + mean_motion * t).rem_euclid(TAU);
        let mut ea = m;
        for _ in 0..16 {
            ea -= (ea - e * ea.sin() - m) / (1.0 - e * ea.cos()).max(1e-12);
        }
        let flat = [a * (ea.cos() - e), 0.0, a * (1.0 - e * e).max(0.0).sqrt() * ea.sin()];
        about_z(about_x(about_z(flat, self.node), self.inc), self.arg_peri)
    }

    /// How much of a day (0..1) the sun of `longitude` (degrees, `atan2(z, x)` in the planet's frame) is ahead of the
    /// planet's turns at the Unix second `t`.
    pub fn solar_shift(&self, longitude: f64, t: f64) -> f64 {
        let to_star = about_z(self.position_at(t).map(|v| -v), -self.tilt);
        let ahead = -longitude.to_radians() - (-to_star[2]).atan2(to_star[0]);
        (ahead / TAU + 0.5).rem_euclid(1.0)
    }
}

#[cfg(test)]
pub(crate) const SANDBOX: Orbit = Orbit {
    periapsis_au: 0.5335,
    apoapsis_au: 0.5665,
    inc: 0.02617993877991494,
    node: 1.9198621771937625,
    arg_peri: std::f64::consts::FRAC_PI_4,
    mean_anomaly: 0.3490658503988659,
    tilt: 0.2617993877991494,
    mass_kg: 4.7059360000000005e24,
    star_kg: 1.5088184e30,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's figures (`test_solar_time.gd`), number for number.
    #[test]
    fn the_sun_is_where_the_game_has_it() {
        for (t, hours) in [(1_798_382_109.0, 15.378_899_85), (1_798_472_109.0, 15.266_760_19)] {
            let h = SANDBOX.solar_shift(39.56, t) * 24.0;
            assert!((h - hours).abs() < 1e-4, "{h} for {hours}");
        }
    }
}
