//! Lines in tiles of all levels, each tile made of what touches it.

use crate::BORDERS;
use crate::curve::check_edges;
use crate::grid::{Grid, above, last, long, numbered, tree};
use crate::rim::near;
use crate::rings::key;
use crate::strokes::{Kind, least};
use crate::tiles::line;
use crate::ways::{Step, Way, turn_back};
use crate::whole::{Segment, go};
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::Corner;
use atlas_geo::strokes::{Builder, FARTHEST, LAST_RANK, Size, Strokes};
use atlas_geo::{Lines, Place};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// A stroke in a tile: the number of the tile, how it is drawn, where it stands among those of its kind,
/// and its corners.
type Drawn = (u64, Kind, u32, Vec<Corner>);
/// Courses, and which of all segments each has.
type Courses<'a> = Vec<(&'a [Place], Range<usize>)>;

/// Makes the tiles of so many levels: of all the Earth, or those in one tile. `order` says which line
/// comes first, and which ones then.
///
/// Lines that are to be dashed are drawn as a whole, and it is said in every tile which of its strokes they
/// are. Dashes begin where a line begins, and who makes one tile does not know where that is.
pub fn made(lines: &Lines, kinds: &[Option<Kind>], order: &[usize], tile: Option<Tile>, levels: u8) -> Result<Strokes, String> {
    let last = last(tile.map(|tile| tile.level), levels)?;
    if kinds.len() != lines.len() {
        return Err(format!("{} lines, and kinds for {}", lines.len(), kinds.len()));
    }
    let ways = on_the_globe(lines, kinds, order, Grid(last))?;
    let mut passed: Vec<u64> = ways.iter().flat_map(|(_, way)| way.steps()).map(|step| step.cell).collect();
    passed.sort_unstable();
    passed.dedup();
    let tiles = tree(tile, last, &passed);

    let mut pieces: Vec<Vec<(Kind, Vec<Corner>)>> = Vec::with_capacity(tiles.len());
    for here in tiles.chunk_by(|a, b| a.0.level == b.0.level) {
        let level = here[0].0.level;
        let grid = Grid(level);
        let mut drawn: Vec<Drawn> = Vec::new();
        for (kind, way) in &ways {
            for part in way.parts(last - level) {
                let tile = above(numbered(last, part[0].cell), level);
                // After the last level there is nothing finer, however close somebody looks.
                if level == last || seen_from(kind.rank) > least(tile) {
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

/// [`atlas_geo::strokes::seen_from`], out of nothing that is worked out by a system's library, for not all
/// of these agree about the last digit: four ranks on it is half as much.
pub fn seen_from(rank: u8) -> f64 {
    let next = 0.5f64.sqrt().sqrt();
    (0..rank % 4).fold(FARTHEST, |metres, _| metres * next) / f64::from(1u32 << (rank / 4))
}

fn edges(course: &[Place]) -> impl Iterator<Item = [Place; 2]> {
    course.windows(2).map(|two| [two[0], two[1]])
}

/// Those lines that are drawn, joined and cut into the tiles of a grid, in the order of their kinds.
fn on_the_globe(lines: &Lines, kinds: &[Option<Kind>], order: &[usize], grid: Grid) -> Result<Vec<(Kind, Way)>, String> {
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
    let mut ways = Vec::new();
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

/// For each of the lines the tiles of a level for which somebody has to know it, if they are made alone and
/// have finer ones up to so many levels.
pub fn tiles_near(lines: &Lines, level: u8, levels: u8) -> Result<Vec<Vec<Tile>>, String> {
    let last = last(Some(level), levels)?;
    let near = |line: usize| {
        let edges = || lines.courses_of(line).flat_map(edges);
        check_edges(edges())?;
        let mut segments = Vec::new();
        edges().for_each(|[from, to]| go(from, to, &mut segments));
        Ok(near(&segments, level, last))
    };
    (0..lines.len()).map(near).collect()
}
