//! Where the planets are in the sky, and how bright: from the approximate elements of their orbits
//! that the Jet Propulsion Laboratory gives for 1800 to 2050
//! (<https://ssd.jpl.nasa.gov/planets/approx_pos.html>, table 1), and the magnitudes of A. Mallama
//! and J. Hilton (2018).

use crate::sun::{gmst, julian_date};
use atlas_math::DVec3;

/// A point of light in the sky: what is so far away that it has no size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Unit vector from the Earth to it, ECEF.
    pub direction: DVec3,
    /// How much light comes from there, as a part of what comes from the sun.
    pub light: f64,
    /// How much of red, green and blue (linear BT.709) there is in it, in hundredths of what there is
    /// in as much sunlight.
    pub color: [u8; 3],
}

struct Planet {
    /// Half the longer axis of its orbit (astronomical units), its eccentricity, its tilt; mean
    /// longitude of the planet, longitude of the place nearest to the sun, and of the ascending
    /// node (degrees). At the beginning of the year 2000, and by how much they grow in a century.
    orbit: [[f32; 6]; 2],
    /// Its magnitude at one unit from the sun and from the Earth: so much for each power of the
    /// angle between the two, seen from there (degrees).
    magnitude: [f32; 7],
    color: [u8; 3],
}

// (The numbers are as they were published. What an `f32` cannot hold of them moves Mercury by 8
// seconds of arc in a century, the Earth by 5 and the others by less than 4.)
#[rustfmt::skip]
#[allow(clippy::excessive_precision)]
static PLANETS: [Planet; 5] = [
    // Mercury
    Planet {
        orbit: [[0.387_099_27, 0.205_635_93, 7.004_979_02, 252.250_323_50, 77.457_796_28, 48.330_765_93],
                [0.000_000_37, 0.000_019_06, -0.005_947_49, 149_472.674_111_75, 0.160_476_89, -0.125_340_81]],
        magnitude: [-0.613, 6.328e-2, -1.6336e-3, 3.3644e-5, -3.4265e-7, 1.6893e-9, -3.0334e-12],
        color: [117, 98, 72],
    },
    // Venus
    Planet {
        orbit: [[0.723_335_66, 0.006_776_72, 3.394_676_05, 181.979_099_50, 131.602_467_18, 76.679_842_55],
                [0.000_003_90, -0.000_041_07, -0.000_788_90, 58_517.815_387_29, 0.002_683_29, -0.277_694_18]],
        magnitude: [-4.384, -1.044e-3, 3.687e-4, -2.814e-6, 8.938e-9, 0.0, 0.0],
        color: [108, 99, 85],
    },
    // Mars
    Planet {
        orbit: [[1.523_710_34, 0.093_394_10, 1.849_691_42, -4.553_432_05, -23.943_629_59, 49.559_538_91],
                [0.000_018_47, 0.000_078_82, -0.008_131_31, 19_140.302_684_99, 0.444_410_88, -0.292_573_43]],
        magnitude: [-1.601, 2.267e-2, -1.302e-4, 0.0, 0.0, 0.0, 0.0],
        color: [146, 92, 42],
    },
    // Jupiter
    Planet {
        orbit: [[5.202_887_00, 0.048_386_24, 1.304_396_95, 34.396_440_51, 14.728_479_83, 100.473_909_09],
                [-0.000_116_07, -0.000_132_53, -0.001_837_14, 3_034.746_127_75, 0.212_526_68, 0.204_691_06]],
        magnitude: [-9.395, -3.7e-4, 6.16e-4, 0.0, 0.0, 0.0, 0.0],
        color: [112, 99, 80],
    },
    // Saturn
    Planet {
        orbit: [[9.536_675_94, 0.053_861_79, 2.485_991_87, 49.954_244_23, 92.598_878_31, 113.662_424_48],
                [-0.001_250_60, -0.000_509_91, 0.001_936_09, 1_222.493_622_01, -0.418_972_16, -0.288_677_94]],
        magnitude: [-8.914, 2.6e-2, 0.0, 0.0, 0.0, 0.0, 0.0],
        color: [124, 96, 63],
    },
];
/// The Earth's, or rather that of the point around which it and the Moon go.
#[rustfmt::skip]
#[allow(clippy::excessive_precision)]
static EARTH: [[f32; 6]; 2] = [
    [1.000_002_61, 0.016_711_23, -0.000_015_31, 100.464_571_66, 102.937_681_93, 0.0],
    [0.000_005_62, -0.000_043_92, -0.012_946_68, 35_999.372_449_81, 0.323_273_64, 0.0],
];
/// The magnitude of the sun.
const SUN: f64 = -26.74;
/// The north pole of Saturn and of its rings, in the frame of the orbits.
const RINGS: DVec3 = DVec3::new(0.085_479, 0.462_442, 0.882_520);

/// Turns the first of these axes towards the second by an angle.
fn turned(mut v: [f64; 3], from: usize, to: usize, angle: f64) -> [f64; 3] {
    let (sin, cos) = angle.sin_cos();
    (v[from], v[to]) = (v[from] * cos - v[to] * sin, v[from] * sin + v[to] * cos);
    v
}

/// Seen from the sun, in the plane of the Earth's orbit of the year 2000.
fn on_its_orbit(orbit: &[[f32; 6]; 2], t: f64) -> DVec3 {
    let [size, e, tilt, longitude, nearest, node] = core::array::from_fn(|n| orbit[0][n] as f64 + orbit[1][n] as f64 * t);
    let [tilt, longitude, nearest, node] = [tilt, longitude, nearest, node].map(f64::to_radians);
    // Kepler's equation, by Newton's method.
    let mean = longitude - nearest;
    let mut angle = mean;
    for _ in 0..4 {
        let (sin, cos) = angle.sin_cos();
        angle -= (angle - e * sin - mean) / (1.0 - e * cos);
    }
    let (sin, cos) = angle.sin_cos();
    let v = turned([cos - e, (1.0 - e * e).sqrt() * sin, 0.0], 0, 1, nearest - node);
    let [x, y, z] = turned(turned(v, 1, 2, tilt), 0, 1, node);
    DVec3::new(x, y, z) * size
}

/// A direction among the stars, by the Earth's equator of the year 2000, in ECEF. Between 1950 and
/// 2050 the turning of the Earth's axis among the stars is in it, but not its nodding.
pub fn among_the_stars_to_ecef(direction: [f64; 3], unix_seconds: f64) -> DVec3 {
    let t = (julian_date(unix_seconds) - 2_451_545.0) / 36_525.0;
    let slowly = |seconds: f64| (seconds * t / 3600.0).to_radians();
    let v = turned(direction, 0, 1, slowly(2306.2181));
    let v = turned(v, 0, 2, slowly(2004.3109));
    let [x, y, z] = turned(v, 0, 1, slowly(2306.2181) - gmst(unix_seconds));
    DVec3::new(x, y, z)
}

/// Mercury, Venus, Mars, Jupiter and Saturn.
pub fn planets(unix_seconds: f64) -> [Light; 5] {
    // Centuries since the year 2000. (Orbits are not known for longer than that.)
    let t = ((julian_date(unix_seconds) - 2_451_545.0) / 36_525.0).clamp(-10.0, 10.0);
    core::array::from_fn(|n| {
        let planet = &PLANETS[n];
        // Its light has been on its way for 499 seconds for each unit. It comes from where the planet
        // was then, and as if the Earth were where it was then: what the Earth has moved since turns
        // the light by as much the other way. (And clocks are behind an even time, by 29 seconds in
        // 1950 and 69 now.)
        let (mut from_sun, mut from_earth, mut away) = (DVec3::ZERO, DVec3::ZERO, 0.0);
        for _ in 0..2 {
            let then = t + (66.0 - 499.004_784 * away) / (36_525.0 * 86_400.0);
            from_sun = on_its_orbit(&planet.orbit, then);
            from_earth = from_sun - on_its_orbit(&EARTH, then);
            away = from_earth.length();
        }
        let far = from_sun.length() * away;
        let angle = (from_sun.dot(from_earth) / far).clamp(-1.0, 1.0).acos().to_degrees();
        let mut magnitude = planet.magnitude.iter().rev().fold(0.0, |sum, factor| sum * angle + *factor as f64);
        if n == 4 {
            // How far the rings are open, for us and for the light that falls on them. When Earth and sun
            // are on different sides of them there is nothing to see of them.
            let open = (from_earth.dot(RINGS) * from_sun.dot(RINGS) / far).max(0.0).sqrt();
            magnitude -= open * (1.825 + 0.378 * (-2.25 * angle).exp());
        }
        let DVec3 { x, y, z } = from_earth * (1.0 / away);
        let by_the_equator = turned([x, y, z], 1, 2, 23.439_28f64.to_radians());
        Light {
            direction: among_the_stars_to_ecef(by_the_equator, unix_seconds),
            light: (-0.4 * core::f64::consts::LN_10 * (magnitude - SUN)).exp() / (far * far),
            color: planet.color,
        }
    })
}
