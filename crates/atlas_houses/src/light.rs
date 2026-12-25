//! The light in which houses stand, worked out once for a picture.
//!
//! It is that of the globe's own program (`shaders/globe.frag`): the same air, the same sun and the same
//! Moon. What reaches the ground there reaches a wall here. The ground is lit by nothing else so far. Houses
//! also get what the sky sends down, or everything in the shade would be black, and what the ground around
//! them gives back.

use atlas_frame::{Features, View};
use atlas_geo::{WGS84_A, ecef_to_geodetic, surface_normal};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::f64::consts::PI;

/// Red, green and blue.
pub type Color = [f64; 3];

/// Radius of the discs of sun and Moon, in radians.
const DISC: f64 = 4.65e-3;
/// What the land around houses gives back (`LAND_ALBEDO` of the globe).
pub const GROUND: Color = [0.130, 0.170, 0.070];

/// What the sky sends down if it is as bright as one ray of sunlight makes it on its way (no light that has been
/// scattered twice), for a sun that throws 1 on a surface above the air: on what looks up, on a wall that looks to where
/// the sun is, on one that looks away from there, and on one that looks past it at a right angle. By how many degrees the
/// sun is above the horizon.
///
/// (Worked out from the numbers of `shaders/globe.frag` on a round Earth, over all of the sky. Down to -4.5 degrees it is
/// not the light on just these four, but what brings [`Light::on`] closest to that on all walls and roofs. Down to -2 it is
/// off by less than 10% on what is flat and on walls, and by less than 20% on slopes. Later there is light in a narrow
/// strip above the horizon only, and what falls on a wall that does not look to one of the four sides is no longer
/// between what falls on those: at -4 degrees it is off by 14%, at -5.2 by a quarter. `tests/e2e/tests/street.rs` does the
/// sum again, with the atmosphere of the tests. What the last row has nothing of is the least that has a logarithm.)
const SKY: [(f32, [[f32; 3]; 4]); 18] = [
    (
        90.0,
        [[2.494e-2, 4.642e-2, 8.619e-2], [1.755e-2, 3.087e-2, 4.976e-2], [1.755e-2, 3.087e-2, 4.976e-2], [1.755e-2, 3.087e-2, 4.976e-2]],
    ),
    (
        70.0,
        [[2.519e-2, 4.634e-2, 8.515e-2], [2.098e-2, 3.604e-2, 5.763e-2], [1.601e-2, 2.821e-2, 4.493e-2], [1.802e-2, 3.137e-2, 4.966e-2]],
    ),
    (
        50.0,
        [[2.497e-2, 4.515e-2, 8.098e-2], [2.535e-2, 4.145e-2, 6.366e-2], [1.673e-2, 2.895e-2, 4.445e-2], [1.887e-2, 3.200e-2, 4.895e-2]],
    ),
    (
        35.0,
        [[2.453e-2, 4.321e-2, 7.487e-2], [2.884e-2, 4.415e-2, 6.372e-2], [1.816e-2, 3.064e-2, 4.518e-2], [1.936e-2, 3.168e-2, 4.642e-2]],
    ),
    (
        25.0,
        [[2.385e-2, 4.065e-2, 6.771e-2], [3.155e-2, 4.469e-2, 5.977e-2], [1.920e-2, 3.130e-2, 4.406e-2], [1.917e-2, 3.016e-2, 4.222e-2]],
    ),
    (
        17.0,
        [[2.265e-2, 3.681e-2, 5.801e-2], [3.394e-2, 4.323e-2, 5.191e-2], [1.971e-2, 3.033e-2, 3.982e-2], [1.831e-2, 2.732e-2, 3.592e-2]],
    ),
    (
        11.0,
        [[2.080e-2, 3.148e-2, 4.595e-2], [3.477e-2, 3.866e-2, 4.036e-2], [1.932e-2, 2.714e-2, 3.217e-2], [1.689e-2, 2.328e-2, 2.792e-2]],
    ),
    (7.0, [[1.859e-2, 2.549e-2, 3.385e-2], [3.287e-2, 3.143e-2, 2.821e-2], [1.798e-2, 2.227e-2, 2.325e-2], [1.523e-2, 1.874e-2, 1.993e-2]]),
    (4.0, [[1.583e-2, 1.865e-2, 2.209e-2], [2.817e-2, 2.228e-2, 1.698e-2], [1.558e-2, 1.596e-2, 1.425e-2], [1.309e-2, 1.352e-2, 1.237e-2]]),
    (2.0, [[1.294e-2, 1.267e-2, 1.375e-2], [2.230e-2, 1.438e-2, 9.917e-3], [1.259e-2, 1.021e-2, 8.128e-3], [1.072e-2, 8.953e-3, 7.304e-3]]),
    (0.5, [[9.822e-3, 7.793e-3, 8.290e-3], [1.586e-2, 8.386e-3, 5.869e-3], [9.091e-3, 5.638e-3, 4.445e-3], [8.042e-3, 5.301e-3, 4.234e-3]]),
    (
        -0.5,
        [[7.168e-3, 4.865e-3, 5.398e-3], [1.051e-2, 5.104e-3, 3.906e-3], [5.975e-3, 3.085e-3, 2.661e-3], [5.672e-3, 3.181e-3, 2.703e-3]],
    ),
    (
        -1.5,
        [[4.316e-3, 2.642e-3, 3.189e-3], [5.695e-3, 2.872e-3, 2.443e-3], [3.022e-3, 1.403e-3, 1.403e-3], [3.261e-3, 1.668e-3, 1.575e-3]],
    ),
    (
        -3.0,
        [[1.502e-3, 8.050e-4, 1.129e-3], [2.316e-3, 1.079e-3, 1.032e-3], [7.040e-4, 2.948e-4, 3.802e-4], [1.105e-3, 5.007e-4, 5.564e-4]],
    ),
    (
        -4.5,
        [[3.551e-4, 1.764e-4, 2.757e-4], [8.168e-4, 3.416e-4, 3.479e-4], [9.177e-5, 3.756e-5, 5.922e-5], [2.723e-4, 1.137e-4, 1.406e-4]],
    ),
    (
        -6.0,
        [[6.260e-5, 3.240e-5, 5.115e-5], [2.456e-4, 9.320e-5, 9.037e-5], [7.833e-6, 3.412e-6, 5.583e-6], [7.163e-5, 2.753e-5, 3.011e-5]],
    ),
    (
        -8.0,
        [[5.322e-6, 2.608e-6, 3.430e-6], [4.497e-5, 1.521e-5, 1.169e-5], [9.355e-8, 3.318e-8, 4.837e-8], [9.845e-6, 3.325e-6, 2.728e-6]],
    ),
    (
        -10.0,
        [[4.935e-7, 2.085e-7, 1.874e-7], [7.564e-6, 2.257e-6, 1.236e-6], [1.000e-12, 1.000e-12, 1.000e-12], [1.371e-6, 4.006e-7, 2.207e-7]],
    ),
];

/// What shines on the houses of a picture. Illuminances are in scene units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Where it comes from: the direction to the sun or, by night, to the Moon (ECEF).
    pub from: DVec3,
    /// On a surface that looks there. What is bright around it counts as if it came from there, too.
    pub direct: Color,
    /// From everywhere else: on a wall that looks past it, at a right angle.
    pub all: Color,
    /// So much more on what looks up, and so much less on what looks down.
    pub up: Color,
    /// So much more on a wall that looks to where the light comes from, and so much less on one that looks away from there,
    /// times the cosine of how high it stands.
    pub side: Color,
    /// How much of it shines in the air between the viewer and the ground.
    pub air: Color,
}

/// How much of a disc is above the horizon if its middle is so many radii above it, and how many radii above it the
/// middle of that part is.
fn above(radii: f64) -> (f64, f64) {
    let x = radii.clamp(-1.0, 1.0);
    let segment = (-x).acos() + x * (1.0 - x * x).sqrt();
    if segment < 1.0e-9 {
        return (0.0, 0.0);
    }
    (segment / PI, radii + 2.0 / 3.0 * (1.0 - x * x).powi(3).sqrt() / segment)
}

/// How much sunlight there is `height` metres above the ground, of 1 above the air: so much as the Earth does not hide
/// and the air lets through. `up`: the sine of how high the sun is above the horizontal.
fn sunlight(height: f64, up: f64) -> Color {
    const STEPS: usize = 24;
    const TOP: f64 = 100_000.0;
    let radius = WGS84_A + height;
    // The horizon is lower than that for who stands higher.
    let dip = (1.0 - (WGS84_A / radius).powi(2)).max(0.0).sqrt();
    let (share, middle) = above((up.asin() + dip.asin()) / DISC);
    if share == 0.0 {
        return [0.0; 3];
    }
    let up = (middle * DISC - dip.asin()).sin();
    let ahead = radius * up;
    let end = -ahead + (ahead * ahead + (WGS84_A + TOP).powi(2) - radius * radius).sqrt();
    // The samples are closest to each other where the air is dense, as in globe.frag.
    let mut depth = [0.0; 3];
    for i in 0..STEPS {
        let [from, middle, to] = [i as f64, i as f64 + 0.5, i as f64 + 1.0].map(|n| (n / STEPS as f64).powi(2) * end);
        let high = (radius * radius + 2.0 * ahead * middle + middle * middle).sqrt() - WGS84_A;
        let dense = [(-high / 8_000.0).exp(), (-high / 1_200.0).exp(), (1.0 - (high - 25_000.0).abs() / 15_000.0).max(0.0)];
        depth = core::array::from_fn(|k| depth[k] + dense[k] * (to - from));
    }
    const LOST: [Color; 3] = [[5.802e-6, 13.558e-6, 33.1e-6], [4.440e-6; 3], [0.650e-6, 1.881e-6, 0.085e-6]];
    core::array::from_fn(|color| share * (-(0..3).map(|k| LOST[k][color] * depth[k]).sum::<f64>()).exp())
}

/// What the sky sends down, by the elevation of the sun in degrees: [`SKY`], and between two of its rows as if it grew
/// by the same part with every degree.
fn sky(degrees: f64) -> [Color; 4] {
    let behind = SKY[1..SKY.len() - 1].iter().position(|row| f64::from(row.0) <= degrees).unwrap_or(SKY.len() - 2);
    let (one, other) = (&SKY[behind], &SKY[behind + 1]);
    let part = (degrees - f64::from(one.0)) / f64::from(other.0 - one.0);
    core::array::from_fn(|way| {
        core::array::from_fn(|i| {
            let [a, b] = [one, other].map(|row| f64::from(row.1[way][i]));
            a * ((b / a).ln() * part).exp()
        })
    })
}

impl Light {
    /// In the place right below the viewer. `moon`: the direction to the Moon (ECEF), and how much of the sun's illuminance it
    /// throws on the Earth, if there is one. With [`Features::ATMOSPHERE`] off there is neither sky nor air.
    pub fn of(view: &View, moon: Option<(DVec3, f64)>, features: Features) -> Self {
        let place = ecef_to_geodetic(view.camera.pos);
        let up = surface_normal(place.lat, place.lon);
        let sun = f64::from(view.sun_illuminance);
        let is_air = features.contains(Features::ATMOSPHERE);
        // Late in the dusk the one gives way to the other: while what the sun leaves in one side of the sky goes, the sky
        // that the Moon lights comes, and then the Moon itself. So there is no moment in which the light jumps, not even
        // from one side to the other. (Before that the Moon throws less than a hundredth of what the sky does.)
        let dusk = -view.sun_dir.dot(up).clamp(-1.0, 1.0).asin().to_degrees() - 7.0;
        let by_day = Self::from_one(view.sun_dir, sun, (-dusk).clamp(0.0, 1.0), up, place.height, is_air);
        if dusk <= -1.0 {
            return by_day;
        }
        let (towards, share) = moon.unwrap_or((view.sun_dir, 0.0));
        let by_night = Self::from_one(towards, sun * share * (1.0 + dusk).min(1.0), dusk.clamp(0.0, 1.0), up, place.height, is_air);
        let both = |a: Color, b: Color| core::array::from_fn(|i| a[i] + b[i]);
        let sided = if dusk < 0.0 { by_day } else { by_night };
        Self { all: both(by_day.all, by_night.all), up: both(by_day.up, by_night.up), ..sided }
    }

    /// That of the sun alone, or of the Moon. `part`: so much there is of what comes from its side. (On a flat roof there is all
    /// that the sky sends down, whatever that is.)
    fn from_one(from: DVec3, light: f64, part: f64, up: DVec3, height: f64, is_air: bool) -> Self {
        let sine = from.dot(up).clamp(-1.0, 1.0);
        let on_the_ground = if is_air { sunlight(0.0, sine) } else { [above(sine.asin() / DISC).0; 3] };
        let mut air = on_the_ground;
        if is_air && height > 200.0 {
            // On average between here and the ground, where there is most air.
            let parts = [0.125, 0.375, 0.625, 0.875].map(|part| (part * height, (-part * height / 8_000.0).exp()));
            let sum: f64 = parts.iter().map(|(_, dense)| dense).sum();
            air = [0.0; 3];
            for (high, dense) in parts {
                let shines = sunlight(high, sine);
                air = core::array::from_fn(|i| air[i] + shines[i] * dense / sum);
            }
        }
        let [level, there, away, beside] = if is_air { sky(sine.asin().to_degrees()) } else { [[0.0; 3]; 4] };
        // (Of a sun straight above no side is brighter than another.)
        let (high, aside) = (sine.abs(), (1.0 - sine * sine).max(0.0).sqrt().max(0.05));
        let around = |i: usize| (there[i] + away[i] - 2.0 * beside[i]) / aside;
        // What the ground gives back comes from below: a wall gets half of that.
        let ground = |i: usize| 0.5 * GROUND[i] * on_the_ground[i] * sine.max(0.0);
        let of = |share: &dyn Fn(usize) -> f64| core::array::from_fn(|i| light * share(i));
        Self {
            from,
            direct: of(&|i| part * (on_the_ground[i] + around(i))),
            all: of(&|i| beside[i] + ground(i)),
            up: of(&|i| level[i] - part * around(i) * high - beside[i] - ground(i)),
            side: of(&|i| part * (beside[i] - away[i]) / aside),
            air: of(&|i| part * air[i]),
        }
    }

    /// The light on a surface that looks to `normal`, where `up` is: what `shaders/house.vert` does with it. A sun a little
    /// below the horizon counts as if it were as much above it. All that is left of it is what is bright around it.
    pub fn on(&self, normal: DVec3, up: DVec3) -> Color {
        let sine = self.from.dot(up);
        let flat = self.from - up * sine;
        let (falls, high, aside) = (normal.dot(flat + up * sine.abs()).max(0.0), normal.dot(up), normal.dot(flat));
        core::array::from_fn(|i| self.direct[i] * falls + self.all[i] + self.up[i] * high + self.side[i] * aside)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Half a disc is half as bright, and the middle of a half one is 4 / (3 pi) radii from where it was cut.
    #[test]
    fn a_sun_that_sets_is_a_part_of_one() {
        let half = above(0.0);
        assert!((half.0 - 0.5).abs() < 1e-12 && (half.1 - 4.0 / (3.0 * PI)).abs() < 1e-12, "{half:?}");
        assert_eq!((above(-1.0).0, above(-7.0).0), (0.0, 0.0));
        assert!((above(1.0).0 - 1.0).abs() < 1e-12 && (above(3.0).1 - 3.0).abs() < 1e-12);
        // What is above the horizon and what is not make a whole one, whose middle is where it was.
        for i in -9..10 {
            let x = f64::from(i) / 10.0;
            let [(a, up), (b, down)] = [above(x), above(-x)];
            assert!((a + b - 1.0).abs() < 1e-12 && (a * up - b * down - x).abs() < 1e-12, "{x}");
        }
    }

    /// Between two rows of the table is something between them, and nothing is missing at its ends.
    #[test]
    fn the_table_has_no_gaps() {
        for (at, ways) in &SKY {
            for (way, color) in ways.iter().zip(sky(f64::from(*at))) {
                assert!((0..3).all(|c| (color[c] / f64::from(way[c]) - 1.0).abs() < 1e-6), "{at}");
            }
        }
        for pair in SKY.windows(2) {
            assert!(pair[0].0 > pair[1].0);
            let middle = sky(f64::from(pair[0].0 + pair[1].0) / 2.0);
            for (way, color) in middle.iter().enumerate() {
                for (c, light) in color.iter().enumerate() {
                    let [a, b] = [0, 1].map(|i| f64::from(pair[i].1[way][c]));
                    assert!((a.min(b)..=a.max(b)).contains(light));
                }
            }
        }
        assert!(sky(-90.0).iter().flatten().all(|light| (0.0..1e-12).contains(light)));
    }
}
