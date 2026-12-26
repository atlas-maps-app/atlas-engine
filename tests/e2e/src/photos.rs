//! Photos of the ground, for the tests: photos that they make up, and the tiles that an engine gets of them.

use crate::Rng;
use atlas_assembler::{PhotoAbout, PhotoSources, photos};
use atlas_cover::{Choice, What};
use atlas_engine::{CoverSize, Engine};
use atlas_frame::View;
use atlas_gate::tiff::Plane;
use atlas_geo::cover::{CELLS, Cells, SIDE};
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::{Geodetic, geodetic_to_ecef};
use atlas_math::DVec3;
use std::f64::consts::TAU;

/// Bytes of a tile, as the engine takes them.
pub const BYTES: usize = 4 * Cells::BYTES;

/// What the file that is made up here says of itself.
pub const ABOUT: PhotoAbout<'static> = PhotoAbout { name: "Nowhere", when: "summer of 2023", notice: "© whoever took them" };

/// A file: 20 x 15 km around the Matterhorn in cells of 50 m, with waves about so many metres long.
pub fn file(long: f64) -> Vec<u8> {
    larger_file(long, [400, 300])
}

/// The same with so many cells from west to east and from north to south.
pub fn larger_file(long: f64, [columns, rows]: [usize; 2]) -> Vec<u8> {
    let mut sources = PhotoSources::default();
    let light = |i: usize| {
        let [x, y] = [(i % columns) as f64, (i / columns) as f64].map(|at| at * 50.0 / long);
        [(x + y).sin(), (x - y).cos(), (y + 0.3 * x).sin()].map(|wave| ((0.4 + 0.35 * wave) * 65_534.0) as u16)
    };
    let cells: Vec<[u16; 3]> = (0..columns * rows).map(light).collect();
    sources.add(Plane::Swiss, 50.0, [2_612_000.0, 1_101_000.0], columns, &cells).expect("a picture");
    photos(sources, ABOUT, [80; 2], 4).expect("a file").0
}

/// What a photo shows at a place of the unit sphere: how much of the light the ground gives back, red, green and blue, and how much the photo
/// counts there. On which level a tile is may count too: photos of another time, for a test that wants to know which one is seen.
pub trait Photo: Fn(DVec3, u8) -> ([f64; 3], f64) {}
impl<P: Fn(DVec3, u8) -> ([f64; 3], f64)> Photo for P {}

/// The place on the unit sphere that is straight below or above one: on the ellipsoid, and not on the way to the middle of the Earth.
pub fn under(at: Geodetic) -> DVec3 {
    to_unit(geodetic_to_ecef(Geodetic { height: 0.0, ..at })).normalize()
}

/// Colours that come and go in waves about so long, in units of the Earth's radius, each of the three in other ones.
pub fn waves(seed: u64, long: f64) -> impl Fn(DVec3) -> [f64; 3] {
    let mut rng = Rng(seed);
    let waves = [0; 3].map(|_| [0; 2].map(|_| (rng.direction() * (TAU / (long * rng.range(1.0, 1.6))), rng.range(0.0, TAU))));
    move |at| waves.map(|two| two.iter().map(|(wave, from)| 0.12 * (wave.dot(at) + from).sin()).sum::<f64>() + 0.3)
}

fn srgb(light: f64) -> u8 {
    (crate::reference::srgb_oetf(light.clamp(0.0, 1.0)) * 255.0).round() as u8
}

/// The cells of a tile, each with what is in its middle. (Those of the hem lie beyond its edges, on the same plane.)
pub fn cells_of(tile: Tile, photo: &impl Photo) -> Vec<u8> {
    let place = |at: usize| (at as f64 - 0.5) / CELLS as f64;
    let cell = |at: usize| {
        let ([r, g, b], share) = photo(tile.at(place(at % SIDE), place(at / SIDE)).normalize(), tile.level);
        [srgb(r), srgb(g), srgb(b), (share * 255.0).round() as u8]
    };
    (0..Cells::BYTES).flat_map(cell).collect()
}

/// An engine's tiles of photos, as a program that has a file gives them: what a picture reads and the engine does not have.
pub struct Photos<P> {
    pub photo: P,
    pub choice: Choice,
    /// They are of what is so close to this place, or of the whole Earth.
    area: Option<(DVec3, f64)>,
    /// No coarser tile than of this level has cells.
    first: u8,
    told: Option<u64>,
}

impl<P: Photo> Photos<P> {
    /// So many places, and photos on these levels.
    pub fn new(engine: &mut Engine, places: u32, levels: std::ops::Range<u8>, area: Option<(DVec3, f64)>, photo: P) -> Self {
        engine.set_photos(Some(CoverSize { places, at_once: places })).expect("room for photos");
        Self::over(places, levels, area, photo)
    }

    /// The same for an engine that has room for them already.
    pub fn over(places: u32, levels: std::ops::Range<u8>, area: Option<(DVec3, f64)>, photo: P) -> Self {
        let mut choice = Choice::of_some_places(places as usize, levels.end);
        choice.lie_on(9000.0);
        Self { photo, choice, area, first: levels.start, told: None }
    }

    /// Whether there is something of a tile. (Or of what is close to it.)
    pub fn is_there(&self, tile: Tile) -> bool {
        let middle = tile.at(0.5, 0.5).normalize();
        let reach = (tile.at(0.0, 0.0).normalize() - middle).length().max((tile.at(1.0, 0.0).normalize() - middle).length());
        self.area.is_none_or(|(area, far)| (middle - area).length() <= far + 1.1 * reach)
    }

    pub fn what(&self, tile: Tile) -> What {
        if !self.is_there(tile) {
            return What::Nothing;
        }
        let quarters = (0..4).filter(|i| self.is_there(tile.quarter(*i))).fold(0, |all, i| all | 1 << i);
        What::Some { cells: tile.level >= self.first, quarters }
    }

    /// Has all of it brought along that a picture reads.
    pub fn bring(&mut self, engine: &mut Engine, view: &View) {
        self.bring_up_to(engine, view, u8::MAX);
    }

    /// The same, but nothing that is finer than this level.
    pub fn bring_up_to(&mut self, engine: &mut Engine, view: &View, level: u8) {
        self.choice.look(view);
        loop {
            self.choice.look_again();
            self.choice.rest();
            let missing: Vec<Tile> = self.choice.missing().filter(|tile| tile.level <= level).collect();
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
        if let Some(place) = self.choice.put(tile, self.what(tile)) {
            engine.give_photo(place as u32, &cells_of(tile, &self.photo)).expect("cells for the engine");
        }
    }

    pub fn tell(&mut self, engine: &mut Engine) {
        if self.told != Some(self.choice.changes()) {
            engine.tell_photos(self.choice.table()).expect("a table for the engine");
            self.told = Some(self.choice.changes());
        }
    }
}
