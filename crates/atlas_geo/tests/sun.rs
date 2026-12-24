//! The sun's place against a much more exact one.
//!
//! The reference is the "higher accuracy" method of Meeus, *Astronomical
//! Algorithms*, chapter 25: the Earth's heliocentric longitude from the
//! largest terms of the VSOP87 theory (Bretagnon and Francou 1988; the same
//! tables are printed in Meeus' appendix III and in Reda and Andreas, NREL
//! report TP-560-34302, table A4.2), then nutation and aberration. `sun.rs`
//! adds two sines and eleven of these terms to a mean longitude. The reference is
//! itself held to two published worked examples (to 0.0001°, and to 0.0003° in
//! declination, because it leaves out the sun's tiny ecliptic latitude), and to 24
//! places that the Jet Propulsion Laboratory computes from its ephemeris DE441, which
//! has nothing to do with any series (<https://ssd.jpl.nasa.gov/horizons/>, target 10).
#![forbid(unsafe_code)]

use atlas_geo::sun::{gmst, sun_direction_ecef, sun_ra_dec};
use atlas_math::DVec3;
use core::f64::consts::{PI, TAU};

/// (amplitude in 1e-8 rad, phase in rad, frequency in rad per 1000 years).
type Term = (f64, f64, f64);

/// Longitude of the Earth seen from the Sun: `L0 + L1 t + L2 t² + L3 t³`.
#[rustfmt::skip]
const L0: &[Term] = &[
    (175347046.0, 0.0, 0.0), (3341656.0, 4.6692568, 6283.0758500), (34894.0, 4.62610, 12566.15170),
    (3497.0, 2.7441, 5753.3849), (3418.0, 2.8289, 3.5231), (3136.0, 3.6277, 77713.7715), (2676.0, 4.4181, 7860.4194),
    (2343.0, 6.1352, 3930.2097), (1324.0, 0.7425, 11506.7698), (1273.0, 2.0371, 529.6910), (1199.0, 1.1096, 1577.3435),
    (990.0, 5.233, 5884.927), (902.0, 2.045, 26.298), (857.0, 3.508, 398.149), (780.0, 1.179, 5223.694),
    (753.0, 2.533, 5507.553), (505.0, 4.583, 18849.228), (492.0, 4.205, 775.523), (357.0, 2.920, 0.067),
    (317.0, 5.849, 11790.629), (284.0, 1.899, 796.298), (271.0, 0.315, 10977.079), (243.0, 0.345, 5486.778),
    (206.0, 4.806, 2544.314), (205.0, 1.869, 5573.143), (202.0, 2.458, 6069.777), (156.0, 0.833, 213.299),
    (132.0, 3.411, 2942.463), (126.0, 1.083, 20.775), (115.0, 0.645, 0.980), (103.0, 0.636, 4694.003),
    (102.0, 0.976, 15720.839), (102.0, 4.267, 7.114), (99.0, 6.21, 2146.17), (98.0, 0.68, 155.42),
    (86.0, 5.98, 161000.69), (85.0, 1.30, 6275.96), (85.0, 3.67, 71430.70), (80.0, 1.81, 17260.15),
    (79.0, 3.04, 12036.46), (75.0, 1.76, 5088.63), (74.0, 3.50, 3154.69), (74.0, 4.68, 801.82), (70.0, 0.83, 9437.76),
    (62.0, 3.98, 8827.39), (61.0, 1.82, 7084.90), (57.0, 2.78, 6286.60), (56.0, 4.39, 14143.50), (56.0, 3.47, 6279.55),
    (52.0, 0.19, 12139.55), (52.0, 1.33, 1748.02), (51.0, 0.28, 5856.48), (49.0, 0.49, 1194.45), (41.0, 5.37, 8429.24),
    (41.0, 2.40, 19651.05), (39.0, 6.17, 10447.39), (37.0, 6.04, 10213.29), (37.0, 2.57, 1059.38), (36.0, 1.71, 2352.87),
    (36.0, 1.78, 6812.77), (33.0, 0.59, 17789.85), (30.0, 0.44, 83996.85), (30.0, 2.74, 1349.87), (25.0, 3.16, 4690.48),
];
#[rustfmt::skip]
const L1: &[Term] = &[
    (628331966747.0, 0.0, 0.0), (206059.0, 2.678235, 6283.075850), (4303.0, 2.6351, 12566.1517), (425.0, 1.590, 3.523),
    (119.0, 5.796, 26.298), (109.0, 2.966, 1577.344), (93.0, 2.59, 18849.23), (72.0, 1.14, 529.69), (68.0, 1.87, 398.15),
    (67.0, 4.41, 5507.55), (59.0, 2.89, 5223.69), (56.0, 2.17, 155.42), (45.0, 0.40, 796.30), (36.0, 0.47, 775.52),
    (29.0, 2.65, 7.11),
];
const L2: &[Term] = &[(52919.0, 0.0, 0.0), (8720.0, 1.0721, 6283.0758), (309.0, 0.867, 12566.152)];
const L3: &[Term] = &[(289.0, 5.844, 6283.076), (35.0, 0.0, 0.0)];

/// Where the sun really is, all in degrees.
struct Sun {
    /// Heliocentric longitude of the Earth, before any correction.
    earth_longitude: f64,
    /// Apparent geocentric longitude of the sun.
    longitude: f64,
    ra: f64,
    dec: f64,
    /// Nutation: by how much the true equinox is ahead of the mean one, along the ecliptic. And how much the
    /// Earth's axis leans, with its nodding and without.
    sway: f64,
    tilt: f64,
    mean_tilt: f64,
}

/// The apparent sun at a Julian Ephemeris Date (terrestrial time).
fn reference(jde: f64) -> Sun {
    let days = jde - 2_451_545.0;
    let (century, millennium) = (days / 36_525.0, days / 365_250.0);
    let series = |terms: &[Term]| terms.iter().map(|&(a, b, c)| a * (b + c * millennium).cos()).sum::<f64>() * 1e-8;
    let earth = series(L0) + millennium * (series(L1) + millennium * (series(L2) + millennium * series(L3)));

    // Nutation in longitude and obliquity (chapter 22, good to 0.5" and
    // 0.1"), from the moon's node and the mean longitudes of sun and moon.
    let node = (125.04452 - 1934.136261 * century).to_radians();
    let sun = (280.4665 + 36000.7698 * century).to_radians();
    let moon = (218.3165 + 481267.8813 * century).to_radians();
    let nutation = -17.20 * node.sin() - 1.32 * (2.0 * sun).sin() - 0.23 * (2.0 * moon).sin() + 0.21 * (2.0 * node).sin();
    let nodding = 9.20 * node.cos() + 0.57 * (2.0 * sun).cos() + 0.10 * (2.0 * moon).cos() - 0.09 * (2.0 * node).cos();
    // The sun is seen where it was when the light left it, 20.4898" back at
    // the mean distance.
    let anomaly = (357.52911 + 35999.05029 * century).to_radians();
    let distance = 1.00014 - 0.01671 * anomaly.cos() - 0.00014 * (2.0 * anomaly).cos();
    // -0.09033": from the dynamical equinox of VSOP87 to that of the FK5.
    let longitude = earth.to_degrees() + 180.0 + (nutation - 0.09033 - 20.4898 / distance) / 3600.0;
    let mean_obliquity = 23.0 * 3600.0 + 26.0 * 60.0 + 21.448 - 46.8150 * century - 0.00059 * century.powi(2) + 0.001813 * century.powi(3);
    let (sin_e, cos_e) = ((mean_obliquity + nodding) / 3600.0).to_radians().sin_cos();
    let (sin_l, cos_l) = longitude.to_radians().sin_cos();
    Sun {
        earth_longitude: earth.to_degrees().rem_euclid(360.0),
        longitude: longitude.rem_euclid(360.0),
        ra: (cos_e * sin_l).atan2(cos_l).to_degrees().rem_euclid(360.0),
        dec: (sin_e * sin_l).asin().to_degrees(),
        sway: nutation / 3600.0,
        tilt: (mean_obliquity + nodding) / 3600.0,
        mean_tilt: mean_obliquity / 3600.0,
    }
}

/// Difference of two angles in degrees, in [-180, 180).
fn difference(a: f64, b: f64) -> f64 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

/// Terrestrial time minus universal time, seconds: 29 in 1950, 64 in 2000, 69
/// today. One value for the whole range is wrong by at most 35 s, in which the
/// sun moves 0.0004°.
const DELTA_T: f64 = 64.0;

/// Every 3.7 days from 1950 to 2050: all seasons and all times of the day.
fn a_century() -> impl Iterator<Item = f64> {
    const START: f64 = -631_152_000.0; // 1950-01-01T00:00:00Z
    const END: f64 = 2_524_608_000.0; // 2050-01-01T00:00:00Z
    (0..).map(|k| START + k as f64 * 3.7 * 86_400.0).take_while(|t| *t < END)
}

fn julian_date(unix_seconds: f64) -> f64 {
    // The Unix epoch, 1970-01-01T00:00:00Z, is JD 2440587.5.
    2_440_587.5 + unix_seconds / 86_400.0
}

#[test]
fn the_reference_reproduces_published_examples() {
    let check = |what: &str, computed: f64, published: f64, limit: f64| {
        let off = difference(computed, published);
        assert!(off.abs() < limit, "{what}: {computed:.6}°, published {published:.6}°");
    };
    // Meeus, example 25.b: 1992 October 13, 0h TD. The apparent place is the
    // one he gives for the complete VSOP87 theory: 199°54'21.818",
    // 13h13m30.749s, -7°47'01.74".
    let s = reference(2_448_908.5);
    check("1992, Earth's longitude", s.earth_longitude, 19.907_372, 2e-6);
    check("1992, sun's longitude", s.longitude, 199.906_061, 1e-4);
    check("1992, right ascension", s.ra, 198.378_121, 1e-4);
    check("1992, declination", s.dec, -7.783_817, 3e-4);
    // NREL/TP-560-34302, table A5.1: 2003 October 17, 19:30:30 UT, with 67 s
    // between universal and terrestrial time.
    let s = reference(2_452_930.312_847 + 67.0 / 86_400.0);
    check("2003, Earth's longitude", s.earth_longitude, 24.018_262, 2e-6);
    check("2003, sun's longitude", s.longitude, 204.008_552, 1e-4);
    check("2003, right ascension", s.ra, 202.227_41, 1e-4);
    check("2003, declination", s.dec, -9.314_34, 3e-4);
}

#[test]
fn sun_is_within_its_documented_error_for_a_century() {
    // docs/parts/geo.md: measured 0.0138° in right ascension and 0.0054° in
    // declination at worst.
    const RA_LIMIT: f64 = 0.015;
    const DEC_LIMIT: f64 = 0.006;
    let (mut n, mut worst_ra, mut worst_dec, mut squares) = (0, (0.0f64, 0.0), (0.0f64, 0.0), 0.0);
    for t in a_century() {
        let truth = reference(julian_date(t) + DELTA_T / 86_400.0);
        let (ra, dec) = sun_ra_dec(t);
        let (ra, dec) = (difference(ra.to_degrees(), truth.ra).abs(), difference(dec.to_degrees(), truth.dec).abs());
        let year = 2000.0 + (julian_date(t) - 2_451_545.0) / 365.25;
        if ra > worst_ra.0 {
            worst_ra = (ra, year);
        }
        if dec > worst_dec.0 {
            worst_dec = (dec, year);
        }
        squares += (ra * truth.dec.to_radians().cos()).powi(2) + dec * dec;
        n += 1;
    }
    println!(
        "sun, {n} dates: right ascension off by at most {:.4}° ({:.1}), declination by {:.4}° ({:.1}); rms on the sky {:.4}°",
        worst_ra.0,
        worst_ra.1,
        worst_dec.0,
        worst_dec.1,
        (squares / n as f64).sqrt()
    );
    assert!(n > 9_000, "only {n} dates");
    assert!(
        worst_ra.0 < RA_LIMIT && worst_dec.0 < DEC_LIMIT,
        "the sun is {:.4}° off in right ascension ({:.1}, limit {RA_LIMIT}°) and {:.4}° in declination ({:.1}, limit {DEC_LIMIT}°)",
        worst_ra.0,
        worst_ra.1,
        worst_dec.0,
        worst_dec.1
    );
}

#[test]
fn sidereal_time_matches_published_examples_and_the_1982_definition() {
    let seconds = |t: f64| gmst(t) / TAU * 86_400.0;
    let hms = |h: f64, m: f64, s: f64| h * 3600.0 + m * 60.0 + s;
    // Meeus, examples 12.a and 12.b (the first from the Astronomical Almanac
    // for 1987): 1987 April 10, 0h UT and 19:21:00 UT.
    const APRIL_10: f64 = 545_011_200.0;
    assert_eq!(julian_date(APRIL_10), 2_446_895.5);
    for (t, published) in [(APRIL_10, hms(13.0, 10.0, 46.3668)), (APRIL_10 + hms(19.0, 21.0, 0.0), hms(8.0, 34.0, 57.0896))] {
        let off = seconds(t) - published;
        assert!(off.abs() < 0.005, "sidereal time {:.4} s, published {published:.4} s: {off:+.4} s off", seconds(t));
    }
    // The IAU definition of 1982 (Aoki et al.), which has a quadratic term
    // that `gmst` leaves out: 0.023 s at the ends of the century.
    let mut worst = 0.0f64;
    for t in a_century() {
        let midnight = (t / 86_400.0).floor() * 86_400.0;
        let c = (julian_date(midnight) - 2_451_545.0) / 36_525.0;
        let at_midnight = 24_110.548_41 + 8_640_184.812_866 * c + 0.093104 * c * c - 6.2e-6 * c * c * c;
        let truth = at_midnight + 1.002_737_909_35 * (t - midnight);
        worst = worst.max(((seconds(t) - truth + 43_200.0).rem_euclid(86_400.0) - 43_200.0).abs());
    }
    println!("sidereal time: off by at most {worst:.4} s");
    assert!(worst < 0.03, "sidereal time is {worst:.4} s off the definition of 1982 (limit 0.03 s)");
}

#[test]
fn sun_stands_over_the_right_place_for_a_century() {
    // The direction the engine lights the globe with, against the reference:
    // right ascension minus sidereal time is the longitude, east positive.
    let (mut worst, mut n) = (0.0f64, 0);
    for t in a_century() {
        let truth = reference(julian_date(t) + DELTA_T / 86_400.0);
        // Published examples and definition above.
        let days = julian_date(t) - 2_451_545.0;
        let c = days / 36_525.0;
        let greenwich = 280.460_618_37 + 360.985_647_366_29 * days + 0.000_387_933 * c * c;
        let (lon, lat) = ((truth.ra - greenwich).rem_euclid(360.0) * PI / 180.0, truth.dec.to_radians());
        let over = DVec3::new(lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin());
        worst = worst.max(sun_direction_ecef(t).cross(over).length().asin().to_degrees());
        assert!(sun_direction_ecef(t).dot(over) > 0.0, "the sun is on the other side of the Earth");
        n += 1;
    }
    println!("sun over the ground, {n} dates: off by at most {worst:.4}°");
    assert!(worst < 0.015, "the sun stands {worst:.4}° from where it should (limit 0.015°)");
}

/// Days since the beginning of 1950, right ascension and declination of the sun as it is seen from the centre of
/// the Earth, in degrees (apparent, from the true equator and equinox of the date).
#[rustfmt::skip]
const PUBLISHED: [(f64, f64, f64); 24] = [
    (0.0, 280.884_734, -23.070_740), (1_537.3, 357.391_352, -1.130_918), (3_074.6, 70.004_089, 22.169_778),
    (4_611.9, 146.779_252, 13.363_811), (6_149.2, 216.917_843, -14.600_854), (7_686.5, 298.758_029, -20.815_965),
    (9_223.8, 12.334_994, 5.292_195), (10_761.1, 86.985_953, 23.410_321), (12_298.4, 161.835_758, 7.698_325),
    (13_835.7, 233.475_995, -19.212_132), (15_373.0, 315.868_122, -16.799_505), (16_910.3, 27.445_971, 11.299_548),
    (18_447.6, 104.016_953, 22.812_517), (19_984.9, 176.601_593, 1.472_252), (21_522.2, 250.937_968, -22.283_274),
    (23_059.5, 332.087_767, -11.470_795), (24_596.8, 43.006_823, 16.470_606), (26_134.1, 120.686_053, 20.446_014),
    (27_671.4, 191.412_873, -4.903_239), (29_208.7, 269.009_111, -23.431_899), (30_746.0, 347.558_031, -5.334_789),
    (32_283.3, 59.191_601, 20.418_893), (33_820.6, 136.737_087, 16.546_113), (35_357.9, 206.628_081, -10.994_029),
];

/// Seconds that clocks were behind an even time (terrestrial minus universal time), as observed
/// (<https://maia.usno.navy.mil/ser7/historic_deltat.data> and
/// <https://eclipse.gsfc.nasa.gov/SEhelp/deltaT.html>). Since 2017 it is 69.2 s as long as nobody
/// adds a leap second, and the published places take that for granted as well.
#[rustfmt::skip]
const CLOCKS: [(f64, f64); 11] = [
    (1950.0, 29.15), (1955.0, 31.07), (1960.0, 33.15), (1965.0, 35.74), (1970.0, 40.18), (1980.0, 50.54), (1990.0, 56.86),
    (2000.0, 63.83), (2010.0, 66.07), (2017.0, 69.18), (2051.0, 69.18),
];

fn behind(jd: f64) -> f64 {
    let year = 2000.0 + (jd - 2_451_545.0) / 365.25;
    let n = CLOCKS.iter().rposition(|(from, _)| *from <= year).unwrap_or(0).min(CLOCKS.len() - 2);
    let ((from, a), (to, b)) = (CLOCKS[n], CLOCKS[n + 1]);
    a + (b - a) * (year - from) / (to - from)
}

/// Longitude and latitude in the plane of the Earth's orbit, in degrees, for an axis that leans so much.
fn from_the_ecliptic(ra: f64, dec: f64, tilt: f64) -> (f64, f64) {
    let ((sin_a, cos_a), (sin_d, cos_d), (sin_e, cos_e)) = (ra.sin_cos(), dec.sin_cos(), tilt.to_radians().sin_cos());
    let longitude = (cos_d * sin_a * cos_e + sin_d * sin_e).atan2(cos_d * cos_a);
    (longitude.to_degrees(), (sin_d * cos_e - cos_d * sin_a * sin_e).asin().to_degrees())
}

#[test]
fn the_reference_stands_where_the_sun_is_published_to_stand() {
    let mut worst = 0.0f64;
    for (days, ra, dec) in PUBLISHED {
        let jd = 2_433_282.5 + days;
        let s = reference(jd + behind(jd) / 86_400.0);
        let off = 3600.0 * (difference(s.ra, ra) * dec.to_radians().cos()).hypot(s.dec - dec);
        println!("{days} days after 1950: {off:.2}\"");
        worst = worst.max(off);
    }
    // The book promises 1", and leaves out the sun's latitude, which is up to 1.2".
    assert!(worst < 0.7, "{worst:.2}\" from DE441");
}

/// Eclipses are where sun and Moon stand to each other, so here the sun has to be better than anybody sees of it
/// alone: along its way among the stars, from the mean equinox, by which the engine's sidereal time goes.
/// docs/parts/geo.md: measured 4.5" at worst, 1.5" in the root mean square, and against DE441 2.9".
#[test]
fn sun_keeps_to_its_way_within_five_seconds_of_arc() {
    let (mut worst, mut squares, mut n) = ((0.0f64, 0.0), 0.0, 0);
    let mut look = |jd: f64, longitude: f64, latitude: f64| {
        let (ra, dec) = sun_ra_dec((jd - 2_440_587.5) * 86_400.0);
        let (along, across) = from_the_ecliptic(ra, dec, reference(jd).mean_tilt);
        let off = 3600.0 * difference(along, longitude);
        assert!((across - latitude).abs() * 3600.0 < 1.3, "{jd}: {:.2}\" beside its way", 3600.0 * (across - latitude));
        worst = if off.abs() > worst.0 { (off.abs(), jd) } else { worst };
        (squares, n) = (squares + off * off, n + 1);
        off
    };
    for (days, ra, dec) in PUBLISHED {
        let jd = 2_433_282.5 + days;
        let there = reference(jd + behind(jd) / 86_400.0);
        let (longitude, latitude) = from_the_ecliptic(ra.to_radians(), dec.to_radians(), there.tilt);
        let off = look(jd, longitude - there.sway, latitude);
        println!("{days} days after 1950: {off:+.2}\"");
        assert!(off.abs() < 5.0, "{days} days after 1950: {off:.2}\"");
    }
    for t in a_century() {
        let jd = julian_date(t);
        let there = reference(jd + behind(jd) / 86_400.0);
        look(jd, there.longitude - there.sway, 0.0);
    }
    let usual = (squares / f64::from(n)).sqrt();
    println!("sun, {n} dates: {:.2}\" at most ({:.1}), {usual:.2}\" rms", worst.0, 2000.0 + (worst.1 - 2_451_545.0) / 365.25);
    assert!(n > 9_000 && worst.0 < 5.0 && usual < 1.6, "{:.2}\" at most, {usual:.2}\" rms", worst.0);
}
