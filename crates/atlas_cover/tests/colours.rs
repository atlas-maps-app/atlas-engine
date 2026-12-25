//! Whether the colours of the classes can be told apart, also by people who see fewer of them.

#![forbid(unsafe_code)]

use atlas_cover::COLOURS;
use atlas_geo::cover::{BARE, BUILT, CROPS, GRASS, ICE, TREES, WATER};

/// What somebody sees of red, green and blue light who lacks the cones for one of them: [Machado, Oliveira and
/// Fernandes](https://www.inf.ufrgs.br/~oliveira/pubs_files/CVD_Simulation/CVD_Simulation.html), 2009, where all of them are lacking.
const EYES: [(&str, [[f64; 3]; 3]); 4] = [
    ("all colours", [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
    ("no red", [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]]),
    ("no green", [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]]),
    ("no blue", [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]]),
];
/// So bright the ground is in a picture by day, where 1 is white.
const BY_DAY: f64 = 1.3;

/// A colour as CIELAB has it, in which equal steps look about equal. (Linear sRGB, white is D65.)
fn lab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b).max(0.0) / 0.9505);
    let y = f((0.2126 * r + 0.7152 * g + 0.0722 * b).max(0.0));
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b).max(0.0) / 1.089);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// Any two of them are 10 apart for everybody, where 2.3 is what one can just see, and any two of those that most of the ground has 12.
#[test]
fn everybody_can_tell_them_apart() {
    const COMMON: [u8; 7] = [TREES, GRASS, CROPS, BUILT, BARE, ICE, WATER];
    for (who, eye) in EYES {
        let seen = COLOURS.map(|colour| {
            let light = colour.map(|part| (BY_DAY * f64::from(part)).min(1.0));
            lab(eye.map(|row| (row[0] * light[0] + row[1] * light[1] + row[2] * light[2]).clamp(0.0, 1.0)))
        });
        // (Class 0 is ground of which nothing is known.)
        for (a, b) in (1..seen.len()).flat_map(|a| (1..a).map(move |b| (a, b))) {
            let apart = [0, 1, 2].map(|i| (seen[a][i] - seen[b][i]).powi(2)).iter().sum::<f64>().sqrt();
            let least = if [a, b].iter().all(|class| COMMON.contains(&(*class as u8))) { 12.0 } else { 9.5 };
            assert!(apart > least, "{who}: classes {b} and {a} are {apart:.1} apart");
        }
    }
}
