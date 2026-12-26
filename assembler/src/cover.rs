//! What covers the ground, in tiles, out of a map with a class in every cell. `atlas_gate::Cover` reads what is made here.
//!
//! 1. The finest level is taken from the map: a cell gets the class that most of 16 places in it have, and its centre
//!    ([`sample`]).
//! 2. Patches of fewer than [`LEAST`] cells go to what is around them ([`merge`]).
//! 3. Every coarser level is made of the next finer one, as that is after its patches were merged ([`coarser`]). Then its own patches are
//!    merged. A coarser cell gets the class that weighs most in the 4 x 4 finer cells around its middle, but only one that is in it.
//!    So whatever patch there is on a level, there is ground of its class in the same place on the next finer one.
//! 4. How likely a yes is for each question that a tile is told by is learned from some of the tiles ([`learn`]), and all are
//!    packed by that ([`pack`]).
//!
//! What a tile is depends on the map and on nothing else: not on which other tiles are made, nor in which order. Every step looks a
//! little beyond the tile, by [`merge::MARGIN`] cells. So neighbours agree about the hem.
//!
//! Three faces of the cube meet at each of its eight corners, where four would meet anywhere else. A window has nothing in the place
//! of the fourth, for there is nothing. Its two neighbours touch each other there, and patches go from one to the other ([`merge::links`]).

mod kinds;
mod learn;
mod merge;
mod outlines;
mod pack;
mod sample;
mod shapes;

pub(crate) use sample::around;

use atlas_geo::cover::{CELLS, Cells, MAX_LEVELS, SIDE, UNKNOWN};
use atlas_geo::cube::{Tile, axes};
pub use merge::LEAST;
use merge::{MARGIN, WINDOW, links, merged};
pub use shapes::{Extract, Left, Shapes, Within};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A sheet of the map: so many cells of equal degrees each way, cut into square parts as a GeoTIFF is. All sheets of a map are
/// equally large, and lie as if the whole Earth were covered with them from 180 degrees west and the north pole on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sheet {
    /// How many sheets there are to the west of it, and to the north.
    pub place: [u32; 2],
}

/// A map with a class in every cell.
pub struct ClassMap<'a> {
    /// Cells to a degree, both ways.
    pub per_degree: u32,
    /// Cells along a side of a sheet, and of a part. A part at the right or lower end of a sheet has only the cells that are in it.
    pub cells: u32,
    pub side: u32,
    pub sheets: &'a [Sheet],
    /// What there is where no sheet is: [`UNKNOWN`], or water if these are all sheets that there are.
    pub beyond: u8,
    /// Reads a part of a sheet, by the numbers of both: classes row by row, from the north-west on. A part may be asked for again,
    /// and by several threads at once.
    pub part: &'a (dyn Fn(usize, usize) -> Result<Vec<u8>, String> + Sync),
    /// So many threads work on it.
    pub threads: usize,
}

/// What became of a level.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoverLevel {
    /// Tiles that are in the file, those that are of one class and need no block, and the bytes of the others.
    pub tiles: usize,
    pub plain: usize,
    pub bytes: usize,
    /// Cells of each class.
    pub cells: [u64; atlas_geo::cover::CLASSES as usize],
}

/// The classes of a tile without its hem, two in a byte, or the one that all have.
pub(crate) enum Kept {
    All(u8),
    Cells(Vec<u8>),
}

/// The tiles of a level that are made. All others are of the class that there is beyond the sheets, with their hems.
pub(crate) struct Level {
    pub tiles: HashMap<Tile, Kept>,
    pub beyond: u8,
}

impl Kept {
    fn new(cells: &[u8]) -> Self {
        if cells.iter().all(|class| *class == cells[0]) {
            Self::All(cells[0])
        } else {
            Self::Cells(cells.chunks_exact(2).map(|two| two[0] | two[1] << 4).collect())
        }
    }

    fn is_plain(&self) -> bool {
        matches!(self, Self::All(_))
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        match self {
            Self::All(class) => *class,
            Self::Cells(cells) => cells[(y * CELLS + x) / 2] >> (4 * (x % 2)) & 15,
        }
    }
}

/// Which cell of which face it is that is so many cells across and up from the corner of a face with `n` x `n`, if
/// that is up to a face beyond one of its edges. Beyond a corner of the cube there is none.
pub(crate) fn over(face: u8, n: i64, at: [i64; 2]) -> Option<(u8, [i64; 2])> {
    let inside = |i: i64| (0..n).contains(&i);
    let axis = match at.map(inside) {
        [true, true] => return Some((face, at)),
        [false, true] => 0,
        [true, false] => 1,
        _ => return None,
    };
    let on = at[axis] >= n;
    let depth = if on { at[axis] - n } else { -1 - at[axis] };
    let along = at[1 - axis];
    let [across, up, out] = axes(face);
    let beside = 2 * [across, up][axis] as u8 + u8::from(!on);
    // As in `Tile::beside`: along the edge both faces count the same.
    let edge = if face % 2 == 0 { n - 1 - depth } else { depth };
    Some((beside, if axes(beside)[0] == out { [edge, along] } else { [along, edge] }))
}

/// Cells along a side of a face.
pub(crate) fn along(level: u8) -> i64 {
    (CELLS as i64) << level
}

/// The classes of `side` x `side` cells of a face from one on, row by row. Cells beyond its edge are those of the face there, and
/// beyond a corner of the cube nothing is known.
fn window(level: &Level, of: u8, face: u8, [left, below]: [i64; 2], side: usize) -> Vec<u8> {
    let cells = CELLS as i64;
    let mut out = vec![UNKNOWN; side * side];
    let mut last: Option<(Tile, Option<&Kept>)> = None;
    for (y, row) in out.chunks_exact_mut(side).enumerate() {
        for (x, class) in row.iter_mut().enumerate() {
            let Some((face, [column, row])) = over(face, along(of), [left + x as i64, below + y as i64]) else { continue };
            let tile = Tile { level: of, face, x: (column / cells) as u32, y: (row / cells) as u32 };
            let kept = match last {
                Some((before, kept)) if before == tile => kept,
                _ => level.tiles.get(&tile),
            };
            last = Some((tile, kept));
            *class = kept.map_or(level.beyond, |kept| kept.at((column % cells) as usize, (row % cells) as usize));
        }
    }
    out
}

/// Where a tile begins on its face, with so many cells more around it.
fn corner(tile: Tile, around: usize) -> [i64; 2] {
    [tile.x, tile.y].map(|at| i64::from(at) * CELLS as i64 - around as i64)
}

/// The tile with its hem.
fn hemmed(level: &Level, tile: Tile) -> Cells {
    let start = corner(tile, 1);
    let mut classes = window(level, tile.level, tile.face, start, SIDE);
    // Beyond a corner of the cube its own cell there stands once more: whoever draws round borders needs some class.
    for (x, y) in [(0, 0), (CELLS + 1, 0), (0, CELLS + 1), (CELLS + 1, CELLS + 1)] {
        if over(tile.face, along(tile.level), [start[0] + x as i64, start[1] + y as i64]).is_none() {
            classes[y * SIDE + x] = classes[y.clamp(1, CELLS) * SIDE + x.clamp(1, CELLS)];
        }
    }
    Cells::of(&classes).unwrap_or_else(|| Cells::all(UNKNOWN))
}

/// Which of 4 x 4 cells weighs most, but only one of the four in the middle.
fn heaviest(fine: [u8; 16]) -> u8 {
    let mut weights = [0u32; 16];
    for (i, class) in fine.iter().enumerate() {
        let weight = [1, 3, 3, 1][i % 4] * [1, 3, 3, 1][i / 4];
        // If two weigh the same the one of which more is in it counts.
        weights[usize::from(*class)] += weight * 16 + u32::from(weight == 9);
    }
    // If that is the same too, the first one, from the lower left on. (By their numbers woods would grow at the cost of towns.)
    [6, 9, 10].iter().fold(fine[5], |most, i| if weights[usize::from(fine[*i])] > weights[usize::from(most)] { fine[*i] } else { most })
}

/// The window of a tile on the next coarser level, before its patches are merged.
fn coarser(finer: &Level, tile: Tile) -> Vec<u8> {
    // From one cell before those that are in the first one on.
    let (side, level) = (2 * WINDOW + 2, tile.level + 1);
    let start = corner(tile, MARGIN);
    let fine = window(finer, level, tile.face, start.map(|at| 2 * at - 1), side);
    let mut out = Vec::with_capacity(WINDOW * WINDOW);
    for (x, y) in (0..WINDOW).flat_map(|y| (0..WINDOW).map(move |x| (x, y))) {
        let Some((face, cell)) = over(tile.face, along(tile.level), [start[0] + x as i64, start[1] + y as i64]) else {
            out.push(UNKNOWN);
            continue;
        };
        out.push(heaviest(if face == tile.face {
            std::array::from_fn(|i| fine[(2 * y + i / 4) * side + 2 * x + i % 4])
        } else {
            // A cell over an edge of the cube is made as its own face does it. That can count its cells in another order, which
            // matters if two weigh the same, and at a corner of the cube more is around it than this window has.
            let own = window(finer, level, face, cell.map(|at| 2 * at - 1), 4);
            std::array::from_fn(|i| own[i])
        }));
    }
    out
}

/// What lies round the corners of the cube in the window of a tile, if it has some.
fn round_corners(tile: Tile) -> merge::Links {
    let ends = [0, (1 << tile.level) - 1];
    links([0, 1, 2, 3].map(|i| [tile.x, tile.y] == [ends[i % 2], ends[i / 2]]))
}

/// The tile in the middle of a window.
fn middle(window: &[u8]) -> Kept {
    let rows = window.chunks_exact(WINDOW).skip(MARGIN).take(CELLS);
    let cells: Vec<u8> = rows.flat_map(|row| &row[MARGIN..][..CELLS]).copied().collect();
    Kept::new(&cells)
}

/// Does something with each of these, on several threads. What comes out is in the order in which they are.
pub(crate) fn each<I: Sync, T: Send, S>(
    all: &[I],
    threads: usize,
    room: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, &I) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    // So many at a time, so that a thread stays in one place for a while.
    const TOGETHER: usize = 16;
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(all.len().div_ceil(TOGETHER)));
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                let mut room = room();
                loop {
                    let part = next.fetch_add(1, Ordering::Relaxed);
                    let Some(some) = all.chunks(TOGETHER).nth(part) else { return };
                    let made: Result<Vec<T>, String> = some.iter().map(|one| work(&mut room, one)).collect();
                    // Nobody needs the others any more.
                    if made.is_err() {
                        next.fetch_max(all.len(), Ordering::Relaxed);
                    }
                    done.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((part, made));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
    done.sort_by_key(|(part, _)| *part);
    let mut out = Vec::with_capacity(all.len());
    for (_, made) in done {
        out.extend(made?);
    }
    Ok(out)
}

/// All levels from the whole faces to the finest one, which is the last.
fn levels(map: &ClassMap<'_>, count: u8) -> Result<Vec<Level>, String> {
    let sheets = sample::Sheets::new(map)?;
    let finest = count - 1;
    let tiles = sheets.tiles(finest);
    let made = each(
        &tiles,
        map.threads,
        || sheets.reader(),
        |reader, tile| {
            let mut window = reader.window(*tile)?;
            merged(&mut window, &round_corners(*tile));
            Ok(middle(&window))
        },
    )?;
    let beyond = map.beyond;
    // Those that are what there is beyond the sheets anyway need not be there.
    let known = |(_, kept): &(Tile, Kept)| !matches!(kept, Kept::All(class) if *class == beyond);
    let mut tiles: HashMap<Tile, Kept> = tiles.into_iter().zip(made).filter(known).collect();
    // But where that is water some of it has land in its hem. (Where it is unknown nobody asks for more.)
    if beyond != UNKNOWN {
        let beside: HashSet<Tile> = tiles.keys().flat_map(|tile| sample::around(*tile)).collect();
        beside.into_iter().for_each(|tile| _ = tiles.entry(tile).or_insert(Kept::All(beyond)));
    }
    let mut levels = vec![Level { tiles, beyond }];
    for _ in 0..finest {
        let finer = &levels[levels.len() - 1];
        let tiles = in_order(finer.tiles.keys().filter_map(|tile| tile.within()).map(|(tile, _)| tile).collect());
        let made = each(
            &tiles,
            map.threads,
            || (),
            |(), tile| {
                let mut window = coarser(finer, *tile);
                merged(&mut window, &round_corners(*tile));
                Ok(middle(&window))
            },
        )?;
        // At the border of the map one may be of which nothing is known, but something of its quarters is.
        levels.push(Level { tiles: tiles.into_iter().zip(made).collect(), beyond });
    }
    levels.reverse();
    Ok(levels)
}

/// Neighbours one after the other.
pub(crate) fn in_order(tiles: HashSet<Tile>) -> Vec<Tile> {
    let mut tiles: Vec<Tile> = tiles.into_iter().collect();
    tiles.sort_by_key(|tile| tile.number());
    tiles
}

/// Makes the file that the engine reads, with so many levels, and says what became of each. `notice` is whose data it
/// is.
pub fn cover(map: &ClassMap<'_>, count: u8, notice: &str) -> Result<(Vec<u8>, Vec<CoverLevel>), String> {
    if count == 0 || count > MAX_LEVELS {
        return Err(format!("{count} levels, and there can be 1 to {MAX_LEVELS}"));
    }
    if !atlas_gate::is_seen(notice) || notice.len() > atlas_gate::Cover::NOTICE {
        return Err("a text about whose data it is that is none".into());
    }
    let levels = levels(map, count)?;
    if levels[0].tiles.is_empty() {
        return Err("a map on which nothing is known".into());
    }
    let weights = learn::learned(&levels)?;
    pack::file(&levels, &weights, notice, map.threads)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Before patches are merged: afterwards hardly one is left that is wrong as a whole.
    #[test]
    fn a_coarser_cell_has_the_heaviest_class_that_is_in_it() {
        let (whole, side) = (Tile::whole(0), 2 * CELLS);
        // Pieces of one to three cells, of a few classes.
        let mut seed = 20_261_225u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % below
        };
        let mut face = vec![0u8; side * side];
        for y in 0..side {
            for x in 0..side {
                face[y * side + x] = match random(4) {
                    0 if x > 0 => face[y * side + x - 1],
                    1 if y > 0 => face[(y - 1) * side + x],
                    _ => 1 + random(5) as u8,
                };
            }
        }
        let quarter = |i: u32| {
            let (left, below) = (i as usize % 2 * CELLS, i as usize / 2 * CELLS);
            let rows = (below..below + CELLS).flat_map(|y| face[y * side + left..][..CELLS].iter().copied());
            (whole.quarter(i), Kept::new(&rows.collect::<Vec<u8>>()))
        };
        let level = Level { tiles: (0..4).map(quarter).collect(), beyond: UNKNOWN };
        let made = coarser(&level, whole);
        let mut beside = 0;
        for (x, y) in (1..CELLS - 1).flat_map(|y| (1..CELLS - 1).map(move |x| (x, y))) {
            let at = |i: usize, j: usize| face[(2 * y + j - 1) * side + 2 * x + i - 1];
            let heavy = |class: u8| {
                let places = (0..16).filter(|i| at(i % 4, i / 4) == class);
                places.map(|i| [1, 3, 3, 1][i % 4] * [1, 3, 3, 1][i / 4]).sum::<u32>()
            };
            let own = [at(1, 1), at(2, 1), at(1, 2), at(2, 2)];
            let in_it = |class: u8| own.iter().filter(|other| **other == class).count();
            let class = made[(y + MARGIN) * WINDOW + x + MARGIN];
            assert!(own.contains(&class), "({x}, {y}) is {class}, in it are {own:?}");
            for other in own {
                assert!((heavy(class), in_it(class)) >= (heavy(other), in_it(other)), "({x}, {y}) is {class}, and {other} weighs more");
            }
            // The first of those that weigh as much.
            let first = own.iter().position(|other| *other == class).unwrap();
            assert!(own[..first].iter().all(|other| (heavy(*other), in_it(*other)) < (heavy(class), in_it(class))), "({x}, {y})");
            beside += usize::from((1..6).any(|other| heavy(other) > heavy(class)));
        }
        assert!(beside > 50, "only {beside} cells have a heavier class beside them");
    }

    /// What a tile has of its neighbours, before patches are merged, is what these make of it: over an edge of the cube too, and at its corners.
    #[test]
    fn a_coarser_cell_is_the_same_in_every_window() {
        let mut seed = 3u32;
        let mut quarter = |tile: Tile| {
            let mut random = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                seed >> 16
            };
            (tile, Kept::new(&(0..CELLS * CELLS).map(|_| 1 + (random() % 3) as u8).collect::<Vec<u8>>()))
        };
        let quarters = (0..6).flat_map(|face| (0..4).map(move |i| Tile::whole(face).quarter(i)));
        let level = Level { tiles: quarters.map(&mut quarter).collect(), beyond: UNKNOWN };
        let made: Vec<Vec<u8>> = (0..6).map(|face| coarser(&level, Tile::whole(face))).collect();
        let mut nothing = 0;
        for (face, at) in (0..6).flat_map(|face| (0..WINDOW * WINDOW).map(move |at| (face, at))) {
            let place = [at % WINDOW, at / WINDOW].map(|at| at as i64 - MARGIN as i64);
            let there = over(face, CELLS as i64, place).map(|(face, cell)| {
                let [column, row] = cell.map(|at| at as usize + MARGIN);
                made[usize::from(face)][row * WINDOW + column]
            });
            assert_eq!(made[usize::from(face)][at], there.unwrap_or(UNKNOWN), "{face} {place:?}");
            nothing += usize::from(there.is_none());
        }
        assert_eq!(nothing, 6 * 4 * MARGIN * MARGIN);
    }
}
