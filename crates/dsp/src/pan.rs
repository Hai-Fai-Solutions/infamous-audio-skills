//! Pan law of the v0.11.0 mixer: W3C Web Audio `StereoPannerNode` (§6.3.3), with the optional
//! √2 compensation for mono sources.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, SQRT_2};

/// Gains for a stereo input: `outL = l_from_l·L + l_from_r·R`, `outR = r_from_r·R + r_from_l·L`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BalanceGains {
    /// Left output from left input.
    pub l_from_l: f32,
    /// Left output from right input.
    pub l_from_r: f32,
    /// Right output from right input.
    pub r_from_r: f32,
    /// Right output from left input.
    pub r_from_l: f32,
}

/// Left and right gains placing a mono source at `pan` (−1 left … +1 right).
pub fn mono_gains(pan: f32, compensate: bool) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    if pan == 0.0 {
        return if compensate {
            (1.0, 1.0)
        } else {
            (FRAC_1_SQRT_2, FRAC_1_SQRT_2)
        };
    }
    let x = (pan + 1.0) * 0.5;
    let (sin, cos) = (x * FRAC_PI_2).sin_cos();
    let k = if compensate { SQRT_2 } else { 1.0 };
    (cos * k, sin * k)
}

/// Balance gains for a stereo source; exactly the identity at `pan == 0`.
pub fn balance_gains(pan: f32) -> BalanceGains {
    let pan = pan.clamp(-1.0, 1.0);
    if pan == 0.0 {
        return BalanceGains {
            l_from_l: 1.0,
            l_from_r: 0.0,
            r_from_r: 1.0,
            r_from_l: 0.0,
        };
    }
    if pan < 0.0 {
        let (sin, cos) = ((pan + 1.0) * FRAC_PI_2).sin_cos();
        BalanceGains {
            l_from_l: 1.0,
            l_from_r: cos,
            r_from_r: sin,
            r_from_l: 0.0,
        }
    } else {
        let (sin, cos) = (pan * FRAC_PI_2).sin_cos();
        BalanceGains {
            l_from_l: cos,
            l_from_r: 0.0,
            r_from_r: 1.0,
            r_from_l: sin,
        }
    }
}

/// Applies balance gains in place to a stereo pair.
pub fn apply_balance(l: &mut [f32], r: &mut [f32], g: &BalanceGains) {
    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
        let (x, y) = (*a, *b);
        *a = x * g.l_from_l + y * g.l_from_r;
        *b = y * g.r_from_r + x * g.r_from_l;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, SQRT_2};

    fn ref_mono(pan: f64, compensate: bool) -> (f64, f64) {
        let x = (pan + 1.0) / 2.0;
        let k = if compensate { SQRT_2 } else { 1.0 };
        ((x * FRAC_PI_2).cos() * k, (x * FRAC_PI_2).sin() * k)
    }

    #[test]
    fn mono_gains_follow_the_equal_power_law() {
        for pan in [-1.0_f32, -0.5, -0.1, 0.3, 0.75, 1.0] {
            for compensate in [false, true] {
                let (l, r) = mono_gains(pan, compensate);
                let (el, er) = ref_mono(f64::from(pan), compensate);
                assert!((f64::from(l) - el).abs() < 1e-6, "pan {pan}");
                assert!((f64::from(r) - er).abs() < 1e-6, "pan {pan}");
            }
        }
    }

    #[test]
    fn mono_centre_is_unity_when_compensated_and_minus_3db_otherwise() {
        assert_eq!(mono_gains(0.0, true), (1.0, 1.0));
        let (l, r) = mono_gains(0.0, false);
        assert!((l - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-7);
        assert_eq!(l, r);
    }

    #[test]
    fn stereo_balance_centre_is_an_exact_passthrough() {
        let g = balance_gains(0.0);
        let mut l = vec![0.3_f32, -0.7, 1e-12];
        let mut r = vec![0.1_f32, 0.9, -1e-12];
        let (l0, r0) = (l.clone(), r.clone());
        apply_balance(&mut l, &mut r, &g);
        assert_eq!(l, l0);
        assert_eq!(r, r0);
    }

    #[test]
    fn stereo_balance_matches_the_w3c_formulas() {
        // pan <= 0: x = pan + 1; outL = L + R*cos(x*pi/2); outR = R*sin(x*pi/2)
        let g = balance_gains(-0.5);
        let (mut l, mut r) = (vec![0.4_f32], vec![0.6_f32]);
        apply_balance(&mut l, &mut r, &g);
        let x = 0.5_f64;
        assert!((f64::from(l[0]) - (0.4 + 0.6 * (x * FRAC_PI_2).cos())).abs() < 1e-6);
        assert!((f64::from(r[0]) - 0.6 * (x * FRAC_PI_2).sin()).abs() < 1e-6);
        // pan > 0: x = pan; outL = L*cos(x*pi/2); outR = R + L*sin(x*pi/2)
        let g = balance_gains(0.25);
        let (mut l, mut r) = (vec![0.4_f32], vec![0.6_f32]);
        apply_balance(&mut l, &mut r, &g);
        let x = 0.25_f64;
        assert!((f64::from(l[0]) - 0.4 * (x * FRAC_PI_2).cos()).abs() < 1e-6);
        assert!((f64::from(r[0]) - (0.6 + 0.4 * (x * FRAC_PI_2).sin())).abs() < 1e-6);
    }

    #[test]
    fn pan_outside_the_range_is_clamped() {
        assert_eq!(mono_gains(5.0, true), mono_gains(1.0, true));
        assert_eq!(balance_gains(-3.0), balance_gains(-1.0));
    }
}
