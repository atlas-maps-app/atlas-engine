//! Areas in tiles of all levels, from their outlines in the cells: the tiles of the last level.

use crate::BORDERS;
use crate::cells::Cells;
use crate::curve::check_edges;
use crate::grid::{Grid, above, last, long, numbered, tree};
use crate::inside::{Edge, Inside};
use crate::rim::{LONG, fields, near};
use crate::tiles::{SMALLEST, simplified};
use crate::union::side;
use crate::ways::{Step, Way, joined};
use crate::whole::{Segment, go, in_space};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::{Builder, Corner, Cover, Mosaic, Size};
use atlas_geo::{Areas, Place, WGS84_A, WGS84_B, ecef_to_geodetic};
use atlas_math::DVec3;
use std::collections::BTreeMap;

/// Outlines in a tile: its number, the first segment of which something is in each, and its corners.
type Drawn = (u64, u32, Vec<Corner>);
/// How many areas hold what is at the lower left corners of tiles, of which that is not drawn, or is on
/// the other side of what is. By the numbers of the tiles.
type Hidden = BTreeMap<u64, i32>;

/// Makes the tiles of so many levels: of all the Earth, or those in one tile. All rings of the areas have
/// what lies in them on their left.
pub fn made(areas: &Areas, tile: Option<Tile>, levels: u8) -> Result<Mosaic, String> {
    let last = last(tile.map(|tile| tile.level), levels)?;
    let (cells, outlines) = outlines(areas, tile, last)?;
    let mut passed: Vec<u64> = outlines.iter().flat_map(|way| way.steps()).map(|step| step.cell).collect();
    passed.sort_unstable();
    passed.dedup();
    let outlines: Vec<(u8, Way)> = outlines.into_iter().map(|way| (drawn_from(&way, last), way)).collect();

    let tiles = tree(tile, last, &passed);
    let mut pieces: Vec<(Cover, Vec<Vec<Corner>>)> = Vec::with_capacity(tiles.len());
    for here in tiles.chunk_by(|a, b| a.0.level == b.0.level) {
        let level = here[0].0.level;
        let mut hidden = Hidden::new();
        let mut drawn: Vec<Drawn> = Vec::new();
        for (from, way) in &outlines {
            if *from <= level { draw(way, level, last, &mut drawn, &mut hidden) } else { leave_out(way, level, &mut hidden) }
        }
        drawn.sort_unstable();
        for (tile, _) in here {
            let number = tile.number();
            let begin = drawn.partition_point(|chain| chain.0 < number);
            let chains = drawn[begin..].iter_mut().take_while(|chain| chain.0 == number).map(|chain| std::mem::take(&mut chain.2));
            let chains: Vec<Vec<Corner>> = chains.collect();
            let is_inside = cells.is_inside(tile.face, corner(*tile), i64::from(tile.y) << (last - level));
            let corner = match i32::from(is_inside) - hidden.get(&number).unwrap_or(&0) {
                0 => false,
                1 => true,
                _ => return Err(format!("outlines that do not fit together in {tile:?}")),
            };
            let cover = match corner {
                corner if !chains.is_empty() => Cover::Part { corner },
                true => Cover::All,
                false => Cover::None,
            };
            pieces.push((cover, chains));
        }
    }

    let chains = || pieces.iter().flat_map(|(_, chains)| chains);
    let size = Size { pieces: pieces.len(), chains: chains().count(), corners: chains().map(Vec::len).sum() };
    let mut builder = Builder::of(tile, levels, size)?;
    for ((cover, chains), (tile, is_finer)) in pieces.iter().zip(tiles) {
        let mut put = || {
            for chain in chains {
                chain.iter().try_for_each(|corner| builder.corner(*corner))?;
                builder.end_chain()?;
            }
            builder.end_piece(*cover, is_finer)
        };
        put().map_err(|why| format!("{why} in {tile:?}"))?;
    }
    Ok(builder.finish()?)
}

/// The areas in the tiles of the level `last`, as far as somebody looks at those for what is in one tile, or
/// on all of the Earth, and their outlines there.
pub fn outlines(areas: &Areas, tile: Option<Tile>, last: u8) -> Result<(Cells, Vec<Way>), String> {
    let grid = Grid(last);
    let (segments, is_there) = segments(|| areas.rings())?;
    if long(&segments) / grid.side() > BORDERS.into() {
        return Err(format!("outlines that pass more than {BORDERS} borders of tiles"));
    }
    let (cells, steps) = Cells::of(segments, grid, fields(tile, last), |place| holding(edges_of(areas.rings(), &is_there), place))?;
    Ok((cells, joined(&steps)))
}

/// All rings on the globe, and which of them are there: one that is no larger than a unit is not.
fn segments<'a, I: Iterator<Item = &'a [Place]>>(rings: impl Fn() -> I) -> Result<(Vec<Segment>, Vec<bool>), String> {
    let edges = |ring: &'a [Place]| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]);
    check_edges(rings().flat_map(edges))?;
    let (mut segments, mut is_there) = (Vec::new(), Vec::new());
    for ring in rings() {
        let begin = segments.len();
        edges(ring).for_each(|[from, to]| go(from, to, &mut segments));
        // It begins where it comes to another face, if it does. (If the first segment is in the middle of what
        // is on a face, that part of the ring stands before others there, and what comes before that segment
        // behind them in the tiles of the next level: a file in which finer tiles follow the coarser ones
        // is larger for it, by 0.2 % for the land.)
        let ring = &mut segments[begin..];
        let first = (1..ring.len()).find(|i| ring[*i].face != ring[*i - 1].face);
        ring.rotate_left(first.unwrap_or(0));
        is_there.push(!ring.is_empty());
    }
    Ok((segments, is_there))
}

/// The edges on the map of those rings that are there. One that is not has no outline either, so nobody
/// could see that it lies around the place that the map is asked about.
fn edges_of<'a>(rings: impl Iterator<Item = &'a [Place]>, is_there: &[bool]) -> impl Iterator<Item = Edge> {
    let there = rings.zip(is_there).filter(|(_, is_there)| **is_there);
    there.flat_map(|(ring, _)| (0..ring.len()).map(move |i| Edge { from: ring[i], to: ring[(i + 1) % ring.len()], area: 0 }))
}

/// How many of the areas with these edges hold a place of the map, on which no outline is: whoever comes
/// there from the west leaves one with every edge that goes north, and comes into one with every edge that
/// goes south.
fn holding(edges: impl Iterator<Item = Edge>, p: Place) -> i32 {
    let passed = |edge: Edge| {
        let is_north = edge.to.lat() > edge.from.lat();
        let is_passed = (edge.from.lat() <= p.lat()) != (edge.to.lat() <= p.lat()) && (side(edge.from, edge.to, p) < 0) == is_north;
        if is_passed { 1 - 2 * i32::from(is_north) } else { 0 }
    };
    edges.map(passed).sum()
}

/// The first level on which an outline is drawn. On those before it nobody would miss it: it goes round next
/// to nothing. If it is long, and not in one tile, it is drawn all the same, for not everybody who makes one of
/// its tiles can know how little it goes round ([`crate::rim`]).
fn drawn_from(way: &Way, last: u8) -> u8 {
    // One that is no ring for somebody is long, and goes on where he does not look.
    let Some(twice) = size(way).filter(|_| way.is_ring()) else { return 0 };
    let far = extent(way);
    let first = way.steps()[0].cell;
    let apart = way.steps().iter().fold(0, |apart, step| apart | (step.cell ^ first));
    let is_small = |level: &u8| {
        let step = Grid(*level).step();
        let is_known = far < LONG * step || apart >> (2 * (last - level)) == 0;
        is_known && twice as f64 * 0.5 < SMALLEST * (step * step) as f64
    };
    (0..=last).take_while(is_small).count() as u8
}

/// Twice what a ring goes round, in square units, as the faces show it. `None` if it is on two faces that
/// are opposite to each other: nobody asks how large it is.
pub fn size(ring: &Way) -> Option<u128> {
    // What each step spans with the middle of the cube, all together. On every face that is twice what the ring
    // goes round there, along the axis that goes out of the face. It does not matter where it has its
    // corners, nor how many.
    let (mut spanned, mut is_met) = ([0i128; 3], [false; FACES as usize]);
    for step in ring.steps() {
        let [[ax, ay, az], [bx, by, bz]] = [step.from, step.to].map(|p| in_space(step.face, p).map(i128::from));
        let cross = [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
        (0..3).for_each(|axis| spanned[axis] += cross[axis]);
        is_met[usize::from(step.face)] = true;
    }
    let on = |axis: usize| if is_met[2 * axis] { spanned[axis] } else { -spanned[axis] };
    let is_far = is_met.chunks(2).any(|two| two[0] && two[1]);
    (!is_far).then(|| (0..3).map(on).sum::<i128>().unsigned_abs())
}

/// How long, wide and deep a box around a ring is, all together.
fn extent(ring: &Way) -> i64 {
    let (mut low, mut high) = ([i32::MAX; 3], [i32::MIN; 3]);
    for step in ring.steps() {
        let at = in_space(step.face, step.from);
        low = [0, 1, 2].map(|axis| low[axis].min(at[axis]));
        high = [0, 1, 2].map(|axis| high[axis].max(at[axis]));
    }
    (0..3).map(|axis| i64::from(high[axis]) - i64::from(low[axis])).sum()
}

/// The last unit to the right on the lower side of a tile that is still nearest to its corner, if places
/// there go to whole steps.
fn corner(tile: Tile) -> i64 {
    let grid = Grid(tile.level);
    let left = grid.border(tile.x.into());
    // (What is in the middle between two steps goes away from the middle of the face.)
    left + grid.step() / 2 - i64::from(left >= 0)
}

/// Draws an outline on a level: what is in one tile after the other.
fn draw(way: &Way, level: u8, last: u8, drawn: &mut Vec<Drawn>, hidden: &mut Hidden) {
    let grid = Grid(level);
    for part in way.parts(last - level) {
        let tile = above(numbered(last, part[0].cell), level);
        // One that goes along the lower side has nothing inside between itself and that side.
        let (low, corner) = (grid.border(tile.y.into()), corner(tile));
        let is_there = |step: &&Step| {
            let [[from, y], [to, end]] = [step.from, step.to].map(|p| p.map(i64::from));
            y == low && end == low && (from..to).contains(&corner)
        };
        let along = part.iter().filter(is_there).count() as i32;
        if along > 0 {
            *hidden.entry(tile.number()).or_default() += along;
        }
        let (key, row) = way.row(part);
        let row: Vec<[f64; 2]> = row.into_iter().map(|p| grid.in_steps(p)).collect();
        drawn.extend(simplified(tile, &row).map(|corners| (tile.number(), key, corners)));
    }
}

/// Notes in which tiles of a level an outline that is not drawn there goes round the lower left corner.
fn leave_out(ring: &Way, level: u8, hidden: &mut Hidden) {
    let grid = Grid(level);
    // Where it passes the lower sides of tiles: on which face, which row, how far across, and how many
    // areas more there are to the right of that.
    let mut passed: Vec<(u8, i64, i64, i32)> = Vec::new();
    for step in ring.steps() {
        let [from, to] = [step.from, step.to].map(|p| p.map(i64::from));
        let low = if from[1] < to[1] { from } else { to };
        if from[1] != to[1] && grid.is_border(low[1]) {
            passed.push((step.face, grid.before(low[1]), low[0], if from[1] < to[1] { -1 } else { 1 }));
        }
    }
    passed.sort_unstable();
    for row in passed.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let ((face, y, west, _), east) = (row[0], row[row.len() - 1].2);
        for x in grid.before(west)..=grid.before(east).min((1 << level) - 1) {
            let tile = grid.tile(face, [x, y]);
            let corner = corner(tile);
            // It may go on over one side of the face, but not over both: so it is asked from the other one.
            let sum = |is_left: bool| row.iter().filter(|passed| (passed.2 <= corner) == is_left).map(|passed| passed.3).sum::<i32>();
            let inside = if west < 0 { -sum(false) } else { sum(true) };
            if inside != 0 {
                *hidden.entry(tile.number()).or_default() += inside;
            }
        }
    }
}

/// For each of the areas the tiles of a level for which somebody has to know it, if they are made alone
/// and have finer ones up to so many levels. A tile of a coarser level stands for all that are in it.
pub fn tiles_near(areas: &Areas, level: u8, levels: u8) -> Result<Vec<Vec<Tile>>, String> {
    let last = last(Some(level), levels)?;
    let of = |area: usize| {
        let (segments, is_there) = segments(|| areas.rings_of(area))?;
        let mut tiles = near(&segments, &[], level, last)?;
        let mut passed: Vec<u64> = tiles.iter().map(|tile| tile.number()).collect();
        passed.sort_unstable();
        // And those that lie in it. A tile that its outline does not come near is in it as a whole, or not at
        // all. The map knows which, at any place in the tile that is no pole and not where maps end.
        let edges = Inside::of(edges_of(areas.rings_of(area), &is_there));
        let is_inside = |tile: Tile| {
            let place = ecef_to_geodetic(tile.at(0.4, 0.3).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
            let [lat, lon] = [place.lat, place.lon].map(|at| (at.to_degrees() * f64::from(Place::DEGREE)).round() as i64);
            edges.any(lat, lon)
        };
        let away = tree(None, level, &passed).into_iter().filter(|(_, has_quarters)| !has_quarters).map(|(tile, _)| tile);
        tiles.extend(away.filter(|tile| is_inside(*tile)));
        tiles.sort_unstable();
        tiles.dedup();
        Ok(tiles)
    };
    (0..areas.len()).map(of).collect()
}
