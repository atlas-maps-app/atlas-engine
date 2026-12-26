//! What covers the ground, for the tests: a ground that they make up, the tiles that an engine gets of it, and what a picture has to
//! show of it. That is worked out from the rays of [`crate::reference`] and the ground alone: without tiles, levels or cells.

use crate::Rng;
use crate::reference::screen_ray;
use atlas_assembler::{ClassMap, Sheet};
use atlas_cover::{COLOURS, Choice, What};
use atlas_engine::{CoverSize, Engine};
use atlas_frame::View;
use atlas_geo::cover::{CELLS, Cells, SIDE, WATER};
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::ray_ellipsoid;
use atlas_globe::LAND_ALBEDO;
use atlas_math::DVec3;
use std::f64::consts::TAU;

/// What the file that is made up here says of itself.
pub const NOTICE: &str = "© whoever made this up";

/// A file of the whole Earth with three levels: stripes at a slant, and water in the far south.
pub fn stripes(wide: usize) -> Vec<u8> {
    let sheets: Vec<Sheet> = (0..72).map(|n| Sheet { place: [n % 12, n / 12] }).collect();
    let part = |sheet: usize, _: usize| {
        let [west, north] = sheets[sheet].place.map(|n| n as usize * 120);
        let class = |cell: usize| match (west + cell % 120, north + cell / 120) {
            (_, 600..) => WATER,
            (x, y) => 1 + ((x + 2 * y) / wide % 5) as u8,
        };
        Ok((0..120 * 120).map(class).collect())
    };
    let map = ClassMap { per_degree: 4, cells: 120, side: 120, sheets: &sheets, beyond: 0, part: &part, threads: 4 };
    atlas_assembler::cover(&map, 3, NOTICE).expect("a file").0
}

/// Which class there is at a place of the unit sphere.
pub trait Ground: Fn(DVec3) -> u8 {}
impl<G: Fn(DVec3) -> u8> Ground for G {}

/// Patches of these classes, about so wide, in units of the Earth's radius, with borders that are round.
pub fn patches(seed: u64, wide: f64, classes: [u8; 4]) -> impl Ground {
    let mut rng = Rng(seed);
    let mut waves = || [0; 3].map(|_| (rng.direction() * (TAU / (wide * rng.range(1.5, 3.0))), rng.range(0.0, TAU)));
    let fields = [waves(), waves()];
    move |at| {
        let is_high = |waves: &[(DVec3, f64); 3]| waves.iter().map(|(wave, from)| (wave.dot(at) + from).sin()).sum::<f64>() > 0.0;
        classes[usize::from(is_high(&fields[0])) + 2 * usize::from(is_high(&fields[1]))]
    }
}

/// The cells of a tile, each with what is in its middle. (Those of the hem lie beyond its edges, on the same plane.)
pub fn cells_of(tile: Tile, ground: &impl Ground) -> Cells {
    let place = |at: usize| (at as f64 - 0.5) / CELLS as f64;
    let classes: Vec<u8> = (0..Cells::BYTES).map(|at| ground(tile.at(place(at % SIDE), place(at / SIDE)))).collect();
    Cells::of(&classes).expect("classes that there are")
}

/// An engine's tiles of a ground, as a program that has a file gives them: what a picture reads and the engine does not have.
pub struct Covering<G> {
    pub ground: G,
    pub choice: Choice,
    told: Option<u64>,
    /// The tile in each place.
    put: Vec<Option<Tile>>,
}

impl<G: Ground> Covering<G> {
    /// So many places, and a ground known on so many levels.
    pub fn new(engine: &mut Engine, places: u32, levels: u8, ground: G) -> Self {
        engine.set_cover(Some(CoverSize { places, at_once: places })).expect("room for what covers the ground");
        Self::over(ground, places, levels)
    }

    /// The same for an engine that has room for it already.
    pub fn over(ground: G, places: u32, levels: u8) -> Self {
        Self { ground, choice: Choice::new(places as usize, levels), told: None, put: Vec::new() }
    }

    /// Whether a tile was put, and has its place still.
    pub fn is_there(&self, tile: Tile) -> bool {
        self.put.iter().flatten().any(|there| *there == tile)
    }

    /// Has all of it brought along that a picture reads.
    pub fn bring(&mut self, engine: &mut Engine, view: &View) {
        self.choice.look(view);
        loop {
            let missing: Vec<Tile> = self.choice.missing().collect();
            if missing.is_empty() {
                break;
            }
            for tile in missing {
                self.put(engine, tile);
            }
        }
        self.tell(engine);
    }

    pub fn put(&mut self, engine: &mut Engine, tile: Tile) {
        if let Some(place) = self.choice.put(tile, What::Cells) {
            engine.give_cover(place as u32, &cells_of(tile, &self.ground)).expect("cells for the engine");
            self.put.resize(self.put.len().max(place + 1), None);
            self.put[place] = Some(tile);
        }
    }

    pub fn tell(&mut self, engine: &mut Engine) {
        if self.told != Some(self.choice.changes()) {
            engine.tell_cover(self.choice.table()).expect("a table for the engine");
            self.told = Some(self.choice.changes());
        }
    }
}

/// The colour of a class as a part of what land has without cover: how much brighter each of three colours is with it.
pub fn brighter_by(class: u8) -> [f64; 3] {
    let colour = COLOURS[usize::from(class)];
    [0, 1, 2].map(|c| f64::from(colour[c]) / LAND_ALBEDO[c])
}

/// A place on the Earth that a picture shows.
#[derive(Clone, Copy)]
pub struct Spot {
    /// On the unit sphere, on which the cube is.
    pub at: DVec3,
    /// How far a pixel goes there, in units of the Earth's radius, along the ground: across the line of sight and along it.
    pub pixel: [DVec3; 2],
}

/// What is in the middle of a pixel, or as far beside it as `beside` says, in pixels. `None`: no ground.
pub fn spot(view: &View, [x, y]: [f64; 2]) -> Option<Spot> {
    let at = |x: f64, y: f64| {
        let ray = screen_ray(view, x, y);
        let (far, _) = ray_ellipsoid(view.camera.pos, ray).filter(|(far, _)| *far > 0.0)?;
        Some(to_unit(view.camera.pos + ray * far))
    };
    let middle = at(x, y)?;
    Some(Spot { at: middle, pixel: [at(x + 1.0, y)? - middle, at(x, y + 1.0)? - middle] })
}

/// How wide a cell is at a place on a level, in units of the Earth's radius, at the most.
pub fn cell_at(level: f64) -> f64 {
    2.0 / CELLS as f64 / level.exp2()
}
