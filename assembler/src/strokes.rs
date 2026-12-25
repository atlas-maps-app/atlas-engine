//! From lines on a map to strokes in tiles of all levels, each tile made of what touches it.

use crate::BORDERS;
use crate::curve::check_edges;
use crate::grid::{Grid, above, last, long, numbered, tree};
use crate::rim::near;
use crate::rings::key;
use crate::tiles::line;
use crate::ways::{Step, Way, turn_back};
use crate::whole::{Segment, go};
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{Corner, PIXELS};
use atlas_geo::strokes::{Builder, FARTHEST, LAST_RANK, Size, Strokes};
use atlas_geo::{Lines, Place, WGS84_A};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// How a line is drawn. Kinds have the order in which their strokes stand in a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kind {
    /// Not as a whole, but as dashes.
    pub dashed: bool,
    /// From when on it is seen (`atlas_geo::strokes::seen_from`).
    pub rank: u8,
}

/// From when on lines of a rank are seen: how many metres a pixel shows then.
pub type Seen = fn(u8) -> f64;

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

/// A stroke in a tile: the number of the tile, how it is drawn, where it stands among those of its kind,
/// and its corners.
type Drawn = (u64, Kind, u32, Vec<Corner>);
/// Courses, and which of all segments each has.
type Courses<'a> = Vec<(&'a [Place], Range<usize>)>;

/// Makes the tiles of so many levels: of all the Earth, or those in one tile. `order` says which line
/// comes first, and which ones then.
///
/// If they `have_dashes`, lines that are to be dashed become dashes, one after the other from where each
/// begins. For that somebody has to know all of the line, so no tile can be made alone. If not, they are
/// drawn as a whole, and it is said in every tile which of its strokes are to be dashed.
pub fn made(
    lines: &Lines,
    kinds: &[Option<Kind>],
    order: &[usize],
    tile: Option<Tile>,
    levels: u8,
    have_dashes: bool,
    seen_from: Seen,
) -> Result<Strokes, String> {
    let last = last(tile.map(|tile| tile.level), levels)?;
    if kinds.len() != lines.len() {
        return Err(format!("{} lines, and kinds for {}", lines.len(), kinds.len()));
    }
    let ways = on_the_globe(lines, kinds, order, Grid(last), have_dashes)?;
    let mut passed: Vec<u64> = ways.iter().flat_map(|(_, way)| way.steps()).map(|step| step.cell).collect();
    passed.sort_unstable();
    passed.dedup();
    let tiles = tree(tile, last, &passed);
    let seen: Vec<f64> = (0..=LAST_RANK).map(|rank| everywhere(seen_from(rank))).collect();

    let mut pieces: Vec<Vec<(Kind, Vec<Corner>)>> = Vec::with_capacity(tiles.len());
    for here in tiles.chunk_by(|a, b| a.0.level == b.0.level) {
        let level = here[0].0.level;
        let grid = Grid(level);
        let mut drawn: Vec<Drawn> = Vec::new();
        for (kind, way) in &ways {
            // After the last level there is nothing finer, however close somebody looks.
            let is_seen = |tile: Tile| level == last || seen[usize::from(kind.rank)] > least(tile);
            if kind.dashed && have_dashes {
                dashes(way, level, last, |tile, dash| {
                    if is_seen(tile) {
                        let number = drawn.len() as u32;
                        drawn.extend(line(tile, dash).map(|corners| (tile.number(), *kind, number, corners)));
                    }
                });
                continue;
            }
            for part in way.parts(last - level) {
                let tile = above(numbered(last, part[0].cell), level);
                if is_seen(tile) {
                    let (key, row) = way.row(part);
                    let row: Vec<[f64; 2]> = row.into_iter().map(|p| grid.in_steps(p)).collect();
                    drawn.extend(line(tile, &row).map(|corners| (tile.number(), *kind, key, corners)));
                }
            }
        }
        drawn.sort_unstable();
        for (tile, _) in here {
            let number = tile.number();
            let begin = drawn.partition_point(|stroke| stroke.0 < number);
            let strokes = drawn[begin..].iter_mut().take_while(|stroke| stroke.0 == number);
            pieces.push(strokes.map(|stroke| (stroke.1, std::mem::take(&mut stroke.3))).collect());
        }
    }

    let strokes = || pieces.iter().flatten();
    let size = Size { pieces: pieces.len(), strokes: strokes().count(), corners: strokes().map(|(_, corners)| corners.len()).sum() };
    let mut builder = Builder::of(tile, levels, size)?;
    for (strokes, (_, has_quarters)) in pieces.iter().zip(&tiles) {
        for (kind, corners) in strokes {
            corners.iter().try_for_each(|corner| builder.corner(*corner))?;
            if kind.dashed { builder.end_dash(kind.rank)? } else { builder.end_stroke(kind.rank)? }
        }
        builder.end_piece(*has_quarters)?;
    }
    Ok(builder.finish()?)
}

/// So many metres on every machine. Whoever says from when on a rank is seen has them from his system's
/// library, and not all of these agree about the last digit. But it is always so many quarters of a level,
/// and four of them on it is half as much.
fn everywhere(metres: f64) -> f64 {
    let quarters = (4.0 * (FARTHEST / metres).log2()).round() as u8;
    let next = 0.5f64.sqrt().sqrt();
    (0..quarters % 4).fold(FARTHEST, |metres, _| metres * next) / f64::from(1u32 << (quarters / 4))
}

/// The least that a pixel shows in a tile, in metres: when the tile is as large as it is ever drawn
/// while there are finer ones. (By a hundredth less, for the Earth is not quite a ball.)
fn least(tile: Tile) -> f64 {
    let across = |[a, b]: [[f64; 2]; 2]| (tile.at(a[0], a[1]) - tile.at(b[0], b[1])).length();
    let size = across([[0.0, 0.0], [1.0, 1.0]]).max(across([[1.0, 0.0], [0.0, 1.0]])) * std::f64::consts::FRAC_1_SQRT_2;
    0.99 * size * WGS84_A / PIXELS
}

fn edges(course: &[Place]) -> impl Iterator<Item = [Place; 2]> {
    course.windows(2).map(|two| [two[0], two[1]])
}

/// Those lines that are drawn, joined and cut into the tiles of a grid, in the order of their kinds.
fn on_the_globe(lines: &Lines, kinds: &[Option<Kind>], order: &[usize], grid: Grid, have_dashes: bool) -> Result<Vec<(Kind, Way)>, String> {
    if let Some((i, kind)) = kinds.iter().enumerate().find_map(|(i, kind)| Some((i, (*kind)?)).filter(|(_, kind)| kind.rank > LAST_RANK)) {
        return Err(format!("line {i} has a rank of {}", kind.rank));
    }
    let drawn =
        || order.iter().filter_map(|i| Some((kinds[*i]?, *i))).flat_map(|(kind, i)| lines.courses_of(i).map(move |course| (kind, course)));
    check_edges(drawn().flat_map(|(_, course)| edges(course)))?;
    let mut segments: Vec<Segment> = Vec::new();
    let mut courses: BTreeMap<Kind, Courses> = BTreeMap::new();
    for (kind, course) in drawn() {
        let begin = segments.len();
        edges(course).for_each(|[from, to]| go(from, to, &mut segments));
        courses.entry(kind).or_default().push((course, begin..segments.len()));
    }
    if long(&segments) / grid.side() > BORDERS.into() {
        return Err(format!("lines that pass more than {BORDERS} borders of tiles"));
    }
    let dashed = courses.iter().filter(|(kind, _)| kind.dashed && have_dashes).flat_map(|(_, courses)| courses);
    let steps = dashed.map(|(_, part)| long(&segments[part.clone()])).sum::<i64>() / grid.step();
    if steps as f64 / (DASH + GAP) > DASHES {
        return Err(format!("lines of more than {DASHES} dashes"));
    }
    let mut ways = Vec::new();
    let mut number = 0;
    for (kind, courses) in &courses {
        let places: Vec<&[Place]> = courses.iter().map(|(places, _)| *places).collect();
        for (follow, is_ring) in joined(&places) {
            let mut steps: Vec<Step> = Vec::new();
            for (i, is_back) in follow {
                let begin = steps.len();
                for key in courses[i].1.clone() {
                    let Segment { face, .. } = segments[key];
                    grid.cut(&segments[key], |at, from, to| {
                        steps.push(Step { cell: grid.tile(face, at).number(), face, is_back: false, key: key as u32, from, to });
                    });
                }
                if is_back {
                    turn_back(&mut steps[begin..]);
                }
            }
            if have_dashes {
                // Who knows all of a way numbers it from one end to the other. So parts of it stand in a tile in
                // the order that they have in the coarser one. (By the lines' numbers, of which some are gone
                // back, they do not always. A file in which finer tiles follow the coarser ones is larger for
                // it, by 3.4 % for the rivers.)
                for step in &mut steps {
                    (step.key, step.is_back) = (number, false);
                    number += 1;
                }
            }
            if !steps.is_empty() {
                ways.push((*kind, Way::of(steps, is_ring)));
            }
        }
    }
    Ok(ways)
}

/// Courses that go on where others end become one way: wherever two of them end in a place and no third
/// one does. (Natural Earth's borders are cut at every place where some other line begins.) Which ones
/// follow each other, each with whether it is gone back, and whether all of them together go round.
///
/// Whoever makes one tile knows every line that ends in it. So he joins the same ones there.
fn joined(courses: &[&[Place]]) -> Vec<(Vec<(usize, bool)>, bool)> {
    // Each course has two ends: its beginning, and where it ends (1).
    let place = |(i, end): (usize, usize)| key(if end == 0 { courses[i][0] } else { courses[i][courses[i].len() - 1] });
    let all = || (0..courses.len()).flat_map(|i| [(i, 0), (i, 1)]);
    let mut there: HashMap<(i32, i32), Vec<(usize, usize)>> = HashMap::new();
    for end in all() {
        there.entry(place(end)).or_default().push(end);
    }
    let beyond = |end: (usize, usize)| match there[&place(end)][..] {
        [one, other] => Some(if one == end { other } else { one }),
        _ => None,
    };
    let mut is_used = vec![false; courses.len()];
    let mut ways = Vec::new();
    // From where nothing goes on, and then what goes round.
    for begin in all().filter(|end| beyond(*end).is_none()).chain((0..courses.len()).map(|i| (i, 0))) {
        let mut way = Vec::new();
        let mut next = Some(begin);
        while let Some((i, end)) = next.filter(|(i, _)| !is_used[*i]) {
            is_used[i] = true;
            way.push((i, end == 1));
            next = beyond((i, 1 - end));
        }
        if !way.is_empty() {
            ways.push((way, beyond(begin).is_some()));
        }
    }
    ways
}

/// The dashes of a line on a level, each cut where it goes from one tile to the next.
fn dashes(way: &Way, level: u8, last: u8, mut say: impl FnMut(Tile, &[[f64; 2]])) {
    let grid = Grid(level);
    // Stretches: in which cell each is, of which dash, and from where to where.
    let mut stretches: Vec<(u64, u32, [[f64; 2]; 2])> = Vec::new();
    // How far the line is into a dash and the gap behind it, and which one that is.
    let (mut phase, mut dash) = (0.0, 0);
    for step in way.steps() {
        let [a, b] = [step.from, step.to].map(|p| grid.in_steps(p));
        let way = [b[0] - a[0], b[1] - a[1]];
        let long = (way[0] * way[0] + way[1] * way[1]).sqrt();
        let at = |far: f64| if far < long { [0, 1].map(|axis| a[axis] + way[axis] * far / long) } else { b };
        let mut far = 0.0;
        loop {
            let is_dash = phase < DASH;
            // How far it is to where a dash begins or ends, and whether that is before `b`.
            let rest = if is_dash { DASH } else { DASH + GAP } - phase;
            let is_here = rest <= long - far;
            let to = if is_here { far + rest } else { long };
            if is_dash {
                stretches.push((step.cell, dash, [at(far), at(to)]));
            }
            if !is_here {
                phase += long - far;
                break;
            }
            phase = if is_dash { DASH } else { 0.0 };
            dash += u32::from(!is_dash);
            far = to;
        }
    }
    let is_one = |a: &(u64, u32, _), b: &(u64, u32, _)| a.1 == b.1 && (a.0 ^ b.0) >> (2 * (last - level)) == 0;
    for dash in stretches.chunk_by(is_one) {
        let chain: Vec<[f64; 2]> = dash[..1].iter().map(|one| one.2[0]).chain(dash.iter().map(|one| one.2[1])).collect();
        say(above(numbered(last, dash[0].0), level), &chain);
    }
}

/// For each of the lines the tiles of a level for which somebody has to know it, if they are made alone and
/// have finer ones up to so many levels.
pub fn tiles_near(lines: &Lines, level: u8, levels: u8) -> Result<Vec<Vec<Tile>>, String> {
    let last = last(Some(level), levels)?;
    let near = |line: usize| {
        let edges = || lines.courses_of(line).flat_map(edges);
        check_edges(edges())?;
        let mut segments = Vec::new();
        edges().for_each(|[from, to]| go(from, to, &mut segments));
        // Where a course ends it counts, also if there is nothing of it in whole units: two others that end
        // there, too, are one with it, or not one because of it.
        let ends: Vec<Place> = lines.courses_of(line).flat_map(|course| [course[0], course[course.len() - 1]]).collect();
        near(&segments, &ends, level, last)
    };
    (0..lines.len()).map(near).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_geo::strokes::{road_seen_from, seen_from};

    #[test]
    fn a_rank_is_seen_from_as_far_as_the_program_says() {
        for rank in 0..=LAST_RANK {
            for seen_from in [seen_from as Seen, road_seen_from] {
                let far = [everywhere(seen_from(rank)), seen_from(rank)];
                assert!((far[0] / far[1] - 1.0).abs() < 2e-15, "{rank}: {far:?}");
                // Whatever a library makes of its last digits.
                assert!([1.0 - 1e-12, 1.0 + 1e-12].iter().all(|other| everywhere(far[1] * other) == far[0]), "{rank}");
            }
        }
    }
}
