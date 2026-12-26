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
//! There is one level of detail for the whole globe, and finer ones where somebody has them. A picture takes of each place the
//! coarsest piece that is off the finest there by less than anybody would see. Where two levels meet, neighbours do not have the
//! same border, so there a wall hangs down from it. And the ground ends at the ellipsoid: what is lower is not drawn, and a program
//! that wants the ground takes the closer one of this surface and the ellipsoid. `docs/parts/ground.md` has the rest.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod shaders_gen;

use alloc::vec::Vec;
use atlas_frame::{FACE_WORDS, Frame, GroundDraw, MAX_PIECES, NEAR, PIECE_WORDS, PieceDraw, View};
use atlas_geo::cube::{ABOVE, BELOW, FACES, LEFT, RIGHT, Tile, from_face, to_face, to_unit};
use atlas_geo::heights::{CELLS as TILE_CELLS, Grid, METRE};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, ecef_to_geodetic, geodetic_to_ecef, ray_ellipsoid};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// Cells along a side of a piece, and heights.
pub const CELLS: usize = 32;
pub const SIDE: usize = CELLS + 1;
/// Heights are kept in steps of so many metres, and counted from [`ZERO`], which is the ellipsoid. In 16 bits these reach from 1 km
/// below it, which is as good as the bottom of the sea here, up to 15 km.
pub const STEP: f64 = 0.25; // keep in sync with shaders/ground.vert
pub const ZERO: u16 = 4096;
/// The sea is at least so deep, in steps: 4 m. A GPU does not know to a few centimetres how far away something is that is seen from
/// far away and flat along the ground. So a surface at the height of the water would show here and there.
const WATER: i32 = 16;
/// Heights along a side in the GPU's memory: one more beyond each border, for how steep the ground is at the border.
const WIDE: usize = SIDE + 2;
/// Words that the heights of a piece take, two of them in each: row by row from its lower left corner, the first
/// one in the lower half of a word.
pub const WORDS: usize = (WIDE * WIDE).div_ceil(2);
/// Numbers of corners that the triangles of a piece consist of, and those of the walls around it, which come after them.
pub const NUMBERS: usize = 6 * CELLS * CELLS;
pub const WALLS: usize = 4 * 6 * CELLS;
/// Pieces along a side of a tile.
const PIECES: usize = TILE_CELLS / CELLS;
/// From higher up the ground is not drawn: a mountain is no higher than a few pixels then, and there would be more pieces
/// in sight than a frame has room for. In metres over the ellipsoid.
pub const HIGHEST: f64 = 2_000_000.0;
/// So many pixels of the picture the ground may be off the finest there is, if a frame has room for all the pieces that this takes.
/// If not, it is so much more that there is.
const PIXELS: f64 = 1.0;
/// Finer pieces that change nothing by more than so many steps are left out.
const NOTHING: f64 = 2.0;
/// The finest level of tiles that there can be, with cells of 3 m in the middle of a face.
const FINEST: u8 = 15;
/// The sides of a piece in the order in which its walls are.
const SIDES: [u8; 4] = [BELOW, ABOVE, LEFT, RIGHT];
/// So many cells outside of a piece its walls have their feet.
const OUT: f64 = 0.1; // keep in sync with shaders/ground.vert
/// No child.
const NONE: u32 = u32::MAX;

/// Which corners the triangles of every piece consist of, counted row by row: against the clock, seen from above.
/// A cell is cut from its lower left corner to its upper right one, as `Grid::ground` has it.
///
/// Then come those of the walls: below, above, to the left and to the right of it, each seen from outside. The corners at their feet
/// are counted behind all others, side by side, 33 for each, from the left and from below.
pub fn numbers() -> impl Iterator<Item = u16> {
    let ground = (0..CELLS * CELLS).flat_map(|cell| {
        let a = cell / CELLS * SIDE + cell % CELLS;
        let (b, c, d) = (a + 1, a + SIDE, a + SIDE + 1);
        [a, b, d, a, d, c]
    });
    let walls = (0..4 * CELLS).flat_map(|wall| {
        let (side, i) = (wall / CELLS, wall % CELLS);
        let top = |i: usize| [i, CELLS * SIDE + i, i * SIDE, i * SIDE + CELLS][side];
        let foot = |i: usize| SIDE * SIDE + side * SIDE + i;
        // From outside one looks to the right along the lower side and the right one, and to the left along the others.
        let [a, b] = if side == 0 || side == 3 { [i, i + 1] } else { [i + 1, i] };
        [foot(a), foot(b), top(b), foot(a), top(b), top(a)]
    });
    ground.chain(walls).map(|corner| corner as u16)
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

    /// So many bytes a GPU has to be able to read at once for it: all of [`words`](Self::words), and behind them [`numbers`], two in a word.
    pub fn bytes(&self) -> u64 {
        4 * (self.words.len() + numbers().count().div_ceil(2)) as u64
    }

    /// Other heights have another one.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// One of the numbers of a piece, in the order of [`Raw::wide`], and then how far its walls go down. In steps.
    fn told(&self, piece: usize, number: usize) -> f64 {
        let two = self.words.get(piece * WORDS + number / 2).copied().unwrap_or(0);
        f64::from(two >> (16 * (number % 2)) & 0xffff)
    }

    /// How high a corner of a piece is over the ellipsoid, and how far its walls go down. In steps.
    fn corner(&self, piece: usize, i: usize, j: usize) -> f64 {
        self.told(piece, (j + 1) * WIDE + i + 1) - f64::from(ZERO)
    }

    fn walls(&self, piece: usize) -> f64 {
        self.told(piece, WIDE * WIDE)
    }

    /// The highest place of a piece and its walls in a rectangle, which is counted in its cells from its lower left corner. In steps. The
    /// highest place of a triangle that a rectangle cuts is on a corner of what is left of it.
    fn highest(&self, piece: usize, [low, high]: [[f64; 2]; 2]) -> f64 {
        const LAST: f64 = CELLS as f64;
        let at = |at: [f64; 2]| between_corners(at.map(|at| at / LAST), |i, j| self.corner(piece, i, j));
        let mut highest = f64::MIN;
        let ([left, below], [right, above]) = (low.map(|at| at.max(0.0)), high.map(|at| at.min(LAST)));
        if left <= right && below <= above {
            let cells = |from: f64, to: f64| (from as usize).min(CELLS - 1)..=(to as usize).min(CELLS - 1);
            for j in cells(below, above) {
                for i in cells(left, right) {
                    let [x, y] = [i as f64, j as f64];
                    let ([x0, x1], [y0, y1]) = ([left.max(x), right.min(x + 1.0)], [below.max(y), above.min(y + 1.0)]);
                    // (And where the line between its two triangles goes in and out.)
                    let (first, last) = ((x0 - x).max(y0 - y), (x1 - x).min(y1 - y));
                    for place in [[x0, y0], [x1, y0], [x0, y1], [x1, y1]] {
                        highest = highest.max(at(place));
                    }
                    if first < last {
                        highest = highest.max(at([x + first, y + first])).max(at([x + last, y + last]));
                    }
                }
            }
        }
        // A wall goes down from the border to its feet, and does so evenly.
        let walls = self.walls(piece);
        if walls > 0.0 {
            for side in 0..4 {
                let (across, along) = (if side < 2 { 1 } else { 0 }, if side < 2 { 0 } else { 1 });
                let (out, reaches) = if side % 2 == 0 { (-high[across], -low[across]) } else { (low[across] - LAST, high[across] - LAST) };
                if out > OUT || reaches < 0.0 {
                    continue;
                }
                // (In its first and last cell it leans outside on this way, too, by as much as it does on the other.)
                let lean = reaches.min(OUT);
                let from = if low[along] > LAST - 1.0 { (low[along] - lean).max(LAST - 1.0) } else { low[along].max(0.0) };
                let to = if high[along] < 1.0 { (high[along] + lean).min(1.0) } else { high[along].min(LAST) };
                if from > LAST || to < 0.0 {
                    continue;
                }
                let border = |along: f64| at([[along, 0.0], [along, LAST], [0.0, along], [LAST, along]][side]);
                let corners = (from as usize + 1..=to as usize).map(|corner| corner as f64);
                let top = corners.chain([from, to]).map(border).fold(f64::MIN, f64::max);
                highest = highest.max(top - walls * out.max(0.0) / OUT);
            }
        }
        highest
    }
}

/// So many corners a piece has on the ground. Behind them are the feet of its walls.
const FEET: usize = SIDE * SIDE;

/// Where a piece is, and what is around it.
#[derive(Clone, Copy, Debug)]
struct Place {
    /// Pieces along a side of a face are two to the power of this.
    level: u8,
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
    /// How wide it is, as the angle from its middle to its farthest corner, and its highest place, in metres.
    wide: f64,
    highest: f64,
    /// How far its surface is off the finest there is in its place, in metres.
    off: f64,
    /// Its four quarters, or none of them. One that has nothing above the ellipsoid is [`NONE`] for itself.
    finer: Option<[u32; 4]>,
    /// Whether its walls have any height.
    has_walls: bool,
}

/// The ground of the whole globe.
pub struct Ground {
    /// Those of the coarsest level come first.
    places: Vec<Place>,
    coarsest: usize,
    /// The level of the finest pieces. All steps along a face are counted in cells of these.
    finest: u8,
    id: u64,
    /// So many pieces in every picture, for a measurement.
    so_many: Option<usize>,
}

/// Which piece it is: level, face, row and column. In this order they stand in memory.
type Which = (u8, u8, u32, u32);

/// A piece while they are made.
struct Raw {
    which: Which,
    /// In steps, row by row.
    heights: Vec<u16>,
    /// How far its surface is off all that is finer in its place, in steps.
    off: f64,
    has_finer: bool,
    /// How far its walls go down, in steps.
    walls: u16,
    /// The heights one cell beyond its borders: below, above, to the left and to the right of it.
    beyond: [[u16; SIDE]; 4],
}

/// Takes the heights of one tile after the other.
pub struct Maker {
    level: u8,
    pieces: Vec<Raw>,
}

/// A place in unit space on the globe, so many metres over the ellipsoid.
fn metres(s: DVec3, height: f64) -> DVec3 {
    let on_it = s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
    on_it + s.mul_elem(DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B)).normalize() * height
}

/// How far the middle of a straight line as long as a cell is below a round Earth, in steps. (On pieces of this level, where cells
/// are largest. From corner to corner of a cell it is twice as much.)
fn sag(level: u8) -> f64 {
    let cell = 2.0 * WGS84_A / f64::from((CELLS as u32) << level);
    cell * cell / (8.0 * WGS84_A) / STEP
}

impl Raw {
    /// How high its surface is at a place, counted in halves of its cells: in halves of a step.
    fn between(&self, x: usize, y: usize) -> i32 {
        // Every line from corner to corner goes up to the right.
        let at = |x: usize, y: usize| i32::from(self.heights[y * SIDE + x]);
        at(x / 2, y / 2) + at(x.div_ceil(2), y.div_ceil(2))
    }

    /// How far its surface goes down from the border on one side (below, above, left, right) on the first so many cells inside of it, at
    /// most. In steps.
    fn falls(&self, side: usize, cells: f64) -> f64 {
        let fall = |inside: usize, n: usize| i32::from(self.side(side, 0, n)) - i32::from(self.side(side, inside, n));
        let rows = 1..=(cells.ceil() as usize).clamp(1, CELLS);
        let most = rows.flat_map(|inside| (0..SIDE).map(move |n| fall(inside, n))).max().unwrap_or(0);
        // (On the first cell it goes straight down.)
        f64::from(most.max(0)) * cells.min(1.0)
    }

    /// The heights along one of its sides (below, above, left, right), or so many cells inside of it.
    fn side(&self, side: usize, inside: usize, i: usize) -> u16 {
        let [low, high] = [inside, CELLS - inside];
        self.heights[[low * SIDE + i, high * SIDE + i, i * SIDE + low, i * SIDE + high][side]]
    }

    /// How high its surface is at a place on it, in steps. What is beside it is on its border.
    fn surface(&self, s: DVec3) -> f64 {
        let (level, face, y, x) = self.which;
        let q = to_face(face, s);
        let along = f64::from(1u32 << level);
        let at = [(q.x, x), (q.y, y)].map(|(at, from)| ((at / q.z + 1.0) * 0.5 * along - f64::from(from)).clamp(0.0, 1.0));
        between_corners(at, |i, j| f64::from(self.heights[j * SIDE + i]))
    }

    /// From now on its walls go down at least so many steps.
    fn deepen(&mut self, steps: f64) {
        self.walls = self.walls.max(steps.ceil().min(f64::from(u16::MAX)) as u16);
    }

    /// Its heights with those beyond its borders, row by row. (Nobody asks for the corners of that.)
    fn wide(&self) -> impl Iterator<Item = u16> + '_ {
        (0..WIDE * WIDE).map(|i| match (i % WIDE, i / WIDE) {
            (0 | SIDE_BEYOND, 0 | SIDE_BEYOND) => ZERO,
            (x, 0) => self.beyond[0][x - 1],
            (x, SIDE_BEYOND) => self.beyond[1][x - 1],
            (0, y) => self.beyond[2][y - 1],
            (SIDE_BEYOND, y) => self.beyond[3][y - 1],
            (x, y) => self.heights[(y - 1) * SIDE + x - 1],
        })
    }
}

/// How high the surface of a piece is at a place on it, from 0 to 1, if its corners are so high.
fn between_corners(at: [f64; 2], height: impl Fn(usize, usize) -> f64) -> f64 {
    let at = at.map(|at| at * CELLS as f64);
    let [i, j] = at.map(|at| (at as usize).min(CELLS - 1));
    let [x, y] = [at[0] - i as f64, at[1] - j as f64];
    // Each cell is cut from its lower left corner to its upper right one.
    let (first, last) = (height(i, j), height(i + 1, j + 1));
    let (middle, long, short) = if x > y { (height(i + 1, j), x, y) } else { (height(i, j + 1), y, x) };
    first + (middle - first) * long + (last - middle) * short
}

/// The last row and the last column of [`Raw::wide`].
const SIDE_BEYOND: usize = WIDE - 1;

/// Where a piece is among all.
fn find(pieces: &[Raw], which: Which) -> Option<usize> {
    pieces.binary_search_by(|raw| raw.which.cmp(&which)).ok()
}

/// The quarters of a piece: lower left, lower right, upper left, upper right.
fn quarters((level, face, y, x): Which) -> [Which; 4] {
    [0, 1, 2, 3].map(|i| (level + 1, face, 2 * y + (i >> 1), 2 * x + (i & 1)))
}

impl Maker {
    /// For a globe of tiles of this level (15 at most).
    pub fn new(level: u8) -> Self {
        Self { level: level.min(FINEST), pieces: Vec::new() }
    }

    /// Adds what is above the ellipsoid of a tile, once. One of the maker's level is a part of the globe. Finer ones take the
    /// place of a piece of the level before, where all of that is in them. A tile that is coarser, or finer than level 15, or not
    /// on the globe, is left out.
    pub fn add(&mut self, tile: Tile, heights: &Grid) {
        if !(self.level..=FINEST).contains(&tile.level) || tile.face >= FACES || tile.x.max(tile.y) >> tile.level != 0 {
            return;
        }
        let level = tile.level + PIECES.ilog2() as u8;
        for piece in 0..PIECES * PIECES {
            let [left, below] = [piece % PIECES, piece / PIECES].map(|at| at * CELLS);
            // (To the nearest step. Neighbours have the same heights where they touch, and so the same steps.)
            let step = (STEP * f64::from(METRE)) as i32;
            // Between its corners a triangle is flat, and the Earth is not. So low land would be under the ellipsoid there, and that
            // is drawn as water. So land is at least so high: 6 m on the level of the file that ships, and nothing on the finest one.
            let least = (2.0 * sag(level)).ceil() as i32;
            let steps = |i: usize| {
                let height = heights.rows()[below + i / SIDE][left + i % SIDE];
                // (What is land the height itself says, and not the nearest step: that may be 0.)
                let nearest = (height + step / 2).div_euclid(step);
                let height = if height > 0 { nearest.max(least) } else { nearest.min(-WATER) };
                (height + i32::from(ZERO)).clamp(0, i32::from(u16::MAX)) as u16
            };
            let [x, y] = [tile.x * PIECES as u32 + (piece % PIECES) as u32, tile.y * PIECES as u32 + (piece / PIECES) as u32];
            let which = (level, tile.face, y, x);
            self.pieces.push(Raw {
                which,
                heights: (0..SIDE * SIDE).map(steps).collect(),
                off: 0.0,
                has_finer: false,
                walls: 0,
                beyond: [[0; SIDE]; 4],
            });
        }
    }

    /// `None` if nothing is above the ellipsoid.
    pub fn finish(self) -> Option<(Ground, Surface)> {
        let mut pieces = self.pieces;
        pieces.sort_unstable_by_key(|raw| raw.which);
        let coarsest = self.level + PIECES.ilog2() as u8;
        measure(&mut pieces, coarsest);
        build_walls(&mut pieces, coarsest);
        look_beyond(&mut pieces, coarsest);
        // Where nothing is above the ellipsoid the globe itself is drawn.
        pieces.retain(|raw| raw.has_finer || raw.heights.iter().any(|height| *height > ZERO));

        let mut words = Vec::with_capacity(pieces.len() * WORDS);
        let mut places: Vec<Place> = Vec::with_capacity(pieces.len());
        for raw in &pieces {
            // (There is an odd number of heights, and so room for one more number.)
            let mut wide = raw.wide().chain([raw.walls]);
            while let (Some(one), Some(other)) = (wide.next(), wide.next()) {
                words.push(u32::from(one) | u32::from(other) << 16);
            }
            let (level, face, y, x) = raw.which;
            let highest = raw.heights.iter().max().copied().unwrap_or(0).saturating_sub(ZERO);
            // (Under the ellipsoid nothing of it is seen, not even the feet of its walls.)
            let lowest = raw.heights.iter().min().copied().unwrap_or(0).saturating_sub(ZERO).saturating_sub(raw.walls);
            let of_one = |which: Which| find(&pieces, which).map_or(NONE, |at| at as u32);
            places.push(Place {
                off: if raw.has_finer { (raw.off + 2.0 * sag(level)) * STEP } else { 0.0 },
                finer: raw.has_finer.then(|| quarters(raw.which).map(of_one)),
                has_walls: raw.walls > 0,
                ..Place::of(level, face, [x, y], [lowest, highest].map(|steps| f64::from(steps) * STEP))
            });
        }
        // Whoever leaves out a piece leaves out all that is finer in its place, so that has to be in its ball.
        for i in (0..places.len()).rev() {
            for finer in places[i].finer.into_iter().flatten().filter(|finer| *finer != NONE) {
                let finer = places[finer as usize];
                let own = &mut places[i];
                own.reach = own.reach.max((finer.middle - own.middle).length() + finer.reach);
                own.highest = own.highest.max(finer.highest);
                own.beyond = own.over_the_horizon();
            }
        }
        // (FNV-1a, but by whole words. Never 0. Where the pieces are on the globe is a part of it.)
        let there = places.iter().flat_map(|place| [u32::from(place.level) << 8 | u32::from(place.face), place.at[0], place.at[1]]);
        let id = words
            .iter()
            .copied()
            .chain(there)
            .fold(0xcbf2_9ce4_8422_2325u64, |id, word| (id ^ u64::from(word)).wrapping_mul(0x100_0000_01b3))
            .max(1);
        let finest = places.last()?.level;
        let of_the_globe = places.partition_point(|place| place.level == coarsest);
        Some((Ground { places, coarsest: of_the_globe, finest, id, so_many: None }, Surface { words, id }))
    }
}

/// How far each piece is off what is finer in its place, from the finest ones up. What makes no difference goes, and so do those that
/// are in the place of none.
fn measure(pieces: &mut Vec<Raw>, coarsest: u8) {
    for i in (0..pieces.len()).rev() {
        let [Some(a), Some(b), Some(c), Some(d)] = quarters(pieces[i].which).map(|which| find(pieces, which)) else { continue };
        let (mut apart, mut beyond) = (0i32, 0f64);
        for (n, quarter) in [a, b, c, d].into_iter().enumerate() {
            let quarter = &pieces[quarter];
            let [left, below] = [n % 2 * CELLS, n / 2 * CELLS];
            for (at, height) in quarter.heights.iter().enumerate() {
                let surface = pieces[i].between(left + at % SIDE, below + at / SIDE);
                apart = apart.max((surface - 2 * i32::from(*height)).abs());
            }
            beyond = beyond.max(quarter.off);
        }
        let off = 0.5 * f64::from(apart) + beyond;
        pieces[i].has_finer = off > NOTHING;
        pieces[i].off = if off > NOTHING { off } else { 0.0 };
    }
    // From the coarsest ones down: is there one that it is a quarter of, and does that need it?
    let mut is_there = Vec::with_capacity(pieces.len());
    for raw in pieces.iter() {
        let (level, face, y, x) = raw.which;
        let above = if level == coarsest { None } else { Some(find(pieces, (level - 1, face, y / 2, x / 2))) };
        is_there.push(above.is_none_or(|above| above.is_some_and(|above| is_there[above] && pieces[above].has_finer)));
    }
    let mut there = is_there.into_iter();
    pieces.retain(|_| there.next() == Some(true));
}

/// How far walls have to go down. Two pieces of one level have the same heights where they touch. So what is beside a piece on
/// any coarser level has there what the piece of that level has in which it lies, if both end there. From this border to that
/// one a wall has to reach, whichever is the higher one. (And the coarser one is below the round Earth between its corners.)
///
/// Both have one, this piece and the one beside it: whoever stands on the lower ground sees the one of the higher.
///
/// The feet of a wall stand [`OUT`] of a cell outside of its piece. That is so far that the ground beside it can have gone down, and
/// there they have to be under it. If they were right below the border a wall would be a line for whoever looks down along it, and
/// the grid on which a GPU puts corners is enough to leave a hole beside a line.
///
/// Under a corner of a piece the feet of both its walls are in one place, outside both ways. Else there would be a gap between the two.
///
/// Pieces on the edge of a face have walls as well. What is beyond has the same corners there, but each face counts them from a place of
/// its own, and in 32 bits they are a little apart.
///
/// All that is so of tiles out of one file. Where those of another one begin the two may have other heights on their border, on one level too, and
/// there walls go down by as much as they are [`apart`]. (All that is finer than the whole globe has walls: two sides of each piece lie on the border of a coarser one.)
fn build_walls(pieces: &mut [Raw], coarsest: u8) {
    for i in 0..pieces.len() {
        let (level, face, y, x) = pieces[i].which;
        for above in coarsest..level {
            let up = level - above;
            let last = (1u32 << up) - 1;
            let ends = [y & last == 0, y & last == last, x & last == 0, x & last == last];
            let Some(coarse) = find(pieces, (above, face, y >> up, x >> up)).filter(|_| ends.contains(&true)) else { continue };
            for side in (0..4).filter(|side| ends[*side]) {
                let mut most = 0f64;
                let first = (if side < 2 { x } else { y } & last) as usize * CELLS;
                for n in 0..SIDE {
                    let at = (first + n) as f64 / f64::from(1u32 << up);
                    let cell = (at as usize).min(CELLS - 1);
                    let [a, b] = [cell, cell + 1].map(|cell| f64::from(pieces[coarse].side(side, 0, cell)));
                    let surface = a + (b - a) * (at - cell as f64);
                    most = most.max((surface - f64::from(pieces[i].side(side, 0, n))).abs());
                }
                let (other, back) = beside(pieces, (above, face, y >> up, x >> up), side);
                let apart = other.map_or(0.0, |other| apart(&pieces[coarse], &pieces[other], [side, back]));
                let walls = most + apart + sag(above) + 1.0;
                // (So many cells of the one are a cell of the other.)
                let cells = f64::from(1u32 << up);
                let falls = other.map_or(0.0, |other| pieces[other].falls(back, OUT / cells));
                pieces[i].deepen(walls + falls);
                if let Some(other) = other {
                    let falls = pieces[i].falls(side, OUT * cells);
                    pieces[other].deepen(walls + falls);
                }
            }
        }
    }
    let finest = pieces.last().map_or(coarsest, |raw| raw.which.0);
    for i in 0..pieces.len() {
        let which = pieces[i].which;
        let (level, face, ..) = which;
        for side in 0..4 {
            let (other, back) = beside(pieces, which, side);
            let Some(other) = other.filter(|other| pieces[i].walls > 0 || pieces[*other].which.1 != face) else { continue };
            let falls = pieces[other].falls(back, OUT) + apart(&pieces[i], &pieces[other], [side, back]);
            pieces[i].deepen(falls + 1.0);
        }
        if pieces[i].walls > 0 {
            // Under its corners the feet are over what is beside it both ways, whatever level is drawn there.
            for (n, corner) in [0, CELLS, CELLS * SIDE, CELLS * SIDE + CELLS].into_iter().enumerate() {
                let out = OUT / CELLS as f64;
                let [across, up] = [n % 2, n / 2].map(|far| if far == 1 { 1.0 + out } else { -out });
                let foot = Tile { level, face, x: which.3, y: which.2 }.at(across, up);
                let below = (coarsest..=finest).filter_map(|level| {
                    let (at, _) = Tile::seen(foot, level);
                    find(pieces, (level, at.face, at.y, at.x)).map(|there| pieces[there].surface(foot))
                });
                let lowest = below.fold(f64::MAX, f64::min);
                pieces[i].deepen(f64::from(pieces[i].heights[corner]) - lowest + sag(coarsest) + 1.0);
            }
            // As deep as they stand out at least, so that they are no line for whoever looks from the side.
            pieces[i].deepen(OUT * 2.0 * WGS84_A / f64::from((CELLS as u32) << level) / STEP);
        }
    }
}

/// How far apart the heights of two pieces of one level are at most on the border between them, in steps, and which of their sides that is. (All corners there
/// are corners of both. What is rounded is how a place is found over the edge of a face.)
fn apart(one: &Raw, other: &Raw, [side, back]: [usize; 2]) -> f64 {
    let (level, face, y, x) = one.which;
    let there = |n: usize| {
        if other.which.1 == face {
            return f64::from(other.side(back, 0, n));
        }
        let along = n as f64 / CELLS as f64;
        let at = [[along, 0.0], [along, 1.0], [0.0, along], [1.0, along]][side];
        other.surface(Tile { level, face, x, y }.at(at[0], at[1])).round()
    };
    (0..SIDE).map(|n| (f64::from(one.side(side, 0, n)) - there(n)).abs()).fold(0.0, f64::max)
}

/// The piece of the same level beside one, and which of its sides is there: below, above, left or right.
fn beside(pieces: &[Raw], (level, face, y, x): Which, side: usize) -> (Option<usize>, usize) {
    let (beside, back) = Tile { level, face, x, y }.beside(SIDES[side]);
    (find(pieces, (level, beside.face, beside.y, beside.x)), SIDES.iter().position(|side| *side == back).unwrap_or(0))
}

/// How high the ground is one cell beyond each border of a piece. What is beside it on the same face and level has that very corner, and
/// so both have the same slope where they touch. (If it is out of another file, and its border has other heights, only how steep it is counts.) Beyond the edge of a face, and where only something coarser is beside it, it is asked
/// how much higher that is there than at the border: that is as steep as it is there, whatever wall is between the two.
fn look_beyond(pieces: &mut [Raw], coarsest: u8) {
    for i in 0..pieces.len() {
        let (level, face, y, x) = pieces[i].which;
        let tile = Tile { level, face, x, y };
        for side in 0..4 {
            let (beside, _) = tile.beside(SIDES[side]);
            let same = Some(beside).filter(|beside| beside.face == face).and_then(|at| find(pieces, (level, face, at.y, at.x)));
            let mut row = [0; SIDE];
            for (n, beyond) in row.iter_mut().enumerate() {
                if let Some(same) = same {
                    // (What is below it has it on its upper side, and so on.)
                    let [there, border] = [1, 0].map(|inside| i32::from(pieces[same].side(side ^ 1, inside, n)));
                    let own = i32::from(pieces[i].side(side, 0, n));
                    *beyond = (own + there - border).clamp(0, i32::from(u16::MAX)) as u16;
                    continue;
                }
                let place = |out: f64| {
                    let (out, along) = (if side % 2 == 0 { -out } else { 1.0 + out }, n as f64 / CELLS as f64);
                    if side < 2 { tile.at(along, out) } else { tile.at(out, along) }
                };
                let there = place(1.0 / CELLS as f64);
                let one = (coarsest..=level).rev().find_map(|level| {
                    let (at, _) = Tile::seen(there, level);
                    find(pieces, (level, at.face, at.y, at.x))
                });
                // (Where nothing is there is the sea.)
                let more = one.map_or(0.0, |one| pieces[one].surface(there) - pieces[one].surface(place(0.0)));
                *beyond = (f64::from(pieces[i].side(side, 0, n)) + more + 0.5).clamp(0.0, f64::from(u16::MAX)) as u16;
            }
            pieces[i].beyond[side] = row;
        }
    }
}

impl Place {
    /// One whose heights are between these two, with the feet of its walls.
    ///
    /// The ball is no larger than that: who is in it needs the finest there is, and what is beside the picture is drawn if its ball is not. On a mountain
    /// of 4 km a ball that began at the ellipsoid would be 2 km large, though the piece in it is 100 m wide.
    fn of(level: u8, face: u8, at: [u32; 2], [lowest, highest]: [f64; 2]) -> Self {
        let tile = Tile { level, face, x: at[0], y: at[1] };
        let way = tile.at(0.5, 0.5);
        let corners = |out: f64| [[-out, -out], [1.0 + out, -out], [-out, 1.0 + out], [1.0 + out, 1.0 + out]].map(|[x, y]| tile.at(x, y));
        let middle = metres(way, 0.5 * (lowest + highest));
        // No part of a piece is farther from its middle than one of its corners, at the bottom or at the top, and there the feet of its walls stand
        // outside. (A little more, because over the ellipsoid up is not quite away from its centre.)
        let feet = corners(OUT / CELLS as f64);
        let away = |height: f64| feet.iter().map(|s| (metres(*s, height) - middle).length()).fold(0.0, f64::max);
        let wide = corners(0.0).iter().map(|s| (*s - way).length()).fold(0.0, f64::max);
        let wide = 2.0 * (0.5 * wide).asin() + 1e-5;
        let reach = away(lowest).max(away(highest)) * 1.0001;
        let one = Self { level, face, at, middle, reach, way, beyond: [0.0; 2], wide, highest, off: 0.0, finer: None, has_walls: false };
        Self { beyond: one.over_the_horizon(), ..one }
    }

    /// The way from the eye to each corner of the piece, and to the feet of its walls: where `shaders/ground.vert` has them. In metres.
    fn corners(&self, surface: &Surface, piece: usize, eye: DVec3) -> [DVec3; FEET + 4 * SIDE] {
        let tile = Tile { level: self.level, face: self.face, x: self.at[0], y: self.at[1] };
        let walls = surface.walls(piece);
        let there = |x: f64, y: f64, height: f64| metres(tile.at(x / CELLS as f64, y / CELLS as f64), height * STEP) - eye;
        let mut corners = [DVec3::ZERO; FEET + 4 * SIDE];
        for (number, corner) in corners.iter_mut().enumerate() {
            let (i, j) = (number % SIDE, number / SIDE);
            *corner = match j.checked_sub(SIDE) {
                None => there(i as f64, j as f64, surface.corner(piece, i, j)),
                // The foot of a wall: below, above, to the left and to the right. Under a corner it is outside both ways.
                Some(side) => {
                    let [x, y] = if side < 2 { [i, side * CELLS] } else { [(side - 2) * CELLS, i] };
                    let [out, up] = [x, y].map(|at| match at {
                        0 => -OUT,
                        CELLS => CELLS as f64 + OUT,
                        _ => at as f64,
                    });
                    there(out, up, surface.corner(piece, x, y) - walls)
                }
            };
        }
        corners
    }

    /// How far away a ray from the eye meets the triangles of the piece and of its walls, from the side on which they are drawn. In metres.
    fn met(&self, surface: &Surface, piece: usize, eye: DVec3, ray: DVec3) -> f64 {
        let corners = self.corners(surface, piece, eye);
        let mut nearest = f64::INFINITY;
        let mut numbers = numbers().take(if self.has_walls { NUMBERS + WALLS } else { NUMBERS });
        while let (Some(a), Some(b), Some(c)) = (numbers.next(), numbers.next(), numbers.next()) {
            let [a, b, c] = [a, b, c].map(|number| corners[usize::from(number)]);
            // On which side of each of its edges the ray goes by. Two that share an edge have the same number for it but for the sign, so
            // nothing goes through between them.
            if [(a, b), (b, c), (c, a)].iter().all(|(from, to)| ray.dot(from.cross(*to)) <= 0.0) {
                let away = (b - a).cross(c - a);
                let (far, towards) = (away.dot(a), away.dot(ray));
                if towards < 0.0 && far < 0.0 {
                    nearest = nearest.min(far / towards);
                }
            }
        }
        nearest
    }

    /// Cosine and sine of the angle that the horizon may be short of its middle.
    fn over_the_horizon(&self) -> [f64; 2] {
        // Where the Earth is a ball with a radius of 1, a place that is so high goes down so far behind the horizon.
        let behind = (1.0 / (1.0 + self.highest / WGS84_B)).acos();
        let (sin, cos) = (self.wide + behind).sin_cos();
        [cos, sin]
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
    /// How many pixels something is wide that is as wide as it is far away.
    pixels: f64,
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
        let (over, pixels) = (from * (1.0 / far), 0.5 * f64::from(view.height) / upright);
        sides.iter().all(|side| side.is_finite()).then_some(Self { eye: camera.pos, sides, axes, over, horizon, pixels })
    }

    /// Whether some of a piece can be in the picture. (Some of its ball can be, and all of the piece be beside it. Then it is
    /// drawn for nothing.)
    fn has(&self, place: &Place) -> bool {
        let [cos, sin] = place.beyond;
        let to = place.middle - self.eye;
        self.over.dot(place.way) >= self.horizon[0] * cos - self.horizon[1] * sin
            && self.sides.iter().all(|side| side.dot(to) >= -place.reach)
    }

    /// How many pixels a piece may be off the finest ground at the place in its ball that is closest to the viewer.
    fn off(&self, place: &Place) -> f64 {
        let far = (place.middle - self.eye).length() - place.reach;
        if place.off == 0.0 { 0.0 } else { self.pixels * place.off / far.max(NEAR) }
    }

    /// The push constants that all pieces on a face share, in the order of shaders/ground.vert. Here, and in
    /// [`Ground::emit`], the ground is narrowed to `f32`. All lengths are parts of the Earth's radius at the equator,
    /// and all ways are in the axes of the face, so that a step along it changes two numbers of the three.
    ///
    /// Every place is counted from one that is where the viewer is, or as close to that as the face goes, and as high as they are to the
    /// nearest step: how many steps of the grid it is from there, and how many of heights. From that the program works out how far beside the
    /// first place it is, and never how far it is from the centre of the Earth.
    ///
    /// `along` is how many pieces of the finest level are along a side of the face.
    fn face(&self, face: u8, along: u32) -> ([f64; 2], [u32; FACE_WORDS]) {
        let q = to_face(face, self.over);
        // (Seen from the other side of the Earth a face has no such place, and no piece in sight either.)
        let [u, v] = [q.x, q.y].map(|at| (at / q.z.max(0.1)).clamp(-1.0, 1.0));
        let steps = (along as usize * CELLS) as f64;
        let whole = [u, v].map(|at| ((at + 1.0) * 0.5 * steps).floor());
        let part = [0, 1].map(|i| ([u, v][i] + 1.0) * 0.5 * steps - whole[i]);
        // (Counted from the ellipsoid, a corner in front of whoever stands on a mountain would be the difference of two lengths of 4 km.)
        let base = (ecef_to_geodetic(self.eye).height / STEP).round();
        let first = metres(from_face(face, DVec3::new(u, v, 1.0)).normalize(), base * STEP);
        let offset = to_face(face, (first - self.eye) * (1.0 / WGS84_A));
        let [right, down, ahead] = self.axes.map(|axis| to_face(face, axis));
        // How much shorter the Earth is along each axis of the face than at the equator.
        let squash = to_face(face, DVec3::new(1.0, 1.0, WGS84_B / WGS84_A));
        let words = [
            [right.x, right.y, right.z, 2.0 / steps],
            [down.x, down.y, down.z, u],
            [ahead.x, ahead.y, ahead.z, v],
            [offset.x, offset.y, offset.z, base],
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

    /// From now on a picture with some of it has so many pieces, for a measurement of what triangles cost: the first ones that are in
    /// sight, and if there are fewer the same ones again. `None`: as many as there are to see.
    pub fn measure(&mut self, so_many: Option<usize>) {
        self.so_many = so_many;
    }

    /// Goes over the pieces that can be in the picture, of each place the coarsest one that is off by no more than so many pixels.
    fn choose(&self, lens: &Lens, pixels: f64, each: &mut dyn FnMut(usize, &Place)) {
        // (Of each level three wait at the most, and there are fewer than 16.)
        let mut waiting = [NONE; 48];
        for i in 0..self.coarsest {
            let mut count = 1;
            waiting[0] = i as u32;
            while count > 0 {
                count -= 1;
                let at = waiting[count] as usize;
                let Some(place) = self.places.get(at).filter(|place| lens.has(place)) else { continue };
                match place.finer.filter(|_| lens.off(place) > pixels) {
                    Some(finer) => finer.into_iter().filter(|finer| *finer != NONE).for_each(|finer| {
                        waiting[count] = finer;
                        count += 1;
                    }),
                    None => each(at, place),
                }
            }
        }
    }

    /// How many pixels pieces may be off in a picture: so many that a frame has room for all that this takes.
    fn allowed(&self, lens: &Lens) -> f64 {
        let mut pixels = PIXELS;
        // (There is room for all of the coarsest level that can be in sight from `HIGHEST`; a test counts them. So this ends, if not
        // with a frame that has room, then with the coarsest ones.)
        while pixels < 1e6 {
            let mut count = 0;
            self.choose(lens, pixels, &mut |_, _| count += 1);
            if count <= MAX_PIECES {
                break;
            }
            pixels *= 1.25;
        }
        pixels
    }

    /// How high the ground is that a picture shows in a direction, which is a unit vector: in metres over the ellipsoid, and 0 where that is
    /// what it shows, or the sky. It is asked of the triangles that are drawn for this picture, their walls as well, and not of the finest ones that there are.
    ///
    /// (That takes up to a millisecond. It is for a finger that touches the ground, not for every picture.)
    pub fn seen(&self, surface: &Surface, view: &View, direction: DVec3) -> f64 {
        let Some(lens) = Lens::of(view) else { return 0.0 };
        let mut nearest = f64::INFINITY;
        self.choose(&lens, self.allowed(&lens), &mut |piece, place| {
            let to = place.middle - lens.eye;
            let ahead = to.dot(direction);
            let reach = place.reach;
            if (to - direction * ahead).length() <= reach && ahead > -reach && ahead - reach < nearest {
                nearest = nearest.min(place.met(surface, piece, lens.eye, direction));
            }
        });
        let sea = ray_ellipsoid(lens.eye, direction).map_or(f64::INFINITY, |(near, _)| if near > 0.0 { near } else { f64::INFINITY });
        if nearest < sea { ecef_to_geodetic(lens.eye + direction * nearest).height.max(0.0) } else { 0.0 }
    }

    /// The highest place of the ground around one that somebody is close to, up to so many metres beside it: in metres over the
    /// ellipsoid, and never less than 0. It is asked of the finest pieces with their walls: whoever is so close has no other ones in the picture.
    pub fn highest(&self, surface: &Surface, close_to: DVec3, around: f64) -> f64 {
        // (Straight below it, and not towards the centre of the Earth: from 8 km that is 30 m beside it.)
        let below = Geodetic { height: 0.0, ..ecef_to_geodetic(close_to) };
        let s = to_unit(geodetic_to_ecef(below));
        let coarsest = &self.places[..self.coarsest];
        let mut highest = 0f64;
        for face in 0..FACES {
            let q = to_face(face, s);
            let [u, v] = [q.x / q.z, q.y / q.z];
            // (Nothing is on the other side of the Earth. And 30 km beyond the edge of a face nothing of it is close, nor a foot of its walls. This has to
            // come first: a quarter of the way around from the middle of a face a step of a metre is as wide as all of the face.)
            if q.z <= 0.0 || u.abs().max(v.abs()) > 1.01 {
                continue;
            }
            // Along the ground a step on the face is shortest away from its middle.
            let far = 1.01 * around / WGS84_B * (1.0 + u * u + v * v);
            // Where the place and all around it is on a piece of some level, in its cells from its lower left corner.
            let on = |level: u8, at: [u32; 2]| {
                let cells = f64::from(1u32 << level) * CELLS as f64 * 0.5;
                [-far, far].map(|far| {
                    [(u + far + 1.0) * cells - f64::from(at[0]) * CELLS as f64, (v + far + 1.0) * cells - f64::from(at[1]) * CELLS as f64]
                })
            };
            let is_near =
                |[low, high]: [[f64; 2]; 2]| low.iter().all(|low| *low <= CELLS as f64 + OUT) && high.iter().all(|high| *high >= -OUT);
            let Some(level) = coarsest.first().map(|place| place.level) else { return 0.0 };
            let [low, high] = on(level, [0, 0]);
            let last = (1u32 << level) - 1;
            let ends = [0, 1].map(|i| [low[i] - OUT, high[i] + OUT].map(|at| ((at / CELLS as f64).max(0.0) as u32).min(last)));
            for y in ends[1][0]..=ends[1][1] {
                for x in ends[0][0]..=ends[0][1] {
                    let key = |place: &Place| (place.face, place.at[1], place.at[0]);
                    let Ok(first) = coarsest.binary_search_by_key(&(face, y, x), key) else { continue };
                    let mut waiting = [NONE; 48];
                    let mut count = 1;
                    waiting[0] = first as u32;
                    while count > 0 {
                        count -= 1;
                        let piece = waiting[count] as usize;
                        let Some(place) = self.places.get(piece) else { continue };
                        let there = on(place.level, place.at);
                        if !is_near(there) {
                            continue;
                        }
                        let Some(finer) = place.finer else {
                            highest = highest.max(surface.highest(piece, there) * STEP);
                            continue;
                        };
                        for finer in finer.into_iter().filter(|finer| *finer != NONE) {
                            waiting[count] = finer;
                            count += 1;
                        }
                    }
                }
            }
        }
        highest
    }

    /// The highest place of the ground in a part of the Earth with these corners, in the south-west and in the north-east, and in the
    /// pieces around it, of whichever level: in metres over the ellipsoid, and never less than 0. `None`: of the whole Earth.
    pub fn highest_within(&self, corners: Option<[atlas_geo::Place; 2]>) -> f64 {
        // All of the part is in a ball around its middle, with mountains of 10 km and all that a line of the same latitude is longer than it seems.
        // (That is no longer so for a third of the Earth. Then it is all of it.)
        let ball = corners.and_then(|[low, high]| {
            let degrees = |steps: i32| f64::from(steps) / f64::from(atlas_geo::Place::DEGREE);
            let [south, west, north, east] = [low.lat(), low.lon(), high.lat(), high.lon()].map(degrees);
            let east = if east < west { east + 360.0 } else { east };
            let at = |i: i32, j: i32| {
                let [i, j] = [i, j].map(|n| 0.5 * f64::from(n));
                metres(
                    to_unit(geodetic_to_ecef(Geodetic::from_degrees(south + i * (north - south), west + j * (east - west), 0.0)))
                        .normalize(),
                    0.0,
                )
            };
            let middle = at(1, 1);
            let far = (0..9).map(|n| (at(n / 3, n % 3) - middle).length()).fold(0.0, f64::max);
            (north - south).max(east - west).lt(&60.0).then_some((middle, 1.1 * far + 10_000.0))
        });
        let is_there = |place: &&Place| ball.is_none_or(|(middle, far)| (place.middle - middle).length() <= place.reach + far);
        self.places.iter().filter(is_there).map(|place| place.highest).fold(0.0, f64::max)
    }

    /// Adds the pieces to a frame that can be in the picture. Whether there are any. From above [`HIGHEST`] there are none.
    ///
    /// (The one who calls it is compiled to be small. Made a part of that, this would be, too, and take longer.)
    #[inline(never)]
    pub fn emit(&self, frame: &mut Frame, view: &View) -> bool {
        let Some(mut lens) = Lens::of(view) else { return false };
        // A world that is drawn smaller and enlarged has the detail that is seen in the picture, not that of a smaller one: no
        // piece comes or goes because the scale changes.
        lens.pixels /= frame.share();
        let pixels = self.allowed(&lens);
        let mut ground = GroundDraw { id: self.id, ..GroundDraw::EMPTY };
        let faces: [_; FACES as usize] = core::array::from_fn(|face| lens.face(face as u8, 1 << self.finest));
        for (words, (_, face)) in ground.push.iter_mut().zip(&faces) {
            *words = *face;
        }
        let most = self.so_many.unwrap_or(MAX_PIECES);
        self.choose(&lens, pixels, &mut |piece, place| {
            if frame.pieces().len() >= most {
                return;
            }
            let (whole, _) = faces[usize::from(place.face)];
            // (These are whole numbers below 2^24, so nothing is lost.)
            let cell = 1u32 << (self.finest - place.level);
            let from = [0, 1].map(|i| (f64::from(place.at[i] * CELLS as u32 * cell) - whole[i]) as f32);
            let push = [from[0].to_bits(), from[1].to_bits(), (cell as f32).to_bits(), (piece * WORDS) as u32];
            // (If there is no room there are holes.)
            let _ = frame.push_piece(PieceDraw { face: u32::from(place.face), has_walls: place.has_walls, push });
        });
        let seen = frame.pieces().len();
        if seen == 0 {
            return false;
        }
        for i in seen..self.so_many.unwrap_or(0).min(MAX_PIECES) {
            let again = frame.pieces()[i % seen];
            let _ = frame.push_piece(again);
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
