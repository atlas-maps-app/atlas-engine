//! Low-precision solar ephemeris (Astronomical Almanac "low precision
//! formulas for the Sun"). Between 1950 and 2050 it is within 0.014° of the
//! true place, 0.005° in the root mean square (measured by `tests/sun.rs`):
//! the terminator is at most 1.6 km off. A higher-order series can replace it
//! behind the same function without touching callers.

use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// Julian Date for a Unix timestamp (seconds since 1970-01-01T00:00:00Z).
#[inline]
pub fn julian_date(unix_seconds: f64) -> f64 {
    unix_seconds / 86_400.0 + 2_440_587.5
}

/// Apparent right ascension and declination of the Sun, radians.
pub fn sun_ra_dec(unix_seconds: f64) -> (f64, f64) {
    let n = julian_date(unix_seconds) - 2_451_545.0;
    let mean_lon = (280.460 + 0.985_647_4 * n).to_radians();
    let mean_anom = (357.528 + 0.985_600_3 * n).to_radians();
    let ecl_lon = mean_lon + (1.915f64).to_radians() * mean_anom.sin() + (0.020f64).to_radians() * (2.0 * mean_anom).sin();
    let obliquity = (23.439 - 0.000_000_4 * n).to_radians();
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
