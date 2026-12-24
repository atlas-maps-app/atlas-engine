//! Where the Moon is: the largest terms of the series in Meeus, *Astronomical Algorithms*
//! (second edition), chapter 47, which come from the theory ELP-2000/82 of M. Chapront-Touzé and
//! J. Chapront. Between 1950 and 2050 the place is within 23 seconds of arc of the true one, an
//! eightieth of the Moon's width, and 8 in the root mean square (measured by `tests/moon.rs`).
//!
//! It is a place, not a direction. The Moon is only 60 radii of the Earth away: seen from two
//! sides of the Earth it stands almost two degrees apart, more than three times its own width.

use crate::sun::{gmst, julian_date};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// Mean radius of the Moon, metres.
pub const MOON_RADIUS: f64 = 1_737_400.0;

/// One term: how many times each of four angles goes into it, and what the sine of their sum adds
/// to an angle, in units of 0.0002 degrees, and their cosine to the distance, in kilometres.
struct Term {
    times: [i8; 4],
    sine: i16,
    cosine: i16,
}

/// A term with its numbers as they are printed: millionths of a degree, and metres. That they are
/// rounded to what fits into 16 bits moves the Moon by 1.3 seconds of arc (root mean square).
const fn term(times: [i8; 4], sine: i32, cosine: i32) -> Term {
    Term { times, sine: in_units_of(200, sine), cosine: in_units_of(1000, cosine) }
}

const fn in_units_of(unit: i32, n: i32) -> i16 {
    ((n + if n < 0 { -unit / 2 } else { unit / 2 }) / unit) as i16
}

// How many times: the Moon's mean elongation from the sun, the sun's mean anomaly, the Moon's
// mean anomaly, and the Moon's mean distance from its node. Of the tables in the book these are
// all terms of 0.0005 degrees and more, or 5 km.

/// How many of them are for the longitude. The rest is for the latitude, all for the distance.
const EAST: usize = 50;
#[rustfmt::skip]
static TERMS: [Term; EAST + 34] = [
    term([0, 0, 1, 0], 6_288_774, -20_905_355), term([2, 0, -1, 0], 1_274_027, -3_699_111), term([2, 0, 0, 0], 658_314, -2_955_968),
    term([0, 0, 2, 0], 213_618, -569_925), term([0, 1, 0, 0], -185_116, 48_888), term([0, 0, 0, 2], -114_332, 0),
    term([2, 0, -2, 0], 58_793, 246_158), term([2, -1, -1, 0], 57_066, -152_138), term([2, 0, 1, 0], 53_322, -170_733),
    term([2, -1, 0, 0], 45_758, -204_586), term([0, 1, -1, 0], -40_923, -129_620), term([1, 0, 0, 0], -34_720, 108_743),
    term([0, 1, 1, 0], -30_383, 104_755), term([2, 0, 0, -2], 15_327, 10_321), term([0, 0, 1, 2], -12_528, 0),
    term([0, 0, 1, -2], 10_980, 79_661), term([4, 0, -1, 0], 10_675, -34_782), term([0, 0, 3, 0], 10_034, -23_210),
    term([4, 0, -2, 0], 8_548, -21_636), term([2, 1, -1, 0], -7_888, 24_208), term([2, 1, 0, 0], -6_766, 30_824),
    term([1, 0, -1, 0], -5_163, -8_379), term([1, 1, 0, 0], 4_987, -16_675), term([2, -1, 1, 0], 4_036, -12_831),
    term([2, 0, 2, 0], 3_994, -10_445), term([4, 0, 0, 0], 3_861, -11_650), term([2, 0, -3, 0], 3_665, 14_403),
    term([0, 1, -2, 0], -2_689, -7_003), term([2, 0, -1, 2], -2_602, 0), term([2, -1, -2, 0], 2_390, 10_056),
    term([1, 0, 1, 0], -2_348, 6_322), term([2, -2, 0, 0], 2_236, -9_884), term([0, 1, 2, 0], -2_120, 5_751),
    term([0, 2, 0, 0], -2_069, 0), term([2, -2, -1, 0], 2_048, 0), term([2, 0, 1, -2], -1_773, 0), term([2, 0, 0, 2], -1_595, 0),
    term([4, -1, -1, 0], 1_215, 0), term([0, 0, 2, 2], -1_110, 0), term([3, 0, -1, 0], -892, 0), term([2, 1, 1, 0], -810, 0),
    term([4, -1, -2, 0], 759, 0), term([0, 2, -1, 0], -713, 0), term([2, 2, -1, 0], -700, 0), term([2, 1, -2, 0], 691, 0),
    term([2, -1, 0, -2], 596, 0), term([4, 0, 1, 0], 549, 0), term([0, 0, 4, 0], 537, 0), term([4, -1, 0, 0], 520, 0),
    term([2, 0, -1, -2], 0, 8_752),
    // Latitude.
    term([0, 0, 0, 1], 5_128_122, 0), term([0, 0, 1, 1], 280_602, 0), term([0, 0, 1, -1], 277_693, 0),
    term([2, 0, 0, -1], 173_237, 0), term([2, 0, -1, 1], 55_413, 0), term([2, 0, -1, -1], 46_271, 0), term([2, 0, 0, 1], 32_573, 0),
    term([0, 0, 2, 1], 17_198, 0), term([2, 0, 1, -1], 9_266, 0), term([0, 0, 2, -1], 8_822, 0), term([2, -1, 0, -1], 8_216, 0),
    term([2, 0, -2, -1], 4_324, 0), term([2, 0, 1, 1], 4_200, 0), term([2, 1, 0, -1], -3_359, 0), term([2, -1, -1, 1], 2_463, 0),
    term([2, -1, 0, 1], 2_211, 0), term([2, -1, -1, -1], 2_065, 0), term([0, 1, -1, -1], -1_870, 0), term([4, 0, -1, -1], 1_828, 0),
    term([0, 1, 0, 1], -1_794, 0), term([0, 0, 0, 3], -1_749, 0), term([0, 1, -1, 1], -1_565, 0), term([1, 0, 0, 1], -1_491, 0),
    term([0, 1, 1, 1], -1_475, 0), term([0, 1, 1, -1], -1_410, 0), term([0, 1, 0, -1], -1_344, 0), term([1, 0, 0, -1], -1_335, 0),
    term([0, 0, 3, 1], 1_107, 0), term([4, 0, 0, -1], 1_021, 0), term([4, 0, -1, 1], 833, 0), term([0, 0, 1, -3], 777, 0),
    term([4, 0, -2, 1], 671, 0), term([2, 0, 0, -3], 607, 0), term([2, 0, 2, -1], 596, 0),
];

/// Angles that grow evenly, in degrees: how large they were at the beginning of the year 2000, and
/// by how much they grow in a century. The four that go into the terms; the Moon's mean longitude;
/// one for what Venus does; and how much the Earth's axis leans.
static MEAN: [[f64; 2]; 7] = [
    [297.850_192_1, 445_267.111_403_4],
    [357.529_109_2, 35_999.050_290_9],
    [134.963_396_4, 477_198.867_505_5],
    [93.272_095, 483_202.017_523_3],
    [218.316_447_7, 481_267.881_234_2],
    [119.75, 131.849],
    [23.439_291, -0.013_004],
];

/// The centre of the Moon in ECEF, metres.
pub fn moon_ecef(unix_seconds: f64) -> DVec3 {
    // Centuries since the year 2000.
    let t = (julian_date(unix_seconds) - 2_451_545.0) / 36_525.0;
    // The Moon keeps an even time. The Earth turns ever more slowly, and our clocks follow it: they
    // were 29 s behind in 1950, 64 s in 2000, and are 69 s behind since 2017. In that time the Moon
    // goes on by 38 seconds of arc.
    let t = t + (64.0 + 70.0 * t).min(69.0) / (36_525.0 * 86_400.0);

    let angles = MEAN.map(|[in_2000, in_a_century]| (in_2000 + in_a_century * t).to_radians());
    let [.., from_node, longitude, venus, tilt] = angles;
    // What Venus adds to longitude and latitude, and that the Earth is not a ball. Then the terms.
    let mut aside = [19.79 * venus.sin() + 9.81 * (longitude - from_node).sin(), -11.175 * longitude.sin()];
    let mut farther = 0.0;
    for (n, term) in TERMS.iter().enumerate() {
        let angle: f64 = term.times.iter().zip(&angles).map(|(times, angle)| *times as f64 * angle).sum();
        let (sin, cos) = angle.sin_cos();
        aside[(n >= EAST) as usize] += term.sine as f64 * sin;
        farther += term.cosine as f64 * cos;
    }
    let [east, north] = aside.map(|units| (0.0002 * units).to_radians());

    // Seen from the plane of the Earth's orbit, then from that of its equator, which turns.
    let (sin_lon, cos_lon) = (longitude + east).sin_cos();
    let (sin_lat, cos_lat) = north.sin_cos();
    let (sin_tilt, cos_tilt) = tilt.sin_cos();
    let (sin_turn, cos_turn) = gmst(unix_seconds).sin_cos();
    let (x, y) = (cos_lat * cos_lon, cos_lat * sin_lon * cos_tilt - sin_lat * sin_tilt);
    let z = cos_lat * sin_lon * sin_tilt + sin_lat * cos_tilt;
    DVec3::new(x * cos_turn + y * sin_turn, y * cos_turn - x * sin_turn, z) * ((385_000.56 + farther) * 1000.0)
}
