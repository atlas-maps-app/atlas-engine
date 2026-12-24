//! Where the planets are, how bright and of which colour, against what is published.
//!
//! The places and magnitudes are those that the Jet Propulsion Laboratory computes from its
//! ephemeris DE441, which has nothing to do with orbits that stay as they are:
//! <https://ssd.jpl.nasa.gov/horizons/>, targets 199, 299, 499, 599 and 699. Read on 2026-12-23.
#![forbid(unsafe_code)]

use atlas_geo::planets::{Light, planets};
use atlas_geo::sun::sun_direction_ecef;
use atlas_math::DVec3;

const NAMES: [&str; 5] = ["Mercury", "Venus", "Mars", "Jupiter", "Saturn"];
/// 1950 January 10, 0h, in days since the beginning of 1970, and from one row to the next.
const FIRST: f64 = -7296.0;
const STEP: f64 = 1013.0;

/// Right ascension and declination, seen from the centre of the Earth, in degrees (apparent, from
/// the true equator and equinox of the date), and the magnitude.
#[rustfmt::skip]
const PUBLISHED: [[[f64; 3]; 37]; 5] = [
    // Mercury
    [
        [306.0232, -18.2709, 0.708], [218.5768, -16.3995, -0.394], [118.6604, 21.9176, -1.548], [21.1456, 5.9177, 0.944],
        [339.8861, -5.9745, 0.668], [248.2081, -23.5707, -0.661], [151.8721, 13.3458, -1.450], [62.2327, 16.8084, 2.373],
        [12.9600, 8.7607, 0.571], [279.8911, -25.0509, -1.083], [181.7385, 1.2864, -1.215], [109.0243, 17.3293, 5.099],
        [48.8333, 21.0069, 0.389], [311.3507, -20.1804, -1.379], [210.5860, -10.6205, -0.904], [151.8984, 6.4512, 4.089],
        [87.9856, 25.5651, 0.216], [341.0052, -10.2348, -1.199], [240.8630, -19.4114, -0.574], [188.6599, -7.9859, 2.182],
        [125.1611, 20.7748, 0.085], [9.7418, 2.2990, -1.182], [273.3239, -22.6932, -0.254], [224.2532, -19.6062, 1.210],
        [156.8231, 10.0424, -0.037], [39.9666, 14.3772, -1.270], [306.4649, -19.2897, 0.044], [261.6204, -24.3842, 0.722],
        [184.7104, -2.4886, -0.179], [73.6998, 22.3624, -1.399], [339.0947, -9.9432, 0.344], [298.8162, -20.3473, 0.511],
        [211.9446, -13.9896, -0.355], [109.7387, 22.9556, -1.490], [12.9865, 3.0224, 0.807], [333.0765, -9.1087, 0.466],
        [240.9508, -22.2523, -0.596],
    ],
    // Venus
    [
        [320.3444, -12.7572, -4.837], [233.5698, -19.9833, -3.912], [117.8185, 21.6266, -3.901], [2.0512, -0.5905, -4.190],
        [8.4052, 6.0539, -4.657], [260.9379, -24.1150, -3.892], [142.8729, 15.6568, -3.898], [32.0940, 10.2644, -4.481],
        [40.1317, 17.6790, -4.275], [288.6954, -23.4345, -3.901], [166.7966, 7.0497, -3.920], [76.3727, 17.8279, -4.713],
        [69.3231, 23.9008, -4.043], [315.1000, -18.3109, -3.906], [190.7223, -2.7429, -3.996], [151.4065, 3.4956, -4.033],
        [97.8454, 24.9283, -3.927], [339.5060, -10.1087, -3.896], [216.6575, -12.0491, -4.164], [214.9503, -19.5141, -4.763],
        [124.7752, 21.2283, -3.886], [2.5985, -0.5098, -3.874], [247.6231, -18.4679, -4.459], [257.2176, -26.3429, -4.430],
        [149.4943, 13.9909, -3.890], [25.7246, 8.9051, -3.866], [289.1148, -16.9122, -4.831], [291.1752, -24.4767, -4.151],
        [172.5474, 4.7260, -3.909], [50.3168, 16.6072, -3.902], [354.6501, 6.5264, -4.130], [319.8369, -17.5455, -3.990],
        [195.1784, -5.0923, -3.919], [77.3282, 20.9608, -4.014], [72.0192, 27.5992, -4.760], [344.8606, -7.9847, -3.918],
        [218.8236, -13.9869, -3.921],
    ],
    // Mars
    [
        [185.9152, 0.3577, 0.406], [275.3857, -25.2161, 0.503], [134.0502, 18.5059, 1.715], [339.6188, -10.4017, 0.627],
        [90.3134, 26.8143, -0.361], [259.8110, -23.9337, 1.294], [126.6372, 20.2462, 1.602], [244.5585, -23.9182, -2.170],
        [52.0403, 19.8363, 1.297], [249.8174, -22.2962, 1.561], [111.2848, 22.7318, 0.569], [181.8015, -0.4274, 1.078],
        [40.3661, 15.6980, 1.398], [236.0031, -18.9231, 1.095], [1.2118, -1.2260, -1.580], [171.9542, 4.3749, 1.722],
        [30.3845, 11.5274, 1.216], [182.7231, 2.9665, -1.150], [315.7066, -18.1996, 0.949], [165.9248, 7.2389, 1.792],
        [12.2243, 2.5075, -0.085], [105.3650, 24.8831, 0.926], [302.4630, -21.1609, 1.157], [158.0074, 10.8246, 1.464],
        [237.2634, -22.9688, -0.789], [87.7741, 24.5342, 1.640], [290.3071, -22.8433, 1.300], [128.6500, 21.2042, -0.438],
        [210.8962, -12.9047, 1.350], [78.3438, 23.4896, 1.443], [264.0324, -23.1150, 0.197], [14.5233, 6.5679, 0.094],
        [202.8985, -9.1309, 1.568], [67.6127, 21.5365, 1.214], [164.0440, 9.1289, -0.374], [353.2267, -3.6734, 1.249],
        [196.2236, -5.7900, 1.693],
    ],
    // Jupiter
    [
        [311.1513, -18.6994, -1.976], [46.4704, 16.0713, -2.861], [132.3036, 18.3622, -1.767], [203.1284, -8.0505, -2.442],
        [295.8243, -21.4869, -1.921], [9.5991, 2.5039, -2.729], [117.4117, 21.2143, -1.922], [177.3897, 2.6151, -2.057],
        [276.7952, -22.9680, -2.092], [344.3233, -7.9587, -2.246], [96.0006, 22.9518, -2.328], [160.2905, 9.4662, -1.775],
        [248.3934, -21.0161, -2.442], [327.3866, -14.0131, -2.003], [61.2261, 19.7408, -2.843], [147.0875, 14.0676, -1.733],
        [214.7685, -12.4706, -2.434], [312.2317, -18.2523, -1.975], [23.7716, 8.4482, -2.679], [132.9497, 18.0558, -1.898],
        [189.5436, -2.6840, -2.009], [292.5393, -21.8054, -2.177], [359.4069, -1.5804, -2.235], [111.8706, 21.8825, -2.320],
        [173.5040, 4.0369, -1.736], [262.1810, -22.6159, -2.528], [343.2650, -8.1667, -2.033], [76.5794, 22.1725, -2.803],
        [161.0867, 8.9983, -1.700], [226.8701, -16.4077, -2.434], [328.3490, -13.5557, -2.033], [38.6659, 13.9653, -2.610],
        [147.5467, 13.8238, -1.879], [202.0190, -7.9381, -1.980], [308.3119, -19.1107, -2.260], [14.4508, 4.9150, -2.206],
        [126.7051, 19.4830, -2.319],
    ],
    // Saturn
    [
        [171.0034, 6.1059, 0.728], [198.2861, -5.3202, 0.792], [222.8027, -14.0501, 0.484], [264.4957, -21.9104, 0.206],
        [296.4691, -21.1515, 0.641], [320.1580, -16.7949, 0.758], [358.8336, -3.1727, 0.672], [33.3227, 10.9661, 0.505],
        [59.8642, 18.8030, 0.119], [107.6035, 22.0431, -0.339], [149.3241, 13.6609, 0.600], [173.8921, 4.9691, 1.095],
        [209.8658, -9.2584, 0.208], [246.3394, -19.7916, 0.518], [269.5343, -22.6434, 0.536], [304.3142, -20.2224, 0.275],
        [343.8536, -8.6736, 0.939], [7.3431, 0.7791, 0.891], [39.4895, 12.7547, 0.006], [88.5949, 22.1347, -0.012],
        [120.0438, 20.8277, 0.267], [154.8840, 12.3980, 0.436], [196.7432, -4.4385, 0.728], [220.9593, -13.6342, 0.623],
        [248.4789, -20.2974, 0.311], [291.9848, -21.5117, 0.365], [320.3546, -16.3743, 0.784], [344.9705, -8.6524, 0.931],
        [26.2335, 7.9504, 0.292], [60.1625, 18.7297, 0.194], [90.7779, 22.7084, -0.007], [141.0380, 16.2526, 0.092],
        [174.3980, 4.4837, 1.064], [197.9469, -4.9546, 0.764], [236.6196, -17.5194, 0.165], [271.2241, -22.3756, 0.533],
        [294.6334, -21.6568, 0.600],
    ],
];

fn times() -> impl Iterator<Item = f64> {
    (0..37).map(|k| (FIRST + STEP * k as f64) * 86_400.0)
}

/// The same at moments that 37 dates do not find: year, month, day and hour. The first row of each planet is when
/// it is furthest from where it should be between 1950 and 2050, by an ephemeris of its own, fitted to DE441
/// (to 1.5 seconds of arc), that was asked for every six hours. In the others it is far off too, or as bright as
/// seldom: Venus between us and the sun, Mars in its autumn, and Saturn when the sun stands in the plane of its rings,
/// and in 1980 on the other side of it than we do.
#[rustfmt::skip]
const FURTHEST: [(usize, [i64; 4], [f64; 3]); 15] = [
    (0, [1981, 6, 24, 6], [89.233_199, 19.133_702, 5.402]),
    (1, [1977, 4, 10, 6], [10.026_866, 11.854_769, -4.167]), (1, [2045, 12, 31, 6], [282.812_500, -19.433_132, -4.001]),
    (1, [2046, 1, 4, 6], [280.181_506, -18.710_783, -4.231]),
    (2, [2001, 6, 14, 18], [261.552_409, -26.544_470, -2.405]), (2, [1988, 9, 26, 12], [7.087_914, -2.004_109, -2.808]),
    (2, [2048, 5, 25, 12], [255.231_960, -24.549_439, -2.041]), (2, [1954, 12, 4, 21], [332.913_023, -12.490_898, 0.445]),
    (3, [2047, 11, 19, 12], [47.644_455, 16.475_239, -2.885]), (3, [1993, 1, 12, 12], [193.658_129, -4.378_935, -2.062]),
    (4, [2007, 2, 13, 6], [144.258_148, 15.595_840, -0.002]), (4, [2003, 12, 26, 12], [101.044_862, 22.369_883, -0.412]),
    (4, [1966, 6, 16, 0], [0.067_999, -2.304_614, 1.070]), (4, [2025, 5, 6, 0], [359.282_381, -2.508_121, 1.164]),
    (4, [1980, 1, 2, 12], [178.110_986, 3.181_895, 0.909]),
];

/// Seconds since the beginning of 1970, by the calendar.
fn unix([year, month, day, hour]: [i64; 4]) -> f64 {
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 719_469;
    (days * 86_400 + hour * 3600) as f64
}

/// All that is published of one planet: when, and the row.
fn rows(planet: usize) -> impl Iterator<Item = (f64, [f64; 3])> {
    let further = FURTHEST.into_iter().filter(move |(n, ..)| *n == planet).map(|(_, moment, row)| (unix(moment), row));
    times().zip(PUBLISHED[planet]).chain(further)
}

/// The published row of a planet as a unit vector in ECEF, by a clock of the test's own: the true
/// sidereal time of the International Astronomical Union (1982), with the largest terms of nutation.
fn published(row: [f64; 3], unix: f64) -> DVec3 {
    let days = unix / 86_400.0 - 10_957.5; // since 2000 January 1, 12h
    let t = days / 36_525.0;
    let node = (125.044_52 - 1_934.136_261 * t).to_radians();
    let sun = (280.466_5 + 36_000.769_8 * t).to_radians();
    let sway = (-17.20 * node.sin() - 1.32 * (2.0 * sun).sin()) / 3600.0;
    let turned = 280.460_618_37 + 360.985_647_366_29 * days + 0.000_387_933 * t * t + sway * 23.44f64.to_radians().cos();
    let (east, north) = ((row[0] - turned).to_radians(), row[1].to_radians());
    DVec3::new(north.cos() * east.cos(), north.cos() * east.sin(), north.sin())
}

/// Seconds of arc.
fn apart(a: DVec3, b: DVec3) -> f64 {
    a.cross(b).length().atan2(a.dot(b)).to_degrees() * 3600.0
}

fn magnitude(light: &Light) -> f64 {
    -26.74 - 2.5 * light.light.log10()
}

/// The largest and the root mean square.
fn worst_and_usual(errors: &[f64]) -> (f64, f64) {
    let worst = errors.iter().fold(0.0f64, |worst, e| worst.max(e.abs()));
    (worst, (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt())
}

/// docs/parts/planets.md has the same table. In a picture of 1000 lines that shows 45 degrees a
/// pixel is 162 seconds wide.
#[test]
fn planets_stand_where_they_are_published_to_stand() {
    const ALLOWED: [(f64, f64); 5] = [(31.0, 14.0), (53.5, 19.5), (94.0, 34.0), (460.0, 215.0), (600.0, 345.0)];
    for (n, name) in NAMES.iter().enumerate() {
        let errors: Vec<f64> = times().zip(PUBLISHED[n]).map(|(t, row)| apart(planets(t)[n].direction, published(row, t))).collect();
        let (worst, usual) = worst_and_usual(&errors);
        println!("{name}: {worst:.1}\" at most, {usual:.1}\" rms");
        assert!(worst < ALLOWED[n].0 && usual < ALLOWED[n].1, "{name}: {worst:.1}\" at most, {usual:.1}\" rms");
    }
}

/// docs/parts/planets.md: the largest errors of a hundred years. (Planets that are near make them large: as seen
/// from the sun the elements are as good then as ever.)
#[test]
fn planets_are_nowhere_further_off_than_the_document_says() {
    const LARGEST: [f64; 5] = [54.3, 89.4, 199.9, 634.0, 626.5];
    let mut worst = [0.0f64; 5];
    for (n, moment, row) in FURTHEST {
        let t = unix(moment);
        let off = apart(planets(t)[n].direction, published(row, t));
        println!("{}, {moment:?}: {off:.1}\"", NAMES[n]);
        assert!(off < LARGEST[n] + 0.5, "{}, {moment:?}: {off:.1}\" off", NAMES[n]);
        worst[n] = worst[n].max(off);
    }
    // And they are as large: who mends that has to change what the document says.
    for (n, name) in NAMES.iter().enumerate() {
        assert!(worst[n] > LARGEST[n] - 1.0, "{name}: no more than {:.1}\"", worst[n]);
    }
}

/// Across the ecliptic, along which they all go, they are much closer to where they should be than along it, where
/// Jupiter and Saturn pull at each other. So how their orbits are tilted, and where they cross the
/// Earth's, is held by itself: with the rate of Jupiter's node Saturn would be 42 seconds of arc beside its way, and
/// among 600 nobody would see that. (What moves a planet by less than the elements are worth is not noticed
/// here, and need not be: two steps of Kepler's equation instead of four are 0.3 seconds, and one wrong digit in how
/// the orbit of Mars turns 3.5.)
#[test]
fn planets_keep_to_their_way_across_the_ecliptic() {
    const ALLOWED: [(f64, f64); 5] = [(12.0, 6.5), (13.0, 7.0), (18.0, 7.0), (15.6, 7.0), (38.5, 16.0)];
    for (n, name) in NAMES.iter().enumerate() {
        let across = |(t, row): (f64, [f64; 3])| {
            let pole = published([270.0, 90.0 - 23.44, 0.0], t);
            (planets(t)[n].direction - published(row, t)).dot(pole).to_degrees() * 3600.0
        };
        let (worst, usual) = worst_and_usual(&rows(n).map(across).collect::<Vec<f64>>());
        println!("{name}: {worst:.1}\" across the ecliptic at most, {usual:.1}\" rms");
        assert!(worst < ALLOWED[n].0 && usual < ALLOWED[n].1, "{name}: {worst:.1}\" across the ecliptic, {usual:.1}\" rms");
    }
}

#[test]
fn planets_are_as_bright_as_they_are_published_to_be() {
    const ALLOWED: [(f64, f64); 5] = [(0.01, 0.005), (0.16, 0.04), (0.125, 0.045), (0.005, 0.003), (0.025, 0.008)];
    for (n, name) in NAMES.iter().enumerate() {
        let fainter = |(t, row): (f64, [f64; 3])| magnitude(&planets(t)[n]) - row[2];
        // (Of Venus only the 37 dates: in the other rows it is between us and the sun.)
        let errors: Vec<f64> = rows(n).take(if n == 1 { 37 } else { usize::MAX }).map(fainter).collect();
        let (worst, usual) = worst_and_usual(&errors);
        println!("{name}: {worst:.3} magnitudes at most, {usual:.3} rms");
        assert!(worst < ALLOWED[n].0 && usual < ALLOWED[n].1, "{name}: {worst:.3} magnitudes at most, {usual:.3} rms");
        // Beyond a phase angle of 163.7 degrees Venus has another formula, which is left out (a known flaw).
        for fainter in rows(n).skip(37).filter(|_| n == 1).map(fainter) {
            println!("Venus between us and the sun: {fainter:.3} magnitudes too faint");
            assert!((0.0..0.47).contains(&fainter), "Venus between us and the sun: {fainter:.3} magnitudes too faint");
        }
    }
}

/// Between the years 1800 and 2050 every planet gets as bright as it is published to get, and no
/// brighter, and as faint (<https://en.wikipedia.org/wiki/Apparent_magnitude>, after Mallama and
/// Hilton). The two that are nearer to the sun than we are stay near it, and the others do not
/// (<https://en.wikipedia.org/wiki/Elongation_(astronomy)>: up to 28 degrees and up to 47).
#[test]
fn planets_keep_within_their_limits() {
    const BRIGHT: [(f64, f64); 5] = [(-2.48, 7.25), (-4.92, -2.98), (-2.94, 1.86), (-2.94, -1.66), (-0.55, 1.17)];
    const FROM_THE_SUN: [f64; 5] = [28.0, 47.0, 180.0, 180.0, 180.0];
    const YEAR: f64 = 365.25 * 86_400.0;
    let (mut seen, mut far) = ([(9.9f64, -9.9f64); 5], [0.0f64; 5]);
    for t in (0..36_525).map(|k| (f64::from(k) / 146.1 - 170.0) * YEAR) {
        for (n, light) in planets(t).iter().enumerate() {
            let bright = magnitude(light);
            seen[n] = (seen[n].0.min(bright), seen[n].1.max(bright));
            far[n] = far[n].max(apart(light.direction, sun_direction_ecef(t)) / 3600.0);
        }
    }
    println!("{seen:.2?}, {far:.1?} degrees from the sun");
    for (n, name) in NAMES.iter().enumerate() {
        let off = (seen[n].0 - BRIGHT[n].0).abs().max((seen[n].1 - BRIGHT[n].1).abs());
        assert!(off < 0.1, "{name}: {:.2?} instead of {:.2?}", seen[n], BRIGHT[n]);
        assert!((far[n] - FROM_THE_SUN[n]).abs() < 1.0, "{name}: up to {:.1} degrees from the sun", far[n]);
    }
}

/// The colours are those of bodies that glow and have the colour indices (B - V) that are published
/// for the planets, seen beside one that has the sun's
/// (<https://en.wikipedia.org/wiki/Color_index>). Their spectra are Planck's, the filters B and V
/// bells around 442 and 551 nanometres, and what red, green and blue are comes from the fits of C.
/// Wyman, P. Sloan and P. Shirley (2013) to the colour matching functions of 1931.
#[test]
fn planets_have_the_colours_of_their_published_indices() {
    const SUN: (f64, f64) = (0.656, 5772.0);
    const INDICES: [f64; 5] = [0.97, 0.81, 1.43, 0.87, 1.09];
    let glow = |nm: f64, kelvin: f64| nm.powi(-5) / ((1.438_777e7 / (nm * kelvin)).exp() - 1.0);
    let bell = |x: f64, below: f64, above: f64| (-0.5 * (x * if x < 0.0 { below } else { above }).powi(2)).exp();
    let sum = |over: &dyn Fn(f64) -> f64| (350..780).map(|nm| over(f64::from(nm))).sum::<f64>();
    let index = |kelvin: f64| {
        let through = |middle: f64, width: f64| sum(&|nm| nm * glow(nm, kelvin) * bell(nm - middle, 1.0 / width, 1.0 / width));
        -2.5 * (through(442.0, 40.0) / through(551.0, 37.4)).log10()
    };
    let rgb = |kelvin: f64| {
        let x = sum(&|nm| {
            let far = 1.056 * bell(nm - 599.8, 0.0264, 0.0323) - 0.065 * bell(nm - 501.1, 0.0490, 0.0382);
            glow(nm, kelvin) * (0.362 * bell(nm - 442.0, 0.0624, 0.0374) + far)
        });
        let y = sum(&|nm| glow(nm, kelvin) * (0.821 * bell(nm - 568.8, 0.0213, 0.0247) + 0.286 * bell(nm - 530.9, 0.0613, 0.0322)));
        let z = sum(&|nm| glow(nm, kelvin) * (1.217 * bell(nm - 437.0, 0.0845, 0.0278) + 0.681 * bell(nm - 459.0, 0.0385, 0.0725)));
        [3.2406 * x - 1.5372 * y - 0.4986 * z, -0.9689 * x + 1.8758 * y + 0.0415 * z, 0.0557 * x - 0.2040 * y + 1.0570 * z]
    };
    let sunlight = rgb(SUN.1);
    for (light, wanted) in planets(0.0).iter().zip(INDICES) {
        // How hot what glows like that is. The hotter the bluer.
        let (mut cold, mut hot) = (1000.0, 10_000.0);
        while hot - cold > 0.1 {
            let kelvin = 0.5 * (cold + hot);
            *(if index(kelvin) - index(SUN.1) > wanted - SUN.0 { &mut cold } else { &mut hot }) = kelvin;
        }
        let color = rgb(cold);
        let [r, g, b] = core::array::from_fn(|n| color[n] / sunlight[n]);
        let bright = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let expected = [r, g, b].map(|part| 100.0 * part / bright);
        println!("B - V {wanted}: {cold:.0} K, {expected:.1?}, {:?}", light.color);
        for (part, wanted) in light.color.iter().zip(expected) {
            assert!((f64::from(*part) - wanted).abs() < 1.0, "{:?} instead of {expected:.1?}", light.color);
        }
    }
}

/// Whatever the clock says, every planet is somewhere.
#[test]
fn there_are_planets_at_any_time() {
    let often = (0..600).map(|k| 1000.0 * 1.05f64.powi(k) * if k % 2 == 0 { 1.0 } else { -1.0 });
    for t in often.chain([f64::from(f32::MAX), f64::from(f32::MIN), 1e30, -1e30]) {
        for (name, light) in NAMES.iter().zip(planets(t)) {
            assert!((light.direction.length() - 1.0).abs() < 1e-12, "{name} at {t} s: {light:?}");
            assert!((-5.0..8.0).contains(&magnitude(&light)), "{name} at {t} s: {light:?}");
        }
    }
}
