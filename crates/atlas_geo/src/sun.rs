//! Where the sun is: the ellipse of the Earth's way around it (Meeus, *Astronomical Algorithms*, second
//! edition, chapter 25), and the largest waves that the other planets and the Moon make in it. Between 1950
//! and 2050 it is within 5 seconds of arc of its place among the stars, 1.5 in the root mean square (measured
//! by `tests/sun.rs`), where an eclipse is total if the Moon is in its place as well. That the Earth's axis
//! nods, by up to 9 seconds of arc, is left out for all that is in the sky.

use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// Julian Date for a Unix timestamp (seconds since 1970-01-01T00:00:00Z).
#[inline]
pub fn julian_date(unix_seconds: f64) -> f64 {
    unix_seconds / 86_400.0 + 2_440_587.5
}

/// Centuries since the beginning of the year 2000 in an even time, which sun and Moon keep. The Earth turns
/// ever more slowly, and our clocks follow it: they were 29 s behind in 1950, 64 s in 2000, and are 69 s behind
/// since 2017. In that time the Moon goes on by 38 seconds of arc, and the sun by 3.
#[inline(never)] // or it is in the program twice
pub(crate) fn even_centuries(unix_seconds: f64) -> f64 {
    let t = (julian_date(unix_seconds) - 2_451_545.0) / 36_525.0;
    t + (64.0 + 70.0 * t).min(69.0) / (36_525.0 * 86_400.0)
}

/// A wave in the longitude of the Earth: how much, in units of 1e-8 radians, where in its turn it is when the
/// year 2000 begins, and by how much it turns in a thousand years, in units of 0.0001 radians.
struct Wave {
    size: u16,
    phase: u16,
    rate: u32,
}

/// One with its numbers as they are printed.
const fn wave(size: u16, phase: f64, rate: f64) -> Wave {
    Wave { size, phase: (1.0e4 * phase + 0.5) as u16, rate: (1.0e4 * rate + 0.5) as u32 }
}

/// What the planets and the Moon do to the way of the Earth: all waves of 1.5 seconds of arc and more in the
/// theory VSOP87 (P. Bretagnon and G. Francou, 1988; Meeus, appendix III) that are over in less than 200 years.
/// The slower ones are in the mean longitude below. The first line is the smaller wave of the ellipse itself.
#[rustfmt::skip]
static WAVES: [Wave; 12] = [
    wave(34_894, 4.6261, 12_566.039_1),
    wave(3497, 2.7441, 5753.3849), wave(3136, 3.6277, 77713.7715), wave(2676, 4.4181, 7860.4194), wave(2343, 6.1352, 3930.2097),
    wave(1324, 0.7425, 11506.7698), wave(1273, 2.0371, 529.6910), wave(1199, 1.1096, 1577.3435), wave(990, 5.233, 5884.927),
    wave(857, 3.508, 398.149), wave(780, 1.179, 5223.694), wave(753, 2.533, 5507.553),
];

/// Apparent right ascension and declination of the Sun, radians.
pub fn sun_ra_dec(unix_seconds: f64) -> (f64, f64) {
    let t = even_centuries(unix_seconds);
    // The mean longitude as it is seen: 20 seconds of arc behind, because light takes its time. The six slow waves
    // are in it as what they come to in 2000, -0.00224 degrees, and what they gain in a century, -0.00152.
    let mean_lon = (280.458_53 + 36_000.768_31 * t).to_radians();
    let mean_anom = (357.529_11 + 35_999.050_29 * t).to_radians();
    let ellipse = (1.914_602 - 0.004_817 * t) * mean_anom.sin();
    let mut waves = 0.0;
    for wave in &WAVES {
        waves += wave.size as f64 * (1.0e-4 * (wave.phase as f64 + wave.rate as f64 * 0.1 * t)).cos();
    }
    let ecl_lon = mean_lon + ellipse.to_radians() + 1.0e-8 * waves;
    let obliquity = (23.439_291 - 0.013_004 * t).to_radians();
    let (sl, cl) = ecl_lon.sin_cos();
    let (so, co) = obliquity.sin_cos();
    let ra = (co * sl).atan2(cl);
    let dec = (so * sl).asin();
    (ra, dec)
}

/// Greenwich mean sidereal time, radians in [0, 2π).
pub fn gmst(unix_seconds: f64) -> f64 {
    let n = julian_date(unix_seconds) - 2_451_545.0;
    let hours = (18.697_374_558 + 24.065_709_824_419_08 * n).rem_euclid(24.0);
    hours * (core::f64::consts::PI / 12.0)
}

/// Unit vector from the Earth's centre towards the Sun, in ECEF.
pub fn sun_direction_ecef(unix_seconds: f64) -> DVec3 {
    let (ra, dec) = sun_ra_dec(unix_seconds);
    let lon = ra - gmst(unix_seconds);
    let ((sd, cd), (sl, cl)) = (dec.sin_cos(), lon.sin_cos());
    DVec3::new(cd * cl, cd * sl, sd)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Unix timestamps of well-documented 2024 events (UTC).
    const MARCH_EQUINOX_2024: f64 = 1_710_903_960.0; // 2024-03-20 03:06
    const JUNE_SOLSTICE_2024: f64 = 1_718_916_660.0; // 2024-06-20 20:51
    const DEC_SOLSTICE_2024: f64 = 1_734_772_860.0; // 2024-12-21 09:21

    fn subsolar_deg(t: f64) -> (f64, f64) {
        let s = sun_direction_ecef(t);
        (s.z.asin().to_degrees(), s.y.atan2(s.x).to_degrees())
    }

    #[test]
    fn julian_date_of_j2000() {
        // 2000-01-01T12:00:00Z
        assert_eq!(julian_date(946_728_000.0), 2_451_545.0);
    }

    #[test]
    fn declination_at_equinox_and_solstices() {
        assert!(subsolar_deg(MARCH_EQUINOX_2024).0.abs() < 0.02);
        assert!((subsolar_deg(JUNE_SOLSTICE_2024).0 - 23.44).abs() < 0.02);
        assert!((subsolar_deg(DEC_SOLSTICE_2024).0 + 23.44).abs() < 0.02);
    }

    #[test]
    fn subsolar_longitude_follows_the_clock_and_equation_of_time() {
        // 2024-03-20 12:00:00Z. The equation of time is about -7.4 min, so the
        // Sun has not yet reached the Greenwich meridian: it is ~1.9° east.
        let noon = 1_710_936_000.0;
        let (_, lon) = subsolar_deg(noon);
        assert!((lon - 1.86).abs() < 0.15, "subsolar longitude {lon}");
        // Six hours later it has moved ~90° west.
        let (_, lon6) = subsolar_deg(noon + 6.0 * 3600.0);
        assert!((lon - lon6 - 90.0).abs() < 0.1, "{lon} -> {lon6}");
    }

    #[test]
    fn direction_is_unit_length() {
        for k in 0..200 {
            let s = sun_direction_ecef(1.6e9 + k as f64 * 123_456.789);
            assert!((s.length() - 1.0).abs() < 1e-14);
        }
    }
}
