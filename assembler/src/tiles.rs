//! A part of an outline or of a line in a tile, drawn as fine as that can show it.

use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{Corner, STEPS};

/// How far a simplified outline may be from the real one, in steps of its tile. A tile is
/// drawn with 724 pixels at most (`PIXELS`), 5.7 steps each.
const TOLERANCE: f64 = 4.0;
/// Rings around less than this are left out, in square steps. That is 0.6 pixels.
pub const SMALLEST: f64 = 19.2;
/// So often a chain is parted where it is farthest from what it becomes, then its parts, and theirs.
/// After that they are halved. (Those of the Earth are done after 27 times at most. One that goes to
/// and fro, farther each time, would lose one corner each time.)
const DEEP: u32 = 200;

/// A place on a face, in steps of the level from its middle.
pub type Point = [f64; 2];

/// Steps from the middle of a face to its edge.
fn half(level: u8) -> f64 {
    f64::from(u32::from(STEPS / 2) << level)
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
