//! Light and shadow on the ground: how much it rises to the east and to the north, everywhere on Earth,
//! as an image that the program of the globe reads.
//!
//! The image is on the six faces of a cube. Its texels are the cells of the tiles that the heights of the
//! ground are on ([`atlas_geo::heights`]), in the order that a GPU has them in ([`texel`]). The finest
//! level is the image itself, and each coarser one is its next smaller copy. So the slope in a texel comes
//! from the four heights around it, no texel lies across two cells, and nothing has to be put together
//! from several tiles. Below the whole faces, which are 128 cells wide, there are copies that are smaller
//! still, down to a single texel for a face. For these the ground is the mean of a whole face's cells.
//!
//! A slope is how many metres the ground rises on a metre of way on the ellipsoid. As the ground is never
//! as steep as a wall when a cell is some kilometres wide, and gentle slopes matter most, a texel has the
//! *root* of it: two bytes from -127 to 127, one for the way to the east and one for that to the north.
//! `b * |b| * MOST / 127^2` is the slope again.
//!
//! [`Slopes`] works that out, a tile at a time. [`tile`] says in which order the tiles come, and
//! [`Square`] where each belongs in the image. This crate knows nothing of Vulkan: `atlas_engine` has the
//! image, and `shaders/globe.frag` makes light and shadow of what is in it.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{vec, vec::Vec};
use atlas_geo::cube::{Tile, from_face};
use atlas_geo::heights::{CELLS, Grid, METRE, SIDE};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// What is steeper counts as this. (Of the ground that ships nothing is. The steepest cell has 0.40, under
/// the sea.)
pub const MOST: f64 = 0.5;
/// Bytes of a texel.
pub const TEXEL: usize = 2;
/// Bytes of a tile's texels.
pub const TILE: usize = CELLS * CELLS * TEXEL;
/// Bytes of the smaller copies that come with a whole face: each has a quarter of the texels of the one
/// before, and the last one is a single texel. Behind that are two bytes of nothing, because a copy into an
/// image has to begin at a multiple of four, and so has whatever comes next.
pub const SMALLER: usize = (TILE - TEXEL) / 3 + TEXEL;

/// Texels along each side of a face, in an image that the first `levels` levels of the ground are in.
pub const fn side(levels: u8) -> u32 {
    (CELLS as u32) << (levels - 1)
}

/// How many tiles these have.
pub const fn tiles(levels: u8) -> u32 {
    2 * ((1 << (2 * levels as u32)) - 1)
}

/// The tile that comes as number `n`, from 0 on. Level comes after level, so what is coarse is there
/// first. On each level they are in the order of [`Tile::number`]: the tile that one is a quarter of, which
/// has to be unpacked before it, then mostly is already.
pub const fn tile(mut n: u32) -> Tile {
    let mut level = 0;
    while n >= 6 << (2 * level) {
        n -= 6 << (2 * level);
        level += 1;
    }
    let mut out = Tile { level, face: (n >> (2 * level)) as u8, x: 0, y: 0 };
    let mut digit = 0;
    while digit < level {
        out.x |= (n >> (2 * digit) & 1) << digit;
        out.y |= (n >> (2 * digit + 1) & 1) << digit;
        digit += 1;
    }
    out
}

/// Where a square of `size` x `size` cells is on a face of the image, in texels from the left and from
/// above. `x` and `y` say how many cells of the face are to the left of it and below it. A face has `side`
/// along each side.
///
/// The faces of the cube are numbered as Vulkan numbers them. But there each has its own way to go across and
/// down (section "Cube Map Face Selection" of the specification), and ours go across and up along the axes
/// of space: some are mirrored, others turned as well.
pub const fn texel(face: u8, side: u32, [x, y]: [u32; 2], size: u32) -> [u32; 2] {
    let (right, above) = (side - size - x, side - size - y);
    match face {
        2 => [y, x],
        0 | 5 => [above, right],
        _ => [x, above],
    }
}

/// A square of texels out of a tile: where it is in the bytes of its [`Slopes`], and where it goes in the
/// image, on the face of the tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Square {
    pub offset: usize,
    /// How often the image is halved for the copy that it belongs to.
    pub mip: u32,
    /// Texels to the left of it, and above it.
    pub x: u32,
    pub y: u32,
    /// Its rows, and the texels of a row.
    pub side: u32,
}

/// The squares of a tile, in an image that has `levels` levels in it: one, or with a whole face also those
/// of its smaller copies.
pub fn squares(tile: Tile, levels: u8) -> impl Iterator<Item = Square> {
    let mip = u32::from(levels - 1 - tile.level);
    let copies = if tile.level == 0 { CELLS.ilog2() + 1 } else { 1 };
    let mut offset = 0;
    (0..copies).map(move |copy| {
        let side = (CELLS >> copy) as u32;
        let [x, y] = texel(tile.face, side << tile.level, [tile.x * side, tile.y * side], side);
        let square = Square { offset, mip: mip + copy, x, y, side };
        offset += side as usize * side as usize * TEXEL;
        square
    })
}

/// The slopes of a tile, as they go into the image. Whoever keeps it saves its memory for the next tile.
pub struct Slopes {
    tile: Tile,
    bytes: Vec<u8>,
}

impl Default for Slopes {
    /// Those of a face without heights, with memory for any tile.
    fn default() -> Self {
        Self { tile: Tile::whole(0), bytes: vec![0; TILE + SMALLER] }
    }
}

impl Slopes {
    /// Works them out from the heights of a tile.
    pub fn take(&mut self, tile: Tile, ground: &Grid) {
        self.tile = tile;
        let mut rest = &mut self.bytes[..];
        let mut cells = 1;
        while cells == 1 || tile.level == 0 && cells <= CELLS {
            let (own, next) = rest.split_at_mut(TILE / (cells * cells));
            square(tile, ground, cells, own);
            rest = next;
            cells *= 2;
        }
    }

    pub fn tile(&self) -> Tile {
        self.tile
    }

    /// The texels of its [`squares`], each row by row from above.
    pub fn bytes(&self) -> &[u8] {
        if self.tile.level == 0 { &self.bytes } else { &self.bytes[..TILE] }
    }
}

/// What a texel has for a slope. Here numbers become less exact, and nowhere else in this part: the half
/// of a step is 4 mm in a metre for the steepest slope, and less for gentler ones, as much less as their root is.
fn byte(slope: f64) -> u8 {
    let root = (slope.abs() * (1.0 / MOST)).min(1.0).sqrt();
    (127.0 * root.copysign(slope)).round() as i8 as u8
}

/// The slopes in squares of `cells` x `cells` cells of a tile, texel by texel.
fn square(tile: Tile, ground: &Grid, cells: usize, out: &mut [u8]) {
    let side = CELLS / cells;
    let [across, up, outward] = [DVec3::X, DVec3::Y, DVec3::Z].map(|axis| from_face(tile.face, axis));
    // From the sums below to how much the ground rises on a way that is as long as half of the face is wide. The globe's
    // radius is 1 for both.
    let tiles = (1u32 << tile.level) as f64;
    let scale = tiles * CELLS as f64 / (4 * cells * cells * METRE as usize) as f64 / WGS84_A;
    let middle = |i: usize| (i as f64 + 0.5) / side as f64;
    let mut columns = [0.0; CELLS];
    for (i, u) in columns[..side].iter_mut().enumerate() {
        *u = tile.on_face(middle(i), 0.0)[0];
    }
    for j in 0..side {
        // How much higher the ground is on the right side of each square than on its left side, and on the
        // upper one than on the lower one: means over the side, on which two heights belong to each cell.
        // (Heights are below 2^21, and there are 256 of them at most. So no sum is beyond 2^30.)
        let rows = &ground.rows()[j * cells..=(j + 1) * cells];
        let mut beside = [0; SIDE];
        for two in rows.windows(2) {
            for (sum, (below, above)) in beside.iter_mut().zip(two[0].iter().zip(&two[1])) {
                *sum += below + above;
            }
        }
        let mut higher = [0; SIDE];
        for (sum, (below, above)) in higher.iter_mut().zip(rows[0].iter().zip(&rows[cells])) {
            *sum = above - below;
        }
        let mut rise = [[0.0; 2]; CELLS];
        for (i, rise) in rise[..side].iter_mut().enumerate() {
            let (left, right) = (i * cells, (i + 1) * cells);
            let up: i32 = higher[left..=right].windows(2).map(|two| two[0] + two[1]).sum();
            *rise = [beside[right] - beside[left], up].map(|sum| f64::from(sum) * scale);
        }

        let v = tile.on_face(0.0, middle(j))[1];
        let mut slopes = [[0.0; 2]; CELLS];
        for ((slope, [rise_across, rise_up]), u) in slopes[..side].iter_mut().zip(rise).zip(columns) {
            // Where that is, seen from the middle of the globe, in units of space where that is a ball. And in
            // which direction there the ground rises, and how much. (Farther out in the same direction is the
            // same place. So nothing rises along that.)
            let at = across * u + up * v + outward;
            let most = across * rise_across + up * rise_up - outward * (u * rise_across + v * rise_up);
            // A metre to the east there is in the direction of (-y, x, 0), and one to the north in that of (-x z,
            // -y z, x^2 + y^2) once z is as many times longer as the globe is wider than it is high.
            const WIDER: f64 = WGS84_A / WGS84_B;
            // (At a pole itself, which is the middle of the smallest copy of two faces, no way goes east. There the
            // ground counts as flat.)
            let from_axis = (at.x * at.x + at.y * at.y).max(1e-30);
            let long = from_axis + WIDER * WIDER * at.z * at.z;
            let metre = ((from_axis + at.z * at.z) / (from_axis * long)).sqrt();
            let east = metre * long.sqrt() * (at.x * most.y - at.y * most.x);
            let north = metre * WIDER * (from_axis * most.z - at.z * (at.x * most.x + at.y * most.y));
            *slope = [east, north];
        }
        for (i, slope) in slopes[..side].iter().enumerate() {
            let [x, y] = texel(tile.face, side as u32, [i as u32, j as u32], 1).map(|n| n as usize);
            out[TEXEL * (y * side + x)..][..TEXEL].copy_from_slice(&slope.map(byte));
        }
    }
}
