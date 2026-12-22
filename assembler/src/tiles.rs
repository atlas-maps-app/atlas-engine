//! The lines of a face, cut into the tiles of one level and drawn as fine as those can
//! show it.

use crate::faces::Line;
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{Corner, STEPS, along};
use std::collections::HashMap;

/// How far a simplified outline may be from the real one, in steps of its tile. A tile is
/// drawn with 724 pixels at most, 5.7 steps each.
const TOLERANCE: f64 = 4.0;
/// Rings around less than this are left out, in square steps. That is 0.6 pixels.
const SMALLEST: f64 = 19.2;

/// A place on a face, in steps of the level from its middle.
type Point = [f64; 2];

/// The outlines in one tile. A chain that is closed ends where it began.
#[derive(Default)]
pub struct Outlines {
    /// As they are, also those that are too small to be drawn. In steps of the tile.
    real: Vec<Vec<Point>>,
    /// As they are drawn.
    pub chains: Vec<Vec<Corner>>,
}

/// Steps from the middle of a face to its edge.
fn half(level: u8) -> f64 {
    f64::from(STEPS) * 0.5 * f64::from(level).exp2()
}

/// All tiles of a level that have outlines in them.
pub fn cut(lines: &[Line], level: u8) -> HashMap<Tile, Outlines> {
    let half = half(level);
    let mut tiles: HashMap<Tile, Outlines> = HashMap::new();
    for line in lines {
        let points: Vec<Point> = line.points.iter().map(|[x, y]| [x * half, y * half]).collect();
        for (tile, chain) in chains(line.face, level, &points) {
            let outlines = tiles.entry(tile).or_default();
            if line.area * half * half >= SMALLEST {
                outlines.chains.extend(simplified(tile, &chain));
            }
            let origin = [tile.x, tile.y].map(|n| f64::from(n) * f64::from(STEPS) - half);
            outlines.real.push(chain.iter().map(|p| [p[0] - origin[0], p[1] - origin[1]]).collect());
        }
    }
    tiles
}

/// Cuts a line at the borders of tiles.
fn chains(face: u8, level: u8, points: &[Point]) -> Vec<(Tile, Vec<Point>)> {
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

/// A chain with fewer corners, on whole steps of its tile. `None` if nothing is left of it.
fn simplified(tile: Tile, chain: &[Point]) -> Option<Vec<Corner>> {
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
    let mut open = vec![(0, last)];
    if chain[0] == chain[last] {
        // It has no direction before it has a third corner.
        let distance = |i: &usize| (chain[*i][0] - chain[0][0]).hypot(chain[*i][1] - chain[0][1]);
        let far = (0..last).max_by(|i, j| distance(i).total_cmp(&distance(j))).unwrap_or(0);
        keep[far] = true;
        open = vec![(0, far), (far, last)];
    }
    while let Some((from, to)) = open.pop() {
        let (mut worst, mut far) = (tolerance * tolerance, 0);
        for i in from + 1..to {
            let d = distance_squared(chain[i], chain[from], chain[to]);
            if d > worst {
                (worst, far) = (d, i);
            }
        }
        if far != 0 {
            keep[far] = true;
            open.extend([(from, far), (far, to)]);
        }
    }
    (0..chain.len()).filter(|i| keep[*i]).collect()
}

/// From a place to the nearest one between `a` and `b`.
fn distance_squared(p: Point, a: Point, b: Point) -> f64 {
    let (px, py) = (p[0] - a[0], p[1] - a[1]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 { ((px * dx + py * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (px - t * dx, py - t * dy);
    x * x + y * y
}

impl Outlines {
    /// Whether the areas reach the border of the tile where its lower side begins, just
    /// right of the lower left corner, as the outlines tell: the areas are on their left.
    /// `None` if they do not tell.
    pub fn corner_inside(&self) -> Option<bool> {
        // By the first one that ends on the way round the border. What happens at that
        // corner itself comes last.
        let mut ends: Vec<(u32, i32)> = Vec::new();
        for chain in self.chains.iter().filter(|chain| chain.first() != chain.last()) {
            for (corner, turn) in [(chain[0], -1), (chain[chain.len() - 1], 1)] {
                let at = along(corner).expect("a chain ends on the border of its tile");
                ends.push((if at == 0 { 4 * u32::from(STEPS) } else { at }, turn));
            }
        }
        ends.sort_unstable();
        let turn = ends.chunk_by(|a, b| a.0 == b.0).map(|here| here.iter().map(|end| end.1).sum::<i32>()).find(|turn| *turn != 0);
        if let Some(turn) = turn {
            return Some(turn < 0);
        }
        // They end in pairs or not at all, and it is the same all around. From the middle of
        // the steepest edge, where it is known on which side the areas are, to the right:
        // crossing an outline that goes up leads out of them.
        let height = |edge: &[Point; 2]| (edge[1][1] - edge[0][1]).abs();
        let edges = || self.real.iter().flat_map(|chain| chain.windows(2)).map(|two| [two[0], two[1]]);
        let steepest = edges().max_by(|a, b| height(a).total_cmp(&height(b))).filter(|edge| height(edge) > 0.0)?;
        let [x, y] = [0, 1].map(|axis| (steepest[0][axis] + steepest[1][axis]) * 0.5);
        let mut inside = i32::from(steepest[0][1] > steepest[1][1]);
        for edge @ [a, b] in edges() {
            if edge != steepest && (a[1] <= y) != (b[1] <= y) && a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > x {
                inside -= if b[1] > a[1] { 1 } else { -1 };
            }
        }
        // And back round the border, where real outlines may end in pairs.
        let side = f64::from(STEPS);
        let passed = |p: Point| (p[1] == 0.0 && p[0] > 0.0) || (p[0] == side && p[1] <= y);
        for chain in self.real.iter().filter(|chain| chain.first() != chain.last()) {
            inside += i32::from(passed(chain[0])) - i32::from(passed(chain[chain.len() - 1]));
        }
        Some(inside == 1)
    }
}
