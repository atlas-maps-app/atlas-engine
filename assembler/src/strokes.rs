//! From lines on a map to strokes in tiles.

use crate::rings::{self, Way, key};
use crate::tiles::{self, Point};
use crate::{BORDERS, faces};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::{Corner, PIXELS};
use atlas_geo::strokes::{Builder, LAST_RANK, Size, Strokes, seen_from};
use atlas_geo::{Lines, Place, WGS84_A};
use std::collections::{BTreeMap, HashMap, HashSet};

/// How a line is drawn. Kinds have the order in which their strokes stand in a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kind {
    /// Not as a whole, but as dashes.
    pub dashed: bool,
    /// From when on it is seen (`atlas_geo::strokes::seen_from`).
    pub rank: u8,
}

/// How long a dash is, in steps, and how far it is from there to the next one. A tile that has finer
/// ones is drawn with 362 to 724 pixels of an ordinary screen, unless it is far away and seen from the
/// side: that is 4 to 8 pixels for the one, and 5 to 10 for the other, of which the ends of the dashes
/// take the width of the line. (If it is a square. Towards the edges of a face it is not, and its steps
/// are shorter on one side than on the other: there a dash has 3 to 10.)
const DASH: f64 = 48.0;
const GAP: f64 = 56.0;
/// All lines together have no more dashes than this. (Those of Natural Earth's borders have 3,224
/// on their last level.)
const DASHES: f64 = 500_000.0;

/// A line on the globe: how it is drawn, and its parts on the faces of the cube.
type OnGlobe = (Kind, Vec<(u8, Vec<Point>)>);
/// What is drawn in a tile: strokes of these kinds, and their corners.
type Drawn = Vec<(Kind, Vec<Corner>)>;

/// Cuts lines into the tiles of so many levels. A tile has finer ones if there is anything of a
/// line in it. `kinds` says for each line how it is drawn, or that it is not.
///
/// In a tile that has finer ones are only those lines that can be seen in it, however large it is
/// drawn before they take its place. On the last level are all, but for what is there no longer than
/// a step.
pub fn strokes(lines: &Lines, kinds: &[Option<Kind>], levels: u8) -> Result<Strokes, String> {
    strokes_seen(lines, kinds, levels, seen_from)
}

/// The same for lines whose ranks say in another way from when on they are seen: roads
/// (`atlas_geo::strokes::road_seen_from`). `seen_from` gives no more for a rank than for the one before it.
pub fn strokes_seen(lines: &Lines, kinds: &[Option<Kind>], levels: u8, seen_from: fn(u8) -> f64) -> Result<Strokes, String> {
    let ways = on_the_globe(lines, kinds)?;
    let last = levels.saturating_sub(1);
    let long = |ways: &mut dyn Iterator<Item = &OnGlobe>| -> f64 {
        ways.flat_map(|(_, parts)| parts).map(|(_, points)| tiles::long(points, last)).sum()
    };
    if tiles::in_tiles(long(&mut ways.iter())) > f64::from(BORDERS) {
        return Err(format!("lines that pass more than {BORDERS} borders of tiles"));
    }
    if long(&mut ways.iter().filter(|(kind, _)| kind.dashed)) / (DASH + GAP) > DASHES {
        return Err(format!("lines of more than {DASHES} dashes"));
    }
    // Level by level: what is drawn in each tile, and all tiles that a line passes.
    let mut drawn: Vec<HashMap<Tile, Drawn>> = (0..levels).map(|level| on_level(&ways, level, level == last, seen_from)).collect();
    let passed: Vec<HashSet<Tile>> = (0..levels).map(|level| passed(&ways, level)).collect();

    let mut pieces: Vec<(bool, Drawn)> = Vec::new();
    let mut now: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    for (level, here) in drawn.iter_mut().enumerate() {
        let mut finer = Vec::new();
        for tile in now {
            let strokes = here.remove(&tile).unwrap_or_default();
            let more = level + 1 < usize::from(levels) && passed[level].contains(&tile);
            if more {
                finer.extend([0, 1, 2, 3].map(|i| tile.quarter(i)));
            }
            pieces.push((more, strokes));
        }
        if let Some((tile, _)) = here.iter().find(|(_, strokes)| !strokes.is_empty()) {
            return Err(format!("a line in {tile:?} that is not in the tile before it"));
        }
        now = finer;
    }
    let all = || pieces.iter().flat_map(|piece| &piece.1);
    let size = Size { pieces: pieces.len(), strokes: all().count(), corners: all().map(|(_, corners)| corners.len()).sum() };
    let mut builder = Builder::new(levels, size)?;
    for (more, strokes) in &pieces {
        for (kind, corners) in strokes {
            corners.iter().try_for_each(|corner| builder.corner(*corner))?;
            if kind.dashed { builder.end_dash(kind.rank)? } else { builder.end_stroke(kind.rank)? }
        }
        builder.end_piece(*more)?;
    }
    Ok(builder.finish()?)
}

/// Those lines that are drawn, joined and on the globe, in the order of their kinds.
fn on_the_globe(lines: &Lines, kinds: &[Option<Kind>]) -> Result<Vec<OnGlobe>, String> {
    if kinds.len() != lines.len() {
        return Err(format!("{} lines, and kinds for {}", lines.len(), kinds.len()));
    }
    let mut courses: BTreeMap<Kind, Vec<&[Place]>> = BTreeMap::new();
    for (i, kind) in kinds.iter().enumerate() {
        let Some(kind) = kind else { continue };
        if kind.rank > LAST_RANK {
            return Err(format!("line {i} has a rank of {}", kind.rank));
        }
        courses.entry(*kind).or_default().extend(lines.courses_of(i));
    }
    let ways: Vec<(Kind, Vec<Way>)> =
        courses.iter().flat_map(|(kind, courses)| joined(courses).into_iter().map(|way| (*kind, way))).collect();
    rings::check(ways.iter().flat_map(|(_, way)| way))?;
    Ok(ways.iter().map(|(kind, way)| (*kind, faces::parts(rings::over_the_globe(way)))).collect())
}

/// All tiles of a level that a line passes.
fn passed(ways: &[OnGlobe], level: u8) -> HashSet<Tile> {
    let parts = ways.iter().flat_map(|(_, parts)| parts);
    parts.flat_map(|(face, points)| tiles::chains(*face, level, &tiles::on_level(points, level))).map(|(tile, _)| tile).collect()
}

/// The strokes in the tiles of a level. After the last one there is nothing finer, however close
/// somebody looks.
fn on_level(ways: &[OnGlobe], level: u8, is_last: bool, seen_from: fn(u8) -> f64) -> HashMap<Tile, Drawn> {
    let mut drawn: HashMap<Tile, Drawn> = HashMap::new();
    for (kind, parts) in ways {
        // How far the line is into a dash and the gap behind it.
        let mut phase = 0.0;
        for (face, points) in parts {
            let points = tiles::on_level(points, level);
            let points = if kind.dashed { dashes(&points, &mut phase) } else { vec![points] };
            for (tile, chain) in points.iter().flat_map(|points| tiles::chains(*face, level, points)) {
                if is_last || seen_from(kind.rank) > least(tile) {
                    drawn.entry(tile).or_default().extend(tiles::line(tile, &chain).map(|corners| (*kind, corners)));
                }
            }
        }
    }
    drawn
}

/// The least that a pixel shows in a tile, in metres: when the tile is as large as it is ever drawn
/// while there are finer ones. (By a hundredth less, for the Earth is not quite a ball.)
pub fn least(tile: Tile) -> f64 {
    let across = |[a, b]: [[f64; 2]; 2]| (tile.at(a[0], a[1]) - tile.at(b[0], b[1])).length();
    let size = across([[0.0, 0.0], [1.0, 1.0]]).max(across([[1.0, 0.0], [0.0, 1.0]])) * std::f64::consts::FRAC_1_SQRT_2;
    0.99 * size * WGS84_A / PIXELS
}

/// Courses that go on where others end become one way: wherever two of them end in a place and no
/// third one does. (Natural Earth's borders are cut at every place where some other line begins.)
fn joined(courses: &[&[Place]]) -> Vec<Vec<Way>> {
    // Each course has two ends: its beginning, and where it ends (1).
    let place = |(i, end): (usize, usize)| key(if end == 0 { courses[i][0] } else { courses[i][courses[i].len() - 1] });
    let mut there: HashMap<(i32, i32), Vec<(usize, usize)>> = HashMap::new();
    for end in (0..courses.len()).flat_map(|i| [(i, 0), (i, 1)]) {
        there.entry(place(end)).or_default().push(end);
    }
    let beyond = |end: (usize, usize)| match there[&place(end)][..] {
        [one, other] => Some(if one == end { other } else { one }),
        _ => None,
    };
    let mut is_used = vec![false; courses.len()];
    let mut ways = Vec::new();
    // From where nothing goes on, and then what goes round.
    let begins = (0..courses.len()).flat_map(|i| [(i, 0), (i, 1)]).filter(|end| beyond(*end).is_none());
    for begin in begins.chain((0..courses.len()).map(|i| (i, 0))) {
        let mut way = Vec::new();
        let mut next = Some(begin);
        while let Some((i, end)) = next.filter(|(i, _)| !is_used[*i]) {
            is_used[i] = true;
            way.push(if end == 0 { courses[i].to_vec() } else { courses[i].iter().rev().copied().collect() });
            next = beyond((i, 1 - end));
        }
        if !way.is_empty() {
            ways.push(way);
        }
    }
    ways
}

/// The dashes of a part of a line. `phase`: how far it is into a dash and the gap behind it, where
/// the part begins, and then where it ends.
fn dashes(points: &[Point], phase: &mut f64) -> Vec<Vec<Point>> {
    let mut dashes: Vec<Vec<Point>> = Vec::new();
    // Whether the last one goes on.
    let mut open = false;
    for two in points.windows(2) {
        let (a, b) = (two[0], two[1]);
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        let at = |far: f64| if far < long { [0, 1].map(|axis| a[axis] + (b[axis] - a[axis]) * far / long) } else { b };
        let mut far = 0.0;
        loop {
            let is_dash = *phase < DASH;
            // How far it is to where a dash begins or ends, and whether that is before `b`.
            let rest = if is_dash { DASH } else { DASH + GAP } - *phase;
            let is_here = rest <= long - far;
            let to = if is_here { far + rest } else { long };
            if is_dash {
                if !open {
                    dashes.push(vec![at(far)]);
                }
                dashes.last_mut().expect("one that goes on").push(at(to));
            }
            open = is_dash && !is_here;
            if !is_here {
                *phase += long - far;
                break;
            }
            *phase = if is_dash { DASH } else { 0.0 };
            far = to;
        }
    }
    dashes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rank_is_seen_from_as_far_as_the_program_says() {
        for rank in 0..=LAST_RANK {
            let far = [crate::lines::seen_from(rank), seen_from(rank)];
            assert!((far[0] / far[1] - 1.0).abs() < 2e-15, "{rank}: {far:?}");
        }
    }
}
