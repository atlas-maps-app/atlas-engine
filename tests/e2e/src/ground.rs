//! What a ground with a surface looks like to an eye in `f64` that walks along the ray of a pixel until it is under the ground. It asks
//! the heights of a file's tiles, and knows no pieces, no walls, no triangles on a screen, no depth and no GPU. What becomes of the
//! heights before they are drawn is a rule that people can read (docs/parts/ground.md), and it is once more here.

use crate::reference::pixel_ray;
use atlas_assembler::{Cutout, heights_of_a_part};
use atlas_frame::View;
use atlas_gate::Heights;
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::heights::{CELLS, Grid};
use atlas_geo::{Geodetic, WGS84_A, ecef_to_geodetic, geodetic_to_ecef, ray_ellipsoid, surface_normal};
use atlas_globe::{ALBEDO, LAND_ALBEDO};
use atlas_ground::STEP;
use atlas_math::DVec3;
use std::collections::BTreeMap;

/// What a file of [`rough_degree`] says of itself.
pub const NOTICE: &str = "made up for a test";

/// The file with the heights that ship: one level after another, and [`WHOLE_LEVEL`] is its last.
pub fn whole_globe() -> Vec<u8> {
    std::fs::read(crate::source::root().join("assets/ground.heights")).expect("a file that ships")
}

const WHOLE_LEVEL: u8 = 3;

/// A file with the levels 4 and 5 of one degree, whose upper left corner is there. No two places in it that are close to each other are as
/// high, and all of them are 5,000 m high, or 1,500 more or less.
pub fn rough_degree(first: [f64; 2]) -> Vec<u8> {
    let height = |i: usize| 5000.0 + 1500.0 * ((i * 7919 % 1009) as f32 / 504.0 - 1.0);
    let cutout = Cutout { first, per_degree: [40, 40], columns: 41, heights: (0..41 * 41).map(height).collect() };
    let ship = whole_globe();
    let whole = Heights::new(&ship, ship.len() as u64, 1 << 20).expect("a file with nothing wrong in it");
    let mut way = whole.way(&ship);
    let mut around = |s: DVec3| {
        let (tile, [x, y]) = Tile::seen(s, WHOLE_LEVEL);
        way.to(tile).map(|grid| grid.ground(x, y)).map_err(|refused| refused.to_string())
    };
    heights_of_a_part(&cutout, &mut around, [4, 5], 1.0, NOTICE).expect("a part").0
}

/// The heights of tiles: those of one level for the whole globe, and finer ones for parts of it.
#[derive(Default)]
pub struct Globe {
    grids: BTreeMap<(u8, u8, u32, u32), Grid>,
    levels: Vec<u8>,
}

/// What is at the end of a ray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Sky,
    Sea,
    Land,
}

/// What the eye sees along a ray.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub seen: Seen,
    /// Red, green and blue.
    pub light: [f64; 3],
    /// How far away it is, in metres.
    pub far: f64,
    /// Which triangle of the ground it is, if it is any.
    pub triangle: Option<(Tile, usize, usize, bool)>,
}

/// A triangle of the ground, and how high it is at the place that was asked for.
struct Under {
    height: f64,
    which: (Tile, usize, usize, bool),
    /// Its three corners in metres from the centre of the Earth.
    corners: [DVec3; 3],
}

impl Globe {
    pub fn add(&mut self, tile: Tile, grid: &Grid) {
        self.grids.insert((tile.level, tile.face, tile.y, tile.x), grid.clone());
        if !self.levels.contains(&tile.level) {
            self.levels.push(tile.level);
            self.levels.sort_by_key(|level| core::cmp::Reverse(*level));
        }
    }

    /// The finest triangle over or under a place.
    fn triangle(&self, at: Geodetic) -> Under {
        let s = to_unit(geodetic_to_ecef(Geodetic { height: 0.0, ..at }));
        let there = self.levels.iter().find_map(|level| {
            let (tile, place) = Tile::seen(s, *level);
            Some((tile, place, self.grids.get(&(*level, tile.face, tile.y, tile.x))?))
        });
        let (tile, [x, y], grid) = there.expect("a level for all of the globe");
        let rows = grid.rows();
        let [i, j] = [x, y].map(|at| ((at * CELLS as f64) as usize).min(CELLS - 1));
        let [x, y] = [x * CELLS as f64 - i as f64, y * CELLS as f64 - j as f64];
        // Land is at least as high as the middle of the longest side of a triangle is below a round Earth where cells are widest,
        // in whole steps, and water at least 4 m deep.
        let side = 2.0 * core::f64::consts::SQRT_2 * WGS84_A / f64::from((CELLS as u32) << tile.level);
        let least = (side * side / (8.0 * WGS84_A) / STEP).ceil() * STEP;
        let corner = |i: usize, j: usize| {
            let nearest = (f64::from(rows[j][i]) / 64.0 / STEP + 0.5).floor() * STEP;
            if rows[j][i] > 0 { nearest.max(least) } else { nearest.clamp(-1024.0, -4.0) }
        };
        // A cell is cut from its lower left corner to its upper right one.
        let is_right = x > y;
        let third = if is_right { (i + 1, j) } else { (i, j + 1) };
        let at = [(i, j), third, (i + 1, j + 1)];
        let [first, middle, last] = at.map(|(i, j)| corner(i, j));
        let (long, short) = if is_right { (x, y) } else { (y, x) };
        let corners = at.map(|(i, j)| {
            let on_it = ecef_to_geodetic(from_unit(tile.at(i as f64 / CELLS as f64, j as f64 / CELLS as f64)));
            geodetic_to_ecef(Geodetic { height: corner(i, j), ..on_it })
        });
        Under { height: first + (middle - first) * long + (last - middle) * short, which: (tile, i, j, is_right), corners }
    }

    /// How high the surface is under a place, in metres over the ellipsoid.
    pub fn surface_under(&self, at: Geodetic) -> f64 {
        self.triangle(at).height
    }

    /// What is drawn of it: nothing is lower than the ellipsoid.
    pub fn ground_under(&self, at: Geodetic) -> f64 {
        self.surface_under(at).max(0.0)
    }

    /// What is seen in a pixel. No step along the ray is longer than `step` metres: few peaks are between two of them.
    pub fn look(&self, view: &View, x: u32, y: u32, step: f64) -> Look {
        let (eye, way) = (view.camera.pos, pixel_ray(view, x, y).normalize());
        let sea = ray_ellipsoid(eye, way).map(|(near, _)| near).filter(|near| *near > 0.0);
        // How far a place on the ray is over the ground.
        let over = |t: f64| {
            let at = ecef_to_geodetic(eye + way * t);
            (at.height - self.ground_under(at), at.height)
        };
        let (mut before, mut t) = (0.0, 0.0);
        let mut land = None;
        let end = sea.unwrap_or(f64::MAX);
        while land.is_none() && t < end {
            // (Where the ray comes down to the ellipsoid it is under all ground that is higher, however low that is.)
            t = (t + step).min(end);
            let (above, height) = over(t);
            // (And what is less than a millimetre above it is as good as not there.)
            if above < -1e-3 {
                let (mut from, mut to) = (before, t);
                for _ in 0..30 {
                    let half = 0.5 * (from + to);
                    if over(half).0 < 0.0 { to = half } else { from = half }
                }
                land = Some(to);
            }
            // On the way up, and higher than all of it. (No ground is higher than 9 km.)
            let at = ecef_to_geodetic(eye + way * t);
            if height > 9e3 {
                if way.dot(surface_normal(at.lat, at.lon)) >= 0.0 {
                    break;
                }
                // Far above it there is nothing to be missed.
                t += 0.9 * (height - 9e3);
            }
            before = t;
        }
        let lit = |albedo: [f64; 3], falls: f64| albedo.map(|part| part * f64::from(view.sun_illuminance) / core::f64::consts::PI * falls);
        let flat = |t: f64| {
            let at = ecef_to_geodetic(eye + way * t);
            surface_normal(at.lat, at.lon)
        };
        match (land, sea) {
            (Some(t), _) => {
                let under = self.triangle(ecef_to_geodetic(eye + way * t));
                let falls = falls(view, (way, t), flat(t), under.corners);
                Look { seen: Seen::Land, light: lit(LAND_ALBEDO, falls), far: t, triangle: Some(under.which) }
            }
            (None, Some(t)) => Look { seen: Seen::Sea, light: lit(ALBEDO, flat(t).dot(view.sun_dir).max(0.0)), far: t, triangle: None },
            (None, None) => Look { seen: Seen::Sky, light: [0.0; 3], far: f64::MAX, triangle: None },
        }
    }
}

/// How much of the sun's light a triangle of the ground gets, at the end of a way that is so long: as its own slope does as long as a pixel is no
/// wider than 200 m there, as flat ground does from 800 m on, and between the two something of both. 15% of the light comes from all of
/// the sky, and falls as on flat ground. What is steeper than some 85 degrees is taken for flat, for it is a wall.
fn falls(view: &View, (way, far): (DVec3, f64), flat: DVec3, [a, b, c]: [DVec3; 3]) -> f64 {
    let smooth = |from: f64, to: f64, at: f64| {
        let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let own = (b - a).cross(c - a).normalize();
    let own = if own.dot(flat) < 0.0 { own * -1.0 } else { own };
    // (Towards the sides of a picture pixels are smaller, by the cosine.)
    let wide = far * 2.0 * (0.5 * view.camera.fov_y).tan() / f64::from(view.height) * way.dot(view.camera.forward());
    let real = (1.0 - smooth(200.0, 800.0, wide)) * smooth(0.05, 0.15, own.dot(flat));
    let up = (flat * (1.0 - real) + own * real).normalize();
    let [flat, slope] = [flat, up].map(|up| up.dot(view.sun_dir).max(0.0));
    let as_flat = (1.0 - real).max(0.15);
    slope * (1.0 - as_flat) + flat * as_flat
}

/// From unit space, where the ellipsoid is a sphere, to a place on it in metres.
fn from_unit(s: DVec3) -> DVec3 {
    let s = s.normalize();
    DVec3::new(s.x * WGS84_A, s.y * WGS84_A, s.z * atlas_geo::WGS84_B)
}
