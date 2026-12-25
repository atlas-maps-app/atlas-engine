//! The ground as a surface with real heights: which pieces of it a picture needs, and where they belong.
//!
//! [`Maker`] takes the heights of tiles (`atlas_geo::heights`) and makes one block of numbers for the GPU's memory
//! of them ([`Surface`]) and a list of the pieces ([`Ground`]). For every frame [`Ground::emit`] chooses those that can be
//! in the picture. This crate only describes the draws; `atlas_engine` executes them.
//!
//! A piece is a square of 32 x 32 cells of the grid that the heights are on. All pieces have the same triangles, so
//! what is kept of each is nothing but its heights. Where its corners are on the globe the GPU's program
//! works out by itself (`shaders/ground.vert`), in 32 bits, from numbers that are taken off in 64 here.
//!
//! So far there is one level of detail for the whole globe, and the ground ends at the ellipsoid: what is lower is not drawn,
//! and a program that wants the ground takes the closer one of this surface and the ellipsoid.
//! `docs/parts/ground.md` has the rest.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod shaders_gen;

use alloc::vec::Vec;
use atlas_frame::{FACE_WORDS, Frame, GroundDraw, NEAR, PIECE_WORDS, PieceDraw, View};
use atlas_geo::cube::{FACES, Tile, from_face, to_face, to_unit};
use atlas_geo::heights::{CELLS as TILE_CELLS, Grid, METRE};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::f64::consts::SQRT_2;

/// Cells along a side of a piece, and heights.
pub const CELLS: usize = 32;
pub const SIDE: usize = CELLS + 1;
/// Heights are kept in steps of so many metres, and counted from [`ZERO`], which is the ellipsoid. In 16 bits these reach from 1 km
/// below it, which is as good as the bottom of the sea here, up to 15 km.
pub const STEP: f64 = 0.25;
pub const ZERO: u16 = 4096;
/// The sea is at least so deep, in steps: 4 m. A GPU does not know to a few centimetres how far away something is that is seen from
/// far away and flat along the ground. So a surface at the height of the water would show here and there.
const WATER: i32 = 16;
/// Words that the heights of a piece take, two of them in each: row by row from its lower left corner, the first
/// one in the lower half of a word.
pub const WORDS: usize = (SIDE * SIDE).div_ceil(2);
/// Numbers of corners that the triangles of a piece consist of.
pub const NUMBERS: usize = 6 * CELLS * CELLS;
/// Pieces along a side of a tile.
const PIECES: usize = TILE_CELLS / CELLS;
/// From higher up the ground is not drawn: a mountain is no higher than a few pixels then, and there would be more pieces
/// in sight than a frame has room for. In metres over the ellipsoid.
pub const HIGHEST: f64 = 2_000_000.0;

/// Which corners the triangles of every piece consist of, counted row by row: against the clock, seen from above.
/// A cell is cut from its lower left corner to its upper right one, as `Grid::ground` has it.
pub fn numbers() -> impl Iterator<Item = u16> {
    (0..CELLS * CELLS).flat_map(|cell| {
        let a = cell / CELLS * SIDE + cell % CELLS;
        let (b, c, d) = (a + 1, a + SIDE, a + SIDE + 1);
        [a, b, d, a, d, c].map(|corner| corner as u16)
    })
}

/// The heights of all pieces, for the GPU's memory. The engine takes a copy; nothing else needs them.
pub struct Surface {
    words: Vec<u32>,
    id: u64,
}

impl Surface {
    /// [`WORDS`] for each piece.
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// Other heights have another one.
    pub fn id(&self) -> u64 {
        self.id
    }
}

/// Where a piece is, and what is around it.
#[derive(Clone, Copy, Debug)]
struct Place {
    face: u8,
    /// Pieces to the left of it on its face, and below it.
    at: [u32; 2],
    /// The middle of a ball in which all of it is, and how large that is. In metres.
    middle: DVec3,
    reach: f64,
    /// The direction in which its middle is from the centre of the Earth (unit space), and cosine and sine of the angle that
    /// the horizon may be short of it: there the highest place that it may have in the closest of its corners goes down.
    way: DVec3,
    beyond: [f64; 2],
}

/// The ground of the whole globe, at one level of detail.
pub struct Ground {
    /// Pieces along a side of a face.
    along: u32,
    places: Vec<Place>,
    id: u64,
}

/// Takes the heights of one tile after the other.
pub struct Maker {
    level: u8,
    words: Vec<u32>,
    places: Vec<Place>,
}

/// A place in unit space on the globe, so many metres over the ellipsoid.
fn metres(s: DVec3, height: f64) -> DVec3 {
    let on_it = s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
    on_it + s.mul_elem(DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B)).normalize() * height
}

/// How far the Earth is above the longest side of a triangle on pieces of a level, in steps, where that is most.
fn sag(level: u8) -> f64 {
    let side = 2.0 * SQRT_2 * WGS84_A / f64::from((CELLS as u32) << level);
    side * side / (8.0 * WGS84_A) / STEP
}

impl Maker {
    /// For tiles of this level (12 at most).
    pub fn new(level: u8) -> Self {
        Self { level: level.min(12), words: Vec::new(), places: Vec::new() }
    }

    /// Adds what is above the ellipsoid of a tile. Those of the same face should come one after the other. A tile of
    /// another level is left out, and so is a tile that is not there.
    pub fn add(&mut self, tile: Tile, heights: &Grid) {
        if tile.level != self.level || tile.face >= FACES || tile.x.max(tile.y) >> tile.level != 0 {
            return;
        }
        for piece in 0..PIECES * PIECES {
            let [left, below] = [piece % PIECES, piece / PIECES].map(|at| at * CELLS);
            // (To the nearest step. Neighbours have the same heights where they touch, and so the same steps.)
            let step = (STEP * f64::from(METRE)) as i32;
            // Between its corners a triangle is flat, and the Earth is not. So low land would be under the ellipsoid there, and that
            // is drawn as water. So land is at least so high: 6 m on the level of the file that ships.
            let least = sag(tile.level + PIECES.ilog2() as u8).ceil() as i32;
            let steps = |i: usize| {
                let height = heights.rows()[below + i / SIDE][left + i % SIDE];
                let height = match (height + step / 2).div_euclid(step) {
                    land @ 1.. => land.max(least),
                    water => water.min(-WATER),
                };
                (height + i32::from(ZERO)).clamp(0, i32::from(u16::MAX)) as u32
            };
            let highest = (0..SIDE * SIDE).map(steps).max().unwrap_or(0);
            if highest <= u32::from(ZERO) {
                continue;
            }
            let highest = highest - u32::from(ZERO);
            self.words.extend((0..WORDS).map(|word| {
                let second = if 2 * word + 1 < SIDE * SIDE { steps(2 * word + 1) } else { 0 };
                steps(2 * word) | second << 16
            }));
            let at = [tile.x * PIECES as u32 + (piece % PIECES) as u32, tile.y * PIECES as u32 + (piece / PIECES) as u32];
            self.places.push(Place::of(tile.level + PIECES.ilog2() as u8, tile.face, at, f64::from(highest) * STEP));
        }
    }

    /// `None` if nothing is above the ellipsoid.
    pub fn finish(self) -> Option<(Ground, Surface)> {
        let Self { level, words, places } = self;
        // (FNV-1a, but by whole words. Never 0. Where the pieces are on the globe is a part of it.)
        let there = places.iter().flat_map(|place| [u32::from(place.face), place.at[0], place.at[1]]);
        let id = words
            .iter()
            .copied()
            .chain(there)
            .fold(0xcbf2_9ce4_8422_2325u64, |id, word| (id ^ u64::from(word)).wrapping_mul(0x100_0000_01b3))
            .max(1);
        let along = (PIECES as u32) << level;
        (!places.is_empty()).then_some((Ground { along, places, id }, Surface { words, id }))
    }
}

impl Place {
    fn of(level: u8, face: u8, at: [u32; 2], highest: f64) -> Self {
        let tile = Tile { level, face, x: at[0], y: at[1] };
        let way = tile.at(0.5, 0.5);
        let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]].map(|[x, y]| tile.at(x, y));
        let middle = metres(way, 0.5 * highest);
        // No part of a piece is farther from its middle than one of its corners, on the ellipsoid or at the top. (A little
        // more, because over the ellipsoid up is not quite away from its centre.)
        let away = |height: f64| corners.iter().map(|s| (metres(*s, height) - middle).length()).fold(0.0, f64::max);
        let wide = corners.iter().map(|s| (*s - way).length()).fold(0.0, f64::max);
        let wide = 2.0 * (0.5 * wide).asin() + 1e-5;
        // Where the Earth is a ball with a radius of 1, a place that is so high goes down so far behind the horizon.
        let behind = (1.0 / (1.0 + highest / WGS84_B)).acos();
        let (sin, cos) = (wide + behind).sin_cos();
        Self { face, at, middle, reach: away(0.0).max(away(highest)) * 1.0001, way, beyond: [cos, sin] }
    }
}

/// What a picture is seen through: where from, the four sides of it, and the way ahead.
struct Lens {
    eye: DVec3,
    /// The ways that point into the picture from each of its sides, and ahead.
    sides: [DVec3; 5],
    /// The way to its right, down in it and ahead. The first two are so long that at the right and at the lower edge of the
    /// picture something is as far aside as it is ahead.
    axes: [DVec3; 3],
    /// The way to the viewer from the centre of the Earth (unit space), and cosine and sine of the angle from there to the
    /// horizon.
    over: DVec3,
    horizon: [f64; 2],
}

impl Lens {
    /// `None` for a viewer who is higher than [`HIGHEST`], or nowhere.
    fn of(view: &View) -> Option<Self> {
        let camera = &view.camera;
        let from = to_unit(camera.pos);
        let far = from.length();
        // (What is no number is in no range.)
        if !(0.5..1.0 + HIGHEST / WGS84_A).contains(&far) {
            return None;
        }
        let upright = (0.5 * camera.fov_y).tan();
        let across = upright * f64::from(view.width) / f64::from(view.height);
        let ahead = camera.forward();
        let axes = [camera.right() * (1.0 / across), camera.up() * (-1.0 / upright), ahead];
        let sides = [ahead + axes[0], ahead - axes[0], ahead + axes[1], ahead - axes[1], ahead].map(DVec3::normalize);
        let cos = (1.0 / far).min(1.0);
        let horizon = [cos, (1.0 - cos * cos).max(0.0).sqrt()];
        sides.iter().all(|side| side.is_finite()).then_some(Self { eye: camera.pos, sides, axes, over: from * (1.0 / far), horizon })
    }

    /// Whether some of a piece can be in the picture. (Some of its ball can be, and all of the piece be beside it. Then it is
    /// drawn for nothing.)
    fn has(&self, place: &Place) -> bool {
        let [cos, sin] = place.beyond;
        let to = place.middle - self.eye;
        self.over.dot(place.way) >= self.horizon[0] * cos - self.horizon[1] * sin
            && self.sides.iter().all(|side| side.dot(to) >= -place.reach)
    }

    /// The push constants that all pieces on a face share, in the order of shaders/ground.vert. Here, and in
    /// [`Ground::emit`], the ground is narrowed to `f32`. All lengths are parts of the Earth's radius at the equator,
    /// and all ways are in the axes of the face, so that a step along it changes two numbers of the three.
    ///
    /// Every place is counted from one that is under the viewer, or as close to that as the face goes: how many steps of the grid
    /// it is from there. From that the program works out how far beside the first place it is, and never
    /// how far it is from the centre of the Earth.
    fn face(&self, face: u8, along: u32) -> ([f64; 2], [u32; FACE_WORDS]) {
        let q = to_face(face, self.over);
        // (Seen from the other side of the Earth a face has no such place, and no piece in sight either.)
        let [u, v] = [q.x, q.y].map(|at| (at / q.z.max(0.1)).clamp(-1.0, 1.0));
        let steps = (along as usize * CELLS) as f64;
        let whole = [u, v].map(|at| ((at + 1.0) * 0.5 * steps).floor());
        let part = [0, 1].map(|i| ([u, v][i] + 1.0) * 0.5 * steps - whole[i]);
        let under = metres(from_face(face, DVec3::new(u, v, 1.0)).normalize(), 0.0);
        let offset = to_face(face, (under - self.eye) * (1.0 / WGS84_A));
        let [right, down, ahead] = self.axes.map(|axis| to_face(face, axis));
        // How much shorter the Earth is along each axis of the face than at the equator.
        let squash = to_face(face, DVec3::new(1.0, 1.0, WGS84_B / WGS84_A));
        let words = [
            [right.x, right.y, right.z, 2.0 / steps],
            [down.x, down.y, down.z, u],
            [ahead.x, ahead.y, ahead.z, v],
            [offset.x, offset.y, offset.z, STEP / WGS84_A],
            [squash.x.abs(), squash.y.abs(), squash.z.abs(), NEAR / WGS84_A],
        ];
        let mut words = words.iter().flatten().chain(&part).map(|word| (*word as f32).to_bits());
        (whole, core::array::from_fn(|_| words.next().unwrap_or(0)))
    }
}

impl Ground {
    /// How many pieces there are. The engine has the heights of as many.
    pub fn pieces(&self) -> usize {
        self.places.len()
    }

    /// Adds the pieces to a frame that can be in the picture. Whether there are any. From above [`HIGHEST`] there are none.
    ///
    /// (The one who calls it is compiled to be small. Made a part of that, this would be, too, and take longer.)
    #[inline(never)]
    pub fn emit(&self, frame: &mut Frame, view: &View) -> bool {
        let Some(lens) = Lens::of(view) else { return false };
        let mut ground = GroundDraw { id: self.id, ..GroundDraw::EMPTY };
        let faces: [_; FACES as usize] = core::array::from_fn(|face| lens.face(face as u8, self.along));
        for (words, (_, face)) in ground.push.iter_mut().zip(&faces) {
            *words = *face;
        }
        for (piece, place) in self.places.iter().enumerate().filter(|(_, place)| lens.has(place)) {
            let (whole, _) = faces[usize::from(place.face)];
            // (These are whole numbers below 2^24, so nothing is lost.)
            let from = [0, 1].map(|i| (f64::from(place.at[i] * CELLS as u32) - whole[i]) as f32);
            let push = [from[0].to_bits(), from[1].to_bits(), (piece * WORDS) as u32];
            // (There is room for as many as can be in sight from `HIGHEST`; a test counts them.)
            if frame.push_piece(PieceDraw { face: u32::from(place.face), push }).is_err() {
                break;
            }
        }
        if frame.pieces().is_empty() {
            return false;
        }
        frame.ground = ground;
        true
    }
}

/// Whether every number of the pieces of a frame is one, and whether they have their heights among so many words. The engine
/// asks before it does anything, because the driver checks none of this.
pub fn check(ground: &GroundDraw, pieces: &[PieceDraw], words: usize) -> Result<(), &'static str> {
    let mut is_there =
        pieces.iter().map(|piece| (piece.face as usize) < ground.push.len() && piece.push[PIECE_WORDS - 1] as usize + WORDS <= words);
    if !is_there.all(|there| there) {
        return Err("a piece of the ground that is not there");
    }
    let places = pieces.iter().flat_map(|piece| &piece.push[..PIECE_WORDS - 1]);
    if ground.push.iter().flatten().chain(places).any(|word| !f32::from_bits(*word).is_finite()) {
        return Err("ground whose place is no number");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
