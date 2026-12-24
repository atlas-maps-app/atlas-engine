//! Ground for the tests of light and shadow on it: heights that a test makes up, the slopes of them that
//! an engine is given, in the way in which an application does it, and an answer to the question how light a
//! place has to be in a picture. That answer knows no cube, no texels, no levels and no GPU: only places
//! in space, in `f64`.

use crate::{Rng, Shot};
use atlas_engine::{Engine, ReliefSize, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, View};
use atlas_gate::Heights;
use atlas_geo::cube::Tile;
use atlas_geo::heights::{CELLS, Grid, METRE, Room, Steps, finer};
use atlas_geo::{WGS84_A, WGS84_B, ecef_to_geodetic, enu_basis, surface_normal};
use atlas_land::Land;
use atlas_math::{DVec3, f16_to_f32};
use atlas_relief::{Slopes, side, tile, tiles};
use std::f64::consts::{FRAC_1_SQRT_2, TAU};
use std::sync::OnceLock;

/// What an engine is given: the slopes of all tiles of so many levels, in the order in which it wants them.
pub struct Relief {
    levels: u8,
    slopes: Vec<Slopes>,
}

impl Relief {
    /// Of ground that has a height at every place on the ellipsoid, in metres, on every level: whatever the test
    /// says.
    pub fn new(levels: u8, height: impl Fn(u8, DVec3) -> f64) -> Self {
        Self::of(levels, |tile| {
            let at = |i: usize| i as f64 / CELLS as f64;
            let place = |column, row| on_the_ground(tile.at(at(column), at(row)));
            let mut grid = Grid::flat();
            let mut told = Told(|column, row| (height(tile.level, place(column, row)) * f64::from(METRE)).round() as i32);
            finer(None, 0, 1, &mut told, &mut Room::default(), &mut grid);
            grid
        })
    }

    fn of(levels: u8, mut ground: impl FnMut(Tile) -> Grid) -> Self {
        let slopes = |n| {
            let mut slopes = Slopes::default();
            slopes.take(tile(n), &ground(tile(n)));
            slopes
        };
        Self { levels, slopes: (0..tiles(levels)).map(slopes).collect() }
    }

    /// Of the ground in a file.
    pub fn of_file(file: &[u8]) -> Self {
        let heights = Heights::new(file, file.len() as u64, 1 << 20).expect("a file with nothing wrong in it");
        let mut way = heights.way(file);
        Self::of(heights.levels(), |tile| way.to(tile).expect("a tile with nothing wrong in it").clone())
    }

    /// The ground that ships.
    pub fn shipped() -> &'static Self {
        static RELIEF: OnceLock<Relief> = OnceLock::new();
        let file = || std::fs::read(crate::source::root().join("assets/ground.heights")).expect("a file that ships");
        RELIEF.get_or_init(|| Self::of_file(&file()))
    }

    pub fn levels(&self) -> u8 {
        self.levels
    }

    /// How many bytes all of its tiles have, their smaller copies included.
    pub fn bytes(&self) -> u64 {
        self.slopes.iter().map(|slopes| slopes.bytes().len() as u64).sum()
    }

    /// What it has for this tile.
    pub fn slopes(&self, tile: Tile) -> &Slopes {
        &self.slopes[tiles(tile.level) as usize + tile.number() as usize]
    }

    /// Gives an engine what it wants until it wants nothing more before its next frame, and says how many
    /// tiles that were.
    pub fn feed(&self, engine: &mut Engine) -> u32 {
        let mut given = 0;
        while let Some(tile) = engine.wanted_slopes() {
            engine.give_slopes(self.slopes(tile)).expect("the slopes that it wants");
            given += 1;
        }
        given
    }

    /// The same for an engine that has nothing of it yet and can take all of it at once: the next frame shows
    /// it.
    pub fn given_to(&self, engine: &mut Engine) {
        engine.set_relief(Some(ReliefSize { levels: self.levels, at_once: u32::MAX })).expect("an image for relief");
        assert_eq!((self.feed(engine), engine.relief()), (tiles(self.levels), side(self.levels)));
    }
}

/// Has every height told, column and row, in 64ths of a metre.
struct Told<F: FnMut(usize, usize) -> i32>(F);

impl<F: FnMut(usize, usize) -> i32> Steps for Told<F> {
    fn row(&mut self, [column, row]: [usize; 2], expected: &[i32], _: &[u8], steps: &mut [i32]) {
        for (i, steps) in steps.iter_mut().enumerate() {
            *steps = self.0(column + 2 * i, row) - expected[i];
        }
    }
}

/// The place on the ellipsoid, in metres, of one on the unit sphere.
fn on_the_ground(unit: DVec3) -> DVec3 {
    unit.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B))
}

/// Built, drawn and read back as an application does it: a picture in scene-linear light of what the engine has,
/// as far as `features` go.
pub fn picture(engine: &mut Engine, view: &View, land: Option<&Land>, features: Features) -> Shot {
    picture_with(engine, view, land, None, features)
}

/// The same with the Moon there, in ECEF metres, if there is one.
pub fn picture_with(engine: &mut Engine, view: &View, land: Option<&Land>, moon: Option<DVec3>, features: Features) -> Shot {
    let mut frame = Frame::new();
    let scene = Scene { land, moon, relief: engine.relief(), ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output: engine.output() }).expect("a frame");
    let stats = engine.render(&frame).expect("a picture");
    let (width, height) = engine.size();
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| f16_to_f32(u16::from_le_bytes([p[i], p[i + 1]])))).collect();
    Shot { width, height, rgba, stats }
}

/// How much brighter a pixel is in the first picture than in the second, as its three colours say it, the least
/// and the most. `None` where the second one is all but black. (Half floats may be cut: they are right to a
/// 1024th.)
pub fn brighter(with: &Shot, without: &Shot, x: u32, y: u32) -> Option<[f64; 2]> {
    const EXACT: f64 = 1.0 / 1024.0;
    let (with, without) = (with.at(x, y), without.at(x, y));
    // (Of the smallest half floats, below 0.00006, not all digits are there.)
    let seen = without[..3].iter().all(|c| *c > 0.0002);
    seen.then(|| {
        let ratios = [0, 1, 2].map(|c| f64::from(with[c]) / f64::from(without[c]));
        // Each of them says: so much, within what it is exact to. All of them are right.
        let least = ratios.iter().fold(0.0f64, |least, ratio| least.max(ratio * (1.0 - 2.0 * EXACT) - EXACT));
        let most = ratios.iter().fold(f64::INFINITY, |most, ratio| most.min(ratio * (1.0 + 2.0 * EXACT) + EXACT));
        [least, most]
    })
}

/// Ground that rises and falls in waves, which go through space in any direction. It is higher than the
/// ground of the Earth, and not steeper.
pub struct Hills(Vec<(DVec3, f64, f64)>);

impl Hills {
    /// From this number of a random series: five waves, each some thousand kilometres long.
    pub fn new(seed: u64) -> Self {
        Self::in_waves(seed, 5, 3.5e6)
    }

    /// The same in so many waves, the higher the fewer they are. The shortest can be so many metres long, and none is
    /// half as long again.
    pub fn in_waves(seed: u64, waves: u32, shortest: f64) -> Self {
        let mut rng = Rng(seed);
        let mut wave = |_| {
            let long = shortest * rng.range(1.0, 1.4);
            (rng.direction() * (TAU / long), rng.range(0.7, 1.0) * 30e3 / f64::from(waves), rng.range(0.0, TAU))
        };
        Self((0..waves).map(&mut wave).collect())
    }

    /// In metres, 30 km at the most.
    pub fn height(&self, at: DVec3) -> f64 {
        self.0.iter().map(|(wave, high, from)| high * (wave.dot(at) + from).sin()).sum()
    }

    /// In which direction it rises most, and by how much on a metre.
    pub fn rises(&self, at: DVec3) -> DVec3 {
        self.0.iter().fold(DVec3::ZERO, |sum, (wave, high, from)| sum + *wave * (high * (wave.dot(at) + from).cos()))
    }

    /// No slope is steeper than the first of these. The second is how much a slope changes on a metre at the
    /// most, and the third how much that does.
    pub fn most(&self) -> [f64; 3] {
        [1, 2, 3].map(|power| self.0.iter().map(|(wave, high, _)| wave.length().powi(power) * high).sum())
    }
}

/// East and north at a place on the ellipsoid.
pub fn east_north(at: DVec3) -> [DVec3; 2] {
    let place = ecef_to_geodetic(at);
    let (east, north, _) = enu_basis(place.lat, place.lon);
    [east, north]
}

/// How much light a place on the ellipsoid gets in a picture, as a part of what it gets if the ground is flat
/// there. It comes as it does on maps, from the upper left of the picture and half way up the sky.
/// `rises`: in which direction the ground rises there, and by how much on a metre; `steeper`: how many
/// times as steep as that it is drawn.
pub fn light(view: &View, at: DVec3, rises: DVec3, steeper: f64) -> f64 {
    light_at(view, at)(rises * steeper)
}

/// The same for a place, whatever way the ground is drawn there.
pub fn light_at(view: &View, at: DVec3) -> impl Fn(DVec3) -> f64 {
    let place = ecef_to_geodetic(at);
    let up = surface_normal(place.lat, place.lon);
    let along_the_ground = move |way: DVec3| way - up * way.dot(up);
    let upper_left = (view.camera.up() - view.camera.right()) * FRAC_1_SQRT_2;
    let to_the_light = along_the_ground(upper_left) + up;
    // What stands upright on ground that rises like this.
    let upright = move |rises| (up - along_the_ground(rises)).normalize();
    move |rises| (to_the_light.dot(upright(rises)) / to_the_light.dot(up)).max(0.0)
}

/// How many times as steep as they are the slopes of land are drawn, as `docs/parts/relief.md` says it: where a pixel is so
/// many metres wide, and a cell of the ground as wide as `cell`.
pub fn steeper(pixel: f64, cell: f64) -> f64 {
    let piece = if pixel < cell { (pixel * cell).sqrt() } else { pixel };
    (piece / 200.0).sqrt().max(1.0)
}

/// How wide the cells are, in metres, of which there are so many along a face: in its middle, where they are
/// widest.
pub fn cell(along_a_face: u32) -> f64 {
    2.0 * WGS84_A / f64::from(along_a_face)
}

/// How wide a pixel is at a place that it shows, in metres, across the line on which it is seen.
pub fn pixel_wide(view: &View, ray: DVec3, at: DVec3) -> f64 {
    let angle = 2.0 * (view.camera.fov_y * 0.5).tan() / f64::from(view.height);
    (at - view.camera.pos).length() * angle / ray.length()
}
