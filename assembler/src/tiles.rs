//! The lines of a face, cut into the tiles of one level and drawn as fine as those can
//! show it.

use crate::faces::Line;
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{Corner, STEPS, winding};
use std::collections::HashMap;

/// How far a simplified outline may be from the real one, in steps of its tile. A tile is
/// drawn with 724 pixels at most (`PIXELS`), 5.7 steps each.
const TOLERANCE: f64 = 4.0;
/// Rings around less than this are left out, in square steps. That is 0.6 pixels.
pub const SMALLEST: f64 = 19.2;
/// How far a place has to be from every real outline, in steps, to be inside of what is drawn if
/// it is inside of what is real. An outline moves by [`TOLERANCE`] and half a step each way, and
/// nothing in a ring around less than [`SMALLEST`] is farther than 2.5 from that ring.
const CLEAR: f64 = 5.0;
/// So many places of a tile are tried. (If half of it is close to outlines, one in 10^19 has none
/// that is clear.)
pub const PLACES: u32 = 64;

/// So often a chain is parted where it is farthest from what it becomes, then its parts, and theirs.
/// After that they are halved. (Those of the Earth are done after 27 times at most. One that goes to
/// and fro, farther each time, would lose one corner each time.)
const DEEP: u32 = 200;

/// A place on a face, in steps of the level from its middle.
pub type Point = [f64; 2];

/// The outlines in one tile. A chain that is closed ends where it began.
#[derive(Default)]
pub struct Outlines {
    /// All of them as they are, in steps from the middle of the face.
    pub real: Vec<Vec<Point>>,
    /// As they are drawn, without those that are too small.
    pub drawn: Vec<Vec<Corner>>,
}

/// Steps from the middle of a face to its edge.
fn half(level: u8) -> f64 {
    f64::from(u32::from(STEPS / 2) << level)
}

/// How many borders of tiles all lines together pass on a level, give or take one for each: as many
/// as they are long, to the side and up, in tiles.
pub fn borders(lines: &[Line], level: u8) -> f64 {
    in_tiles(lines.iter().map(|line| long(&line.points, level)).sum())
}

/// How long a part of a line on a face is on a level, to the side and up, in steps.
pub fn long(points: &[Point], level: u8) -> f64 {
    let long = |two: &[Point]| (two[0][0] - two[1][0]).abs() + (two[0][1] - two[1][1]).abs();
    points.windows(2).map(long).sum::<f64>() * half(level)
}

/// So many steps, in tiles.
pub fn in_tiles(steps: f64) -> f64 {
    steps / f64::from(STEPS)
}

/// Places on a face, in steps of a level from its middle.
pub fn on_level(points: &[Point], level: u8) -> Vec<Point> {
    let half = half(level);
    points.iter().map(|[x, y]| [x * half, y * half]).collect()
}

/// All tiles of a level that have outlines in them.
pub fn cut(lines: &[Line], level: u8) -> HashMap<Tile, Outlines> {
    let half = half(level);
    let mut tiles: HashMap<Tile, Outlines> = HashMap::new();
    for line in lines {
        for (tile, chain) in chains(line.face, level, &on_level(&line.points, level)) {
            let outlines = tiles.entry(tile).or_default();
            if line.area * half * half >= SMALLEST {
                outlines.drawn.extend(simplified(tile, &chain));
            }
            outlines.real.push(chain);
        }
    }
    tiles
}

/// Cuts a line at the borders of tiles.
pub fn chains(face: u8, level: u8, points: &[Point]) -> Vec<(Tile, Vec<Point>)> {
    let half = half(level);
    let side = f64::from(STEPS);
    let last = (half / side * 2.0) as i64 - 1;
    // Between the two borders where the middle of the piece is. If all of it runs along a
    // border it belongs to the tile on its left, where the area is. `back`: that is the
    // tile before the border.
    let place = |a: f64, b: f64, back: bool| {
        let at = ((a + b) * 0.5 + half) / side;
        let on_border = a == b && at.fract() == 0.0;
        (at.floor() as i64 - i64::from(on_border && back)).clamp(0, last) as u32
    };
    let mut chains: Vec<(Tile, Vec<Point>)> = Vec::new();
    let mut cuts: Vec<(f64, Point)> = Vec::new();
    for two in points.windows(2) {
        let (a, b) = (two[0], two[1]);
        cuts.clear();
        for axis in 0..2 {
            let (from, to) = (a[axis], b[axis]);
            let (low, high) = (from.min(to), from.max(to));
            let mut border = (((low + half) / side).floor() + 1.0) * side - half;
            while border < high {
                let t = (border - from) / (to - from);
                let mut p = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                // Exactly on it, for both tiles.
                p[axis] = border;
                cuts.push((t, p));
                border += side;
            }
        }
        cuts.sort_by(|p, q| p.0.total_cmp(&q.0));
        cuts.push((1.0, b));
        let mut from = a;
        for &(_, to) in &cuts {
            if from == to {
                continue;
            }
            let x = place(from[0], to[0], to[1] > from[1]);
            let y = place(from[1], to[1], to[0] < from[0]);
            let tile = Tile { level, face, x, y };
            match chains.last_mut() {
                Some((same, chain)) if *same == tile => chain.push(to),
                _ => chains.push((tile, vec![from, to])),
            }
            from = to;
        }
    }
    // A closed line began somewhere in a tile: what came first goes on from what comes last.
    if points.first() == points.last() && chains.len() > 1 && chains[0].0 == chains[chains.len() - 1].0 {
        let (tile, mut chain) = chains.pop().expect("two or more");
        chain.extend_from_slice(&chains[0].1[1..]);
        chains[0] = (tile, chain);
    }
    chains
}

/// The step of its tile that is nearest to a place. Two faces that meet round the same
/// number for a place on their edge.
fn corner(tile: Tile, p: Point) -> Corner {
    let half = half(tile.level);
    let step = |p: f64, tile: u32| (p.round() + half - f64::from(tile) * f64::from(STEPS)).clamp(0.0, f64::from(STEPS)) as u16;
    [step(p[0], tile.x), step(p[1], tile.y)]
}

/// A part of a line in a tile, with fewer corners, on whole steps of the tile. `None` if nothing is
/// left of it.
pub fn line(tile: Tile, chain: &[Point]) -> Option<Vec<Corner>> {
    let mut corners: Vec<Corner> = thinned(chain, TOLERANCE).into_iter().map(|i| corner(tile, chain[i])).collect();
    corners.dedup();
    (corners.len() > 1).then_some(corners)
}

/// A chain with fewer corners, on whole steps of its tile. `None` if nothing is left of it.
pub fn simplified(tile: Tile, chain: &[Point]) -> Option<Vec<Corner>> {
    let closed = chain.first() == chain.last();
    let mut tolerance = TOLERANCE;
    loop {
        let mut corners: Vec<Corner> = thinned(chain, tolerance).into_iter().map(|i| corner(tile, chain[i])).collect();
        corners.dedup();
        if !closed {
            // One that ends where it began, by rounding, and has nothing inside is none.
            let empty = corners.len() < 2 || (corners.first() == corners.last() && corners.len() < 4);
            return (!empty).then_some(corners);
        }
        // An island that is large enough to be shown must not become a line.
        if corners.len() >= 4 && twice_area(&corners).abs() > 0.5 * twice_area_of(chain).abs() {
            return Some(corners);
        }
        if tolerance < 0.1 {
            return (corners.len() >= 4).then_some(corners);
        }
        tolerance *= 0.5;
    }
}

fn twice_area(chain: &[Corner]) -> f64 {
    chain
        .windows(2)
        .map(|two| two[0].map(f64::from))
        .zip(chain.windows(2).map(|two| two[1].map(f64::from)))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum()
}

fn twice_area_of(chain: &[Point]) -> f64 {
    let [x, y] = chain[0];
    chain.windows(2).map(|two| (two[0][0] - x) * (two[1][1] - y) - (two[1][0] - x) * (two[0][1] - y)).sum()
}

/// The corners that are needed for no part of a chain to be farther than `tolerance` from
/// what it becomes (Douglas and Peucker). The first and the last one always are.
fn thinned(chain: &[Point], tolerance: f64) -> Vec<usize> {
    let last = chain.len() - 1;
    let mut keep = vec![false; chain.len()];
    (keep[0], keep[last]) = (true, true);
    let mut open = vec![(0, last, 0)];
    if chain[0] == chain[last] {
        // It has no direction before it has a third corner.
        let squared = |i: &usize| {
            let [x, y] = [0, 1].map(|axis| chain[*i][axis] - chain[0][axis]);
            x * x + y * y
        };
        let far = (0..last).max_by(|i, j| squared(i).total_cmp(&squared(j))).unwrap_or(0);
        keep[far] = true;
        open = vec![(0, far, 0), (far, last, 0)];
    }
    while let Some((from, to, deep)) = open.pop() {
        let (mut worst, mut far) = (tolerance * tolerance, 0);
        for i in from + 1..to {
            let d = distance_squared(chain[i], chain[from], chain[to]);
            if d > worst {
                (worst, far) = (d, i);
            }
        }
        if far != 0 {
            if deep >= DEEP {
                far = (from + to) / 2;
            }
            keep[far] = true;
            open.extend([(from, far, deep + 1), (far, to, deep + 1)]);
        }
    }
    (0..chain.len()).filter(|i| keep[*i]).collect()
}

/// From a place to the nearest one between `a` and `b`.
pub fn distance_squared(p: Point, a: Point, b: Point) -> f64 {
    let (px, py) = (p[0] - a[0], p[1] - a[1]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 { ((px * dx + py * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (px - t * dx, py - t * dy);
    x * x + y * y
}

/// Places in a tile, as parts of its sides, that have nothing to do with each other: the first
/// ones are spread over it as evenly as all of them (by powers of 1 / 1.3247, whose third is as
/// much as one less the second).
pub fn place(i: u32) -> Point {
    [(0.37, 0.754_877_666_246_692_8), (0.61, 0.569_840_290_998_053_3)].map(|(first, next)| (first + f64::from(i) * next).fract())
}

impl Outlines {
    /// Whether the areas reach the border of the tile where its lower side begins, just right of
    /// the lower left corner, as far as they are drawn. `holds` says whether they hold a place on
    /// the map, given in parts of the tile's sides.
    pub fn corner_inside(&self, tile: Tile, holds: impl Fn([f64; 2]) -> bool) -> Result<bool, &'static str> {
        // The map tells what is at a place, the outlines how that differs from the corner. (Poles,
        // and the meridian where maps end, are in the middle of tiles or on their borders.)
        let Some(place) = (0..PLACES).map(place).find(|place| self.clear(tile, *place)) else {
            return Err("outlines everywhere");
        };
        let more = winding(self.drawn.iter().map(Vec::as_slice), false, place.map(|part| part * f64::from(STEPS)));
        match i32::from(holds(place)) - more {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("outlines that do not fit together"),
        }
    }

    /// Whether what is drawn is at a place what the map has there.
    fn clear(&self, tile: Tile, place: Point) -> bool {
        let half = half(tile.level);
        let [x, y] = [(tile.x, place[0]), (tile.y, place[1])].map(|(tile, part)| (f64::from(tile) + part) * f64::from(STEPS) - half);
        self.real.iter().flat_map(|chain| chain.windows(2)).all(|two| distance_squared([x, y], two[0], two[1]) > CLEAR * CLEAR)
    }
}
