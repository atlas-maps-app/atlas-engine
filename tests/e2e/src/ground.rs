//! What a ground with a surface looks like to an eye in `f64` that walks along the ray of a pixel until it is under the ground. It asks
//! the heights of a file's tiles, and knows no pieces, no walls, no triangles on a screen, no depth and no GPU. What becomes of the
//! heights before they are drawn is a rule that people can read (docs/parts/ground.md), and it is once more here.

use crate::reference::pixel_ray;
use atlas_assembler::{Cutout, heights_of_a_part};
use atlas_frame::View;
use atlas_gate::Heights;
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::heights::{CELLS, Grid, METRE, Room, Steps, finer};
use atlas_geo::{Geodetic, WGS84_A, ecef_to_geodetic, geodetic_to_ecef, ray_ellipsoid, surface_normal};
use atlas_globe::{ALBEDO, ICE_ALBEDO, LAND_ALBEDO, ROCK_ALBEDO};
use atlas_ground::{Ground, Maker, STEP, Surface};
use atlas_math::DVec3;
use std::collections::BTreeMap;

/// What a file of [`rough_degree`] says of itself.
pub const NOTICE: &str = "made up for a test";

/// The file with the heights that ship: one level after another, and [`WHOLE_LEVEL`] is its last.
pub fn whole_globe() -> Vec<u8> {
    std::fs::read(crate::source::root().join("assets/ground.heights")).expect("a file that ships")
}

const WHOLE_LEVEL: u8 = 3;

/// The ground that ships, and finer one out of this file for a part of the Earth.
pub fn with_a_degree(file: &[u8]) -> (Ground, Surface, Globe) {
    let ship = &whole_globe()[..];
    let [whole, finer] = [ship, file].map(|file| Heights::new(file, file.len() as u64, 1 << 20).expect("a file with nothing wrong in it"));
    let (mut maker, mut globe) = (Maker::new(WHOLE_LEVEL), Globe::default());
    for (heights, bytes, levels) in [(&whole, ship, WHOLE_LEVEL..WHOLE_LEVEL + 1), (&finer, file, WHOLE_LEVEL + 1..finer.levels())] {
        let mut way = heights.way(bytes);
        for tile in levels.flat_map(|level| heights.tiles(level)) {
            let grid = way.to(tile).expect("a tile");
            maker.add(tile, grid);
            globe.add(tile, grid);
        }
    }
    let (ground, surface) = maker.finish().expect("some ground");
    (ground, surface, globe)
}

/// A file with the levels 4 and 5 of one degree, whose upper left corner is there. No two places in it that are close to each other are as
/// high, and all of them are 5,000 m high, or 1,500 more or less.
pub fn rough_degree(first: [f64; 2]) -> Vec<u8> {
    let height = |i: usize| 5000.0 + 1500.0 * ((i * 7919 % 1009) as f32 / 504.0 - 1.0);
    degree(Cutout { first, per_degree: [40, 40], columns: 41, heights: (0..41 * 41).map(height).collect() }, 5)
}

/// The same with the levels 4 to 8, down to cells of 300 m, and mountains as they are: small ones on large ones, steep here and gentle there. So
/// a picture has pieces of many levels beside each other.
pub fn degree_of_mountains(first: [f64; 2]) -> Vec<u8> {
    const WIDE: usize = 401;
    // A number from -1 to 1 for each crossing of a grid, and evenly from one to the other.
    let noise = |x: f64, y: f64, grid: u64| {
        let at = |x: f64, y: f64| {
            let mixed = ((x as u64 * 73_856_093) ^ (y as u64 * 19_349_663) ^ (grid * 83_492_791)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            (mixed >> 40) as f64 / f64::from(1 << 23) - 1.0
        };
        let (i, j, u, v) = (x.floor(), y.floor(), x.fract(), y.fract());
        let row = |j: f64| at(i, j) * (1.0 - u) + at(i + 1.0, j) * u;
        row(j) * (1.0 - v) + row(j + 1.0) * v
    };
    let height = |i: usize| {
        let [x, y] = [i % WIDE, i / WIDE].map(|at| at as f64);
        let steep = 0.5 + 0.5 * noise(x / 60.0, y / 60.0, 0);
        let hills = |wide: u64| 12.0 * wide as f64 * noise(x / wide as f64, y / wide as f64, wide);
        (5000.0 + hills(100) + steep * steep * (hills(50) + hills(25) + hills(12) + hills(6) + hills(3))) as f32
    };
    degree(Cutout { first, per_degree: [400, 400], columns: WIDE, heights: (0..WIDE * WIDE).map(height).collect() }, 8)
}

/// The levels 4 to 8 of a degree with one plain at `low` metres in its west, a wall of 55 degrees up to one at `high`, and from there on a slope of a few
/// degrees back down to `low`, which is as high in the east. Every height between the two is there, steep and gentle.
pub fn degree_with_a_wall(first: [f64; 2], low: f64, high: f64) -> Vec<u8> {
    const WIDE: usize = 401;
    let cell = 111_200.0 * (first[1] - 0.5).to_radians().cos() / (WIDE - 1) as f64;
    let height = |i: usize| {
        let x = (i % WIDE) as f64;
        let up = low + (x - 80.0) * cell * 55f64.to_radians().tan();
        up.min(low + (380.0 - x) / 180.0 * (high - low)).clamp(low, high) as f32
    };
    degree(Cutout { first, per_degree: [400, 400], columns: WIDE, heights: (0..WIDE * WIDE).map(height).collect() }, 8)
}

/// The levels from 4 to this one of what a picture has, in the ground that ships.
fn degree(cutout: Cutout, last: u8) -> Vec<u8> {
    let ship = whole_globe();
    let whole = Heights::new(&ship, ship.len() as u64, 1 << 20).expect("a file with nothing wrong in it");
    let mut way = whole.way(&ship);
    let mut around = |s: DVec3| {
        let (tile, [x, y]) = Tile::seen(s, WHOLE_LEVEL);
        way.to(tile).map(|grid| grid.ground(x, y)).map_err(|refused| refused.to_string())
    };
    heights_of_a_part(&cutout, &mut around, [4, last], 1.0, NOTICE).expect("a part").0
}

/// A tile that is so many metres high at its corners: the so manyth from the left, and from below.
pub fn tile_of(height: impl Fn(usize, usize) -> f64) -> Grid {
    // (There is no other way to make one than out of steps from what is expected.)
    struct Told<F>(F);
    impl<F: Fn(usize, usize) -> f64> Steps for Told<F> {
        fn row(&mut self, [x, y]: [usize; 2], expected: &[i32], _: &[u8], steps: &mut [i32]) {
            let apart = if steps.len() == expected.len() { 2 } else { 1 };
            for (i, (step, expected)) in steps.iter_mut().zip(expected).enumerate() {
                *step = (self.0(x + apart * i, y) * f64::from(METRE)).round() as i32 - expected;
            }
        }
    }
    let mut grid = Grid::flat();
    finer(None, 0, 1, &mut Told(height), &mut Room::default(), &mut grid);
    grid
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
    /// How much of the light that falls there the ground gives back. Nothing in the sky.
    pub albedo: [f64; 3],
    /// Where that is on land: how many degrees north, how many metres up, and how many degrees steep.
    pub place: [f64; 3],
    /// How far away it is, in metres.
    pub far: f64,
    /// Which triangle of the ground it is, if it is any.
    pub triangle: Option<(Tile, usize, usize, bool)>,
}

impl Look {
    /// How green the light would be if the same land lay so many metres higher.
    pub fn if_higher(&self, by: f64) -> f64 {
        let [north, metres, steep] = self.place;
        self.light[1] / self.albedo[1] * bare_ground(north, metres + by, steep)[1]
    }
}

/// A triangle of the ground, and how high it is at the place that was asked for.
struct Under {
    height: f64,
    which: (Tile, usize, usize, bool),
    /// Its three corners, and how much each of them has to say there.
    corners: [([i32; 2], f64); 3],
}

/// How high the ground of a level is drawn at a corner, in metres: in steps to the nearest one. Land is at least as high as the middle of
/// the longest side of a triangle is below a round Earth where cells are widest, in whole steps, and water at least 4 m deep.
fn drawn(level: u8, height: i32) -> f64 {
    let side = 2.0 * core::f64::consts::SQRT_2 * WGS84_A / f64::from((CELLS as u32) << level);
    let least = (side * side / (8.0 * WGS84_A) / STEP).ceil() * STEP;
    let nearest = (f64::from(height) / 64.0 / STEP + 0.5).floor() * STEP;
    if height > 0 { nearest.max(least) } else { nearest.clamp(-1024.0, -4.0) }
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
        self.triangle_of(to_unit(geodetic_to_ecef(Geodetic { height: 0.0, ..at })), u8::MAX)
    }

    /// The same, of no finer level than this one.
    fn triangle_of(&self, s: DVec3, finest: u8) -> Under {
        let there = self.levels.iter().filter(|level| **level <= finest).find_map(|level| {
            let (tile, place) = Tile::seen(s, *level);
            Some((tile, place, self.grids.get(&(*level, tile.face, tile.y, tile.x))?))
        });
        let (tile, [x, y], grid) = there.expect("a level for all of the globe");
        let rows = grid.rows();
        let [i, j] = [x, y].map(|at| ((at * CELLS as f64) as usize).min(CELLS - 1));
        let [x, y] = [x * CELLS as f64 - i as f64, y * CELLS as f64 - j as f64];
        let corner = |i: usize, j: usize| drawn(tile.level, rows[j][i]);
        // A cell is cut from its lower left corner to its upper right one.
        let is_right = x > y;
        let third = if is_right { (i + 1, j) } else { (i, j + 1) };
        let at = [(i, j), third, (i + 1, j + 1)];
        let [first, middle, last] = at.map(|(i, j)| corner(i, j));
        let (long, short) = if is_right { (x, y) } else { (y, x) };
        let [a, b, c] = at.map(|(i, j)| [i as i32, j as i32]);
        let corners = [(a, 1.0 - long), (b, long - short), (c, short)];
        Under { height: first + (middle - first) * long + (last - middle) * short, which: (tile, i, j, is_right), corners }
    }

    /// Where a corner of a tile's grid is, in metres from the centre of the Earth, or where it would be if the grid went on beyond the
    /// tile. How high it is there says the tile that is beside it. Where there is none on its level, or only on another
    /// face, it is as much higher than the border of the tile as what is there is higher than itself at that border.
    fn corner(&self, tile: Tile, [i, j]: [i32; 2]) -> DVec3 {
        let cells = CELLS as i32;
        let (whole, [x, y]) = ((cells) << tile.level, [(tile.x as i32) * cells + i, (tile.y as i32) * cells + j]);
        let own = |[i, j]: [i32; 2], tile: Tile| {
            let grid = self.grids.get(&(tile.level, tile.face, tile.y, tile.x))?;
            Some(drawn(tile.level, grid.rows()[j as usize][i as usize]))
        };
        let at = |[i, j]: [i32; 2]| tile.at(f64::from(i) / f64::from(cells), f64::from(j) / f64::from(cells));
        let there = [i, j];
        let is_on_the_face = (0..=whole).contains(&x) && (0..=whole).contains(&y);
        let border = [i.clamp(0, cells), j.clamp(0, cells)];
        let beside = if border == there {
            own(there, tile)
        } else if is_on_the_face {
            let [column, row] = [x / cells, y / cells];
            own([x % cells, y % cells], Tile { x: column as u32, y: row as u32, ..tile })
        } else {
            None
        };
        let height = beside.unwrap_or_else(|| {
            let [out, edge] = [there, border].map(|of| self.triangle_of(at(of), tile.level).height);
            own(border, tile).expect("a tile that is there") + out - edge
        });
        geodetic_to_ecef(Geodetic { height, ..ecef_to_geodetic(from_unit(at(there))) })
    }

    /// Which way is away from the ground at a place on a triangle. At each corner it is across the way from the corner on its left to that
    /// on its right, and across the one from below to above, and between the three it goes evenly from one to the other.
    fn away(&self, under: &Under) -> DVec3 {
        let tile = under.which.0;
        let at = |[i, j]: [i32; 2]| {
            let along = self.corner(tile, [i + 1, j]) - self.corner(tile, [i - 1, j]);
            along.cross(self.corner(tile, [i, j + 1]) - self.corner(tile, [i, j - 1]))
        };
        under.corners.iter().fold(DVec3::new(0.0, 0.0, 0.0), |sum, (corner, part)| sum + at(*corner) * *part).normalize()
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
                let (place, own) = (ecef_to_geodetic(eye + way * t), flat(t));
                let under = self.triangle(place);
                let away = self.away(&under);
                let steep = away.dot(own).clamp(-1.0, 1.0).acos().to_degrees();
                let on = [place.lat.to_degrees(), under.height, steep];
                let albedo = bare_ground(on[0], on[1], on[2]);
                let falls = falls(view, (way, t), own, away);
                Look { seen: Seen::Land, light: lit(albedo, falls), albedo, place: on, far: t, triangle: Some(under.which) }
            }
            (None, Some(t)) => {
                let light = lit(ALBEDO, flat(t).dot(view.sun_dir).max(0.0));
                Look { seen: Seen::Sea, light, albedo: ALBEDO, place: [0.0; 3], far: t, triangle: None }
            }
            (None, None) => Look { seen: Seen::Sky, light: [0.0; 3], albedo: [0.0; 3], place: [0.0; 3], far: f64::MAX, triangle: None },
        }
    }
}

/// Nothing of it up to `from`, all of it from `to` on, and between the two a curve that begins and ends flat.
fn smooth(from: f64, to: f64, at: f64) -> f64 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What the ground is made of at so many degrees north, so many metres up and so many degrees steep: green, rock, snow or something between them.
/// (docs/parts/ground.md#what-it-is-made-of says why.)
pub fn bare_ground(north: f64, metres: f64, steep: f64) -> [f64; 3] {
    let level = steep.to_radians().cos();
    // At the equator 1, and at a pole 0. In the south that comes sooner.
    let warm = (1.0 - if north < 0.0 { 1.3 } else { 1.0 } * north.to_radians().sin().powi(2)).max(0.0);
    let trees = (350.0 + 2250.0 * warm + 4500.0 * warm.powi(2)).min(4400.0);
    let white = (200.0 + 2500.0 * warm + 6750.0 * warm.powi(2)).min(4900.0);
    // (Steepness counts by its cosine, and these are those of 50, 35 and 10 degrees.)
    let gentle = smooth(0.643, 0.819, level);
    let rock = 1.0 - (1.0 - smooth(trees - 350.0, trees + 350.0, metres)).min(gentle);
    let snow = smooth(white - 400.0, white + 400.0, metres) * smooth(0.643, 0.985, level);
    [0, 1, 2].map(|c| (LAND_ALBEDO[c] * (1.0 - rock) + ROCK_ALBEDO[c] * rock) * (1.0 - snow) + ICE_ALBEDO[c] * snow)
}

/// Whether a picture without air has water in a pixel. The sea is more than twice as blue as it is green, and snow a little bluer than green.
pub fn is_sea(light: [f32; 4]) -> bool {
    light[2] > 1.5 * light[1]
}

/// How much of the sun's light the ground gets at the end of a way that is so long: as its own slope does as long as a pixel is no
/// wider than 200 m there, as flat ground does from 800 m on, and between the two something of both. 15% of the light comes from all of
/// the sky, and falls as on flat ground.
fn falls(view: &View, (way, far): (DVec3, f64), flat: DVec3, own: DVec3) -> f64 {
    // (Towards the sides of a picture pixels are smaller, by the cosine.)
    let wide = far * 2.0 * (0.5 * view.camera.fov_y).tan() / f64::from(view.height) * way.dot(view.camera.forward());
    let real = 1.0 - smooth(200.0, 800.0, wide);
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
