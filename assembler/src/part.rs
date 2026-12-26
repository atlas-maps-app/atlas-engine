//! Heights of a part of the Earth in tiles, out of a picture of that part alone.
//!
//! The file goes on where the one of the whole Earth ends: its first level comes after the last one of that. On each level it has
//! the tiles that the picture touches, a rectangle of them on one face. A place in them is in the picture or beside it. Beside
//! it the ground is what somebody else says that it is, whoever has the coarser file, so there both files have the same ground.
//! Between the two is a wall, one cell wide.
//!
//! As for the whole Earth (`ground.rs`) heights are taken from the picture on the first level whose cells are as small as the
//! picture's, and on every other one they are averages of the next finer one, wherever the picture has some of what is in them.

use crate::ground::{FINE, Window, finest_for};
use crate::heights::{FINER, Level, Teller, farthest, steps_of};
use crate::pack::{Counts, Packed, Place, file};
use crate::surveys::{BY, Rectangle, Survey, Surveys};
use atlas_geo::cube::{Tile, face_of, from_face, to_face, to_unit};
use atlas_geo::heights::{Bounds, CELLS, Grid, MAX_LEVELS, METRE, POSSIBLE, SIDE};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, geodetic_to_ecef};
use atlas_math::DVec3;
use std::ops::Range;

/// The longest step that a level may have, in metres. A coarse tile of a part has much around the part in it, and that is drawn from
/// where whole countries are in sight. With longer steps low land there would be hills and holes.
const LONGEST: u16 = 16;
/// The longest step around surveys on the level that the picture is good for, in metres.
const PICTURE_STEP: u16 = 2;
/// The longest notice that the reader takes, in bytes.
const NOTICE: usize = 1000;

/// A picture of a part of the Earth: heights at places, equal degrees apart.
pub struct Cutout {
    /// Longitude and latitude of the first one, in degrees. The next one in its row is east of it, the next row south.
    pub first: [f64; 2],
    /// So many are in a degree, from west to east and from north to south.
    pub per_degree: [u32; 2],
    pub columns: usize,
    /// In metres, row by row.
    pub heights: Vec<f32>,
}

/// How high the ground is in a direction from the centre of the Earth (unit space), in metres, for places that the picture does not
/// have.
pub type Around<'a> = &'a mut dyn FnMut(DVec3) -> Result<f64, String>;

impl Cutout {
    /// Whether it is a picture, and has land everywhere, or the sea.
    fn is_whole(&self) -> Result<(), String> {
        if self.columns < 2 || self.heights.len() % self.columns != 0 || self.rows() < 2 || self.per_degree.contains(&0) {
            return Err("a picture without cells".into());
        }
        let possible = LOWEST_LAND..=f32::from(*POSSIBLE.end());
        if let Some(metres) = self.heights.iter().find(|metres| !possible.contains(metres)) {
            return Err(format!("a height of {metres} m in the picture"));
        }
        Ok(())
    }

    pub(crate) fn rows(&self) -> usize {
        self.heights.len() / self.columns
    }

    /// Between which heights a place is, and how far from the first of the four: `None` beside the picture.
    fn height(&self, s: DVec3) -> Option<f64> {
        let east = s.y.atan2(s.x).to_degrees();
        let north = (s.z * (WGS84_A / WGS84_B)).atan2((s.x * s.x + s.y * s.y).sqrt()).to_degrees();
        self.between(self.cell([east, north]))
    }

    /// How high it is at a longitude and a latitude (in degrees), between the four heights around it: `None` beside the picture.
    pub fn at(&self, lon_lat: [f64; 2]) -> Option<f64> {
        self.between(self.cell(lon_lat))
    }

    /// Where a longitude and a latitude is, in columns and rows from the first height on.
    pub(crate) fn cell(&self, [east, north]: [f64; 2]) -> [f64; 2] {
        [(east - self.first[0]) * f64::from(self.per_degree[0]), (self.first[1] - north) * f64::from(self.per_degree[1])]
    }

    /// The height there, in the same way.
    pub(crate) fn between(&self, [x, y]: [f64; 2]) -> Option<f64> {
        let last = [self.columns - 1, self.rows() - 1];
        if !(0.0..=last[0] as f64).contains(&x) || !(0.0..=last[1] as f64).contains(&y) {
            return None;
        }
        let [column, row] = [(x as usize).min(last[0] - 1), (y as usize).min(last[1] - 1)];
        let [x, y] = [x - column as f64, y - row as f64];
        let at = |column: usize, row: usize| f64::from(self.heights[row * self.columns + column]);
        let along = |row: usize| at(column, row) * (1.0 - x) + at(column + 1, row) * x;
        Some(along(row) * (1.0 - y) + along(row + 1) * y)
    }

    /// How much of the sea is between the four heights around a place in it, from 0 to 1: as [`Self::between`], with 1 for a height of the sea and 0
    /// for one of land.
    pub(crate) fn sea(&self, [x, y]: [f64; 2]) -> f64 {
        let [column, row] = [(x as usize).min(self.columns - 2), (y as usize).min(self.rows() - 2)];
        let [x, y] = [x - column as f64, y - row as f64];
        let at = |column: usize, row: usize| f64::from(u8::from(self.heights[row * self.columns + column] == 0.0));
        let along = |row: usize| at(column, row) * (1.0 - x) + at(column + 1, row) * x;
        along(row) * (1.0 - y) + along(row + 1) * y
    }

    /// The direction in which one of its heights is (unit space).
    fn direction(&self, column: usize, row: usize) -> DVec3 {
        let [lon, lat] = [0, 1].map(|i| [column, row][i] as f64 / f64::from(self.per_degree[i]));
        to_unit(geodetic_to_ecef(Geodetic::from_degrees(self.first[1] - lat, self.first[0] + lon, 0.0)))
    }

    /// The face that it is on, and where on it: from the first to the last column, and from the lowest row to the highest, in parts
    /// of the face.
    fn on_a_face(&self) -> Result<(u8, [Range<f64>; 2]), String> {
        let [right, below] = [self.columns - 1, self.rows() - 1];
        let sides = (0..=right).flat_map(|column| [(column, 0), (column, below)]);
        let sides = sides.chain((0..=below).flat_map(|row| [(0, row), (right, row)]));
        let face = face_of(self.direction(0, 0));
        let on = bounds_on(face, sides.map(|(column, row)| self.direction(column, row)));
        Ok((face, on.ok_or("a picture that is on two faces of the cube")?))
    }
}

/// The heights of a level in the tiles that there are of it, and one beside them on every side.
pub struct Heights {
    pub level: u8,
    pub window: Window,
}

/// No land is lower than that, in metres: the shore of the Dead Sea is at -430. What a picture of land has below is its sign for a place that
/// it knows nothing of, such as -9999, and not every picture says which number that is. (That of the whole Earth has the floor of the sea.)
const LOWEST_LAND: f32 = -500.0;

/// Makes a file about a part of the Earth, with the levels from `first` to `last`, and says what became of each. `metres` is a step of
/// the last one, and on every level before it is twice as long, up to 16. On every level land is land and water is water. `notice` says where the heights come from.
pub fn heights_of_a_part(
    cutout: &Cutout,
    around: Around<'_>,
    [first, last]: [u8; 2],
    metres: f64,
    notice: &str,
) -> Result<(Vec<u8>, Vec<Level>), String> {
    cutout.is_whole()?;
    let finest = finest_for(cutout.per_degree[1])?;
    if first > last || last > finest {
        return Err(format!("levels {first} to {last}, and the cells of the picture are for none beyond {finest}"));
    }
    let mut steps = steps_of(metres, last - first + 1)?;
    if metres > f64::from(LONGEST) {
        return Err(format!("steps of {metres} m, and {LONGEST} m are the longest"));
    }
    steps.iter_mut().for_each(|step| *step = (*step).min(LONGEST * METRE as u16));
    let (face, on) = cutout.on_a_face()?;
    let place = Place { first, face, areas: (first..=last).map(|level| tiles_on(&on, level)).collect() };
    let grounds = grounds(cutout, around, &place, &on, last, finest)?;
    written(cutout, &place, &steps, &grounds, notice, None)
}

/// Tells the heights of all levels in tiles, and says what became of each level. If there are surveys, `surveys` has them, and which places of
/// the level [`BY`] are theirs.
fn written(
    cutout: &Cutout,
    place: &Place,
    steps: &[u16],
    grounds: &[Heights],
    notice: &str,
    mut surveys: Option<(&mut Surveys<'_, '_>, &[bool])>,
) -> Result<(Vec<u8>, Vec<Level>), String> {
    if notice.is_empty() || notice.len() > NOTICE || notice.contains(char::is_control) {
        return Err("nothing that says where the heights come from".into());
    }
    let (first, last) = (place.first, place.first + steps.len() as u8 - 1);
    let of_level = |level: u8| &grounds[usize::from(level - first)];

    // Once to count the numbers and once to pack them, as for the whole Earth.
    let mut counts = Counts::new();
    walk(place, steps, &of_level, |_, _, numbers, _| {
        counts.count(numbers);
        Ok(())
    })?;
    let chances = counts.chances();
    let mut packed: Vec<Vec<Packed>> = Vec::new();
    for level in first..=last {
        let nothing = || Packed { bytes: Vec::new(), bounds: Bounds { lowest: 0, highest: 0 }, off: 0 };
        packed.push((0..place.count(level)).map(|_| nothing()).collect());
    }
    let mut extents: Vec<Vec<[i32; 2]>> = packed.iter().map(|level| vec![[i32::MAX, i32::MIN]; level.len()]).collect();
    walk(place, steps, &of_level, |tile, at, numbers, grids| {
        let grid = &grids[grids.len() - 1];
        let level = usize::from(tile.level - first);
        packed[level][at].bytes = chances.packed(numbers);
        extents[level][at] = grid.extent().map(|height| height * FINER);
        // The ground is what all finer levels have in its place.
        for finer in &grounds[level + 1..] {
            let up = finer.level - tile.level;
            let places = |at: u32| (at as usize * CELLS) << up..(((at as usize + 1) * CELLS) << up) + 1;
            let within = |own: Range<usize>, other: &Range<usize>| own.start.max(other.start)..own.end.min(other.end);
            let [columns, rows] = [within(places(tile.x), &finer.window.columns), within(places(tile.y), &finer.window.rows)];
            if columns.is_empty() || rows.is_empty() {
                continue;
            }
            let there = finer.window.part(columns, rows);
            packed[level][at].off = farthest(&there, finer.level, tile, grid).max(packed[level][at].off);
            for row in there.rows.clone() {
                let [low, high] = &mut extents[level][at];
                for height in there.row(row) {
                    (*low, *high) = ((*low).min(*height), (*high).max(*height));
                }
            }
        }
        // Where there is no finer tile the surveys can still have more than this one shows.
        let Some((surveys, _)) = &mut surveys else { return Ok(()) };
        if tile.level + 1 < BY {
            return Ok(());
        }
        let quarters = [0, 1, 2, 3].map(|i| tile.quarter(i));
        let bare: Vec<Tile> = quarters.into_iter().filter(|quarter| place.of(*quarter).is_none()).collect();
        for part in if bare.len() == 4 { vec![tile] } else { bare } {
            let up = surveys.finest() - part.level;
            let places = |at: u32| (at as usize * CELLS) << up..(((at as usize + 1) * CELLS) << up) + 1;
            let Some(there) = surveys.within(places(part.x), places(part.y))? else { continue };
            let fine = there.extent.map(|metres| metres * f64::from(FINE));
            let [low, high] = &mut extents[level][at];
            (*low, *high) = ((*low).min(fine[0].floor() as i32), (*high).max(fine[1].ceil() as i32));
            for row in there.window.rows.clone() {
                for height in there.window.row(row) {
                    (*low, *high) = ((*low).min(*height), (*high).max(*height));
                }
            }
            for (i, grid) in grids.iter().enumerate() {
                let up = level - i;
                let above = Tile { level: tile.level - up as u8, x: tile.x >> up, y: tile.y >> up, ..tile };
                let own = &mut packed[i][place.of(above).ok_or(LOST)?].off;
                *own = farthest(&there.window, surveys.finest(), above, grid).max(*own);
            }
        }
        Ok(())
    })?;
    // A height of the picture is in the bounds of the tile that it is in, though no level shows it.
    for (i, metres) in cutout.heights.iter().enumerate() {
        let s = cutout.direction(i % cutout.columns, i / cutout.columns);
        if surveys.as_ref().is_some_and(|(_, own)| is_theirs(place, own, s)) {
            continue;
        }
        let tile = (first..=last).rev().map(|level| Tile::seen(s, level).0).find(|tile| place.of(*tile).is_some());
        if let Some((tile, at)) = tile.and_then(|tile| Some((tile, place.of(tile)?))) {
            let fine = f64::from(*metres) * f64::from(FINE);
            let [low, high] = &mut extents[usize::from(tile.level - first)][at];
            (*low, *high) = ((*low).min(fine.floor() as i32), (*high).max(fine.ceil() as i32));
        }
    }
    // And what is in a tile is in the coarser one.
    for level in (first..last).rev() {
        for tile in place.tiles(level + 1) {
            let (above, _) = tile.within().ok_or("a tile that is a quarter of none")?;
            let [low, high] = extents[usize::from(level + 1 - first)][place.of(tile).ok_or(LOST)?];
            let own = &mut extents[usize::from(level - first)][place.of(above).ok_or(LOST)?];
            *own = [own[0].min(low), own[1].max(high)];
        }
    }

    let mut made = Vec::new();
    for ((step, packed), extents) in steps.iter().zip(&mut packed).zip(&extents) {
        for (tile, [low, high]) in packed.iter_mut().zip(extents) {
            tile.bounds = Bounds { lowest: low.div_euclid(FINE) as i16, highest: -(-high).div_euclid(FINE) as i16 };
        }
        let all = extents.iter().fold([i32::MAX, i32::MIN], |[low, high], own| [low.min(own[0]), high.max(own[1])]);
        made.push(Level {
            step: f64::from(*step) / f64::from(METRE),
            tiles: packed.len(),
            bytes: packed.iter().map(|tile| tile.bytes.len()).sum(),
            off: 0.5 * f64::from(packed.iter().map(|tile| tile.off).max().unwrap_or_default()),
            lowest: f64::from(all[0]) / f64::from(FINE),
            highest: f64::from(all[1]) / f64::from(FINE),
        });
    }
    let tiles: Vec<Packed> = packed.into_iter().flatten().collect();
    Ok((file(Some((place, notice)), steps, &chances, &tiles), made))
}

/// Whether the height that is shown in a direction is a survey's, at least in part.
fn is_theirs(place: &Place, own: &[bool], s: DVec3) -> bool {
    let (tile, [x, y]) = Tile::seen(s, BY);
    let ([[left, below], [columns, _]], Some(_)) = (place.areas[usize::from(BY - place.first)], place.of(tile)) else { return false };
    let at = |tile: u32, first: u32, on: f64| (tile - first) as usize * CELLS + (on * CELLS as f64).round() as usize;
    own[at(tile.y, below, y) * (columns as usize * CELLS + 1) + at(tile.x, left, x)]
}

const LOST: &str = "a tile that is not in the part";

/// Makes a file about a part of the Earth out of surveys and of a picture of the ground around them (`surveys.rs`). The picture has all
/// levels before the 12th, from `first` on, and from there on the surveys have them, up to `last`. On each of these are the tiles that surveys
/// touch, and if `within` has a level and a rectangle in degrees, from that level on only those of them that touch it too. What of a survey
/// is in no tile of the 12th level is not asked for.
///
/// `metres` is a step of the last level. On every level before it is twice as long, but no longer than 2 m from the 11th level on and than twice as much
/// on each before that, for nobody sees the ground from closer because there is a survey in it.
pub fn heights_of_surveys(
    mut surveys: Vec<Survey<'_>>,
    cutout: &Cutout,
    around: Around<'_>,
    [first, last]: [u8; 2],
    within: &[(u8, Rectangle)],
    metres: f64,
    notice: &str,
) -> Result<(Vec<u8>, Vec<Level>), String> {
    cutout.is_whole()?;
    let (face, on) = cutout.on_a_face()?;
    let picture_last = finest_for(cutout.per_degree[1])?;
    if !(BY - 1..=BY).contains(&picture_last) || first >= BY || !(BY..MAX_LEVELS).contains(&last) {
        return Err(format!("levels {first} to {last}, and a picture for level {picture_last}: surveys begin with level {BY}"));
    }
    if within.iter().any(|(level, _)| !(BY..=last).contains(level)) {
        return Err(format!("a rectangle for another level than {BY} to {last}"));
    }
    let mut steps = steps_of(metres, last - first + 1)?;
    for (level, step) in (first..).zip(&mut steps) {
        let longest = PICTURE_STEP << (BY - 1).saturating_sub(level).min(LONGEST.ilog2() as u8);
        *step = (*step).min(longest.min(LONGEST) * METRE as u16);
    }
    let rectangles =
        within.iter().map(|(level, rectangle)| Ok((*level, on_the_face(face, rectangle)?))).collect::<Result<Vec<_>, String>>()?;
    let limited = |level: u8, mut on: [Range<f64>; 2]| {
        for (_, only) in rectangles.iter().filter(|(from, _)| *from <= level) {
            on = [0, 1].map(|i| on[i].start.max(only[i].start)..on[i].end.min(only[i].end));
        }
        on
    };
    // Whole pieces go that are not in the rectangle of the first of these levels.
    let mut of_surveys = [f64::MAX..f64::MIN, f64::MAX..f64::MIN];
    for survey in &mut surveys {
        let mut near = Vec::new();
        for piece in &survey.pieces {
            let on = survey.on_a_face(piece, face)?;
            if limited(BY, on.clone()).iter().all(|on| on.start < on.end) {
                of_surveys = [0, 1].map(|i| of_surveys[i].start.min(on[i].start)..of_surveys[i].end.max(on[i].end));
                near.push(*piece);
            }
        }
        survey.pieces = near;
    }
    surveys.retain(|survey| !survey.pieces.is_empty());
    let mut areas: Vec<_> = (first..BY).map(|level| tiles_on(&on, level)).collect();
    for level in BY..=last {
        // All of the pieces that are left, for on every coarser level there is something of them.
        let on = if level == BY { of_surveys.clone() } else { limited(level, of_surveys.clone()) };
        if on.iter().any(|on| on.start >= on.end) {
            return Err(format!("level {level} has nothing of a survey"));
        }
        areas.push(tiles_on(&on, level));
    }
    let place = Place { first, face, areas };
    // A tile is a quarter of one that is there.
    for level in first + 1..=last {
        if place.tiles(level).any(|tile| tile.within().is_none_or(|(above, _)| place.of(above).is_none())) {
            return Err(format!("tiles of level {level} are beyond those of the level before"));
        }
    }
    let mut grounds = grounds(cutout, &mut *around, &place, &on, BY - 1, picture_last)?;
    // (If it was taken on the level BY, that is somewhere else than its tiles.)
    grounds.retain(|heights| heights.level < BY);
    let mut surveys = Surveys::new(surveys, cutout, around, face)?;
    let own = surveys.put_into(&mut grounds, &place.areas[usize::from(BY - first)..])?;
    written(cutout, &place, &steps, &grounds, notice, Some((&mut surveys, &own)))
}

/// Between which columns and rows of a face a rectangle in degrees is, in parts of it.
fn on_the_face(face: u8, [[west, south], [east, north]]: &Rectangle) -> Result<[Range<f64>; 2], String> {
    if !(west < east && south < north) {
        return Err("a rectangle without anything in it".into());
    }
    // Its sides are bent on the face.
    let along = |i: u32| f64::from(i) / 64.0;
    let sides = (0..=64).map(along).flat_map(|at| {
        let [lon, lat] = [west + (east - west) * at, south + (north - south) * at];
        [[lon, *south], [lon, *north], [*west, lat], [*east, lat]]
    });
    let places = sides.map(|[lon, lat]| to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))));
    bounds_on(face, places).ok_or_else(|| "a rectangle that is not on the face of the cube on which the picture is".into())
}

/// Between which columns and rows of a face so many directions are, if all of them are on it.
pub fn bounds_on(face: u8, places: impl Iterator<Item = DVec3>) -> Option<[Range<f64>; 2]> {
    let mut on = [f64::MAX..f64::MIN, f64::MAX..f64::MIN];
    for s in places {
        if face_of(s) != face {
            return None;
        }
        let q = to_face(face, s);
        for (on, at) in on.iter_mut().zip([q.x, q.y]) {
            let at = 0.5 * (at / q.z + 1.0);
            *on = on.start.min(at)..on.end.max(at);
        }
    }
    Some(on)
}

/// The tiles of a level that a part of a face touches: the first column and row, and how many there are.
fn tiles_on(on: &[Range<f64>; 2], level: u8) -> [[u32; 2]; 2] {
    let tiles = f64::from(1u32 << level);
    let first = [0, 1].map(|i| (on[i].start * tiles).floor() as u32);
    let end = [0, 1].map(|i| (on[i].end * tiles).ceil() as u32);
    [first, [end[0] - first[0], end[1] - first[1]]]
}

/// The heights of all levels, and at last those that were taken from the picture.
fn grounds(cutout: &Cutout, around: Around<'_>, place: &Place, on: &[Range<f64>; 2], last: u8, finest: u8) -> Result<Vec<Heights>, String> {
    // (And whether the picture has it.)
    let mut take = |level: u8, column: usize, row: usize| -> Result<(i32, bool), String> {
        let on_face = |at: usize| 2.0 * at as f64 / (CELLS << level) as f64 - 1.0;
        let s = from_face(place.face, DVec3::new(on_face(column), on_face(row), 1.0));
        let own = cutout.height(s);
        let metres = own.map_or_else(|| around(s), Ok)?;
        Ok(((metres * f64::from(FINE)).round() as i32, own.is_some()))
    };
    let of_tiles = |level: u8| {
        let [from, size] = place.areas[usize::from(level - place.first)];
        [0, 1].map(|i| from[i] as usize * CELLS..(from[i] + size[i]) as usize * CELLS + 1)
    };
    // If there are no tiles of it, only where the picture is. What is beside that is known on every level.
    let end = CELLS << finest;
    let [columns, rows] = if finest == last {
        of_tiles(last)
    } else {
        [0, 1].map(|i| {
            let places = [on[i].start * end as f64, on[i].end * end as f64];
            (places[0].floor() as usize).saturating_sub(2)..(places[1].ceil() as usize + 3).min(end + 1)
        })
    };
    let (mut heights, mut of_picture) = (Vec::with_capacity(columns.len() * rows.len()), Vec::new());
    for row in rows.clone() {
        for column in columns.clone() {
            let (height, is_of_picture) = take(finest, column, row)?;
            heights.push(height);
            of_picture.push(is_of_picture);
        }
    }
    let mut all = vec![Heights { level: finest, window: Window::new(columns, rows, heights) }];
    for level in (place.first..finest).rev() {
        let finer = &all[all.len() - 1].window;
        // Where a level is only on the way to the last one there is no more of it than of the finer one.
        let [columns, rows] = if level > last {
            [&finer.columns, &finer.rows].map(|finer| finer.start / 2..finer.end.div_ceil(2) + 1)
        } else {
            of_tiles(level)
        };
        let known = |own: &Range<usize>, at: usize| (own.start..own.end).contains(&(2 * at).wrapping_sub(1)) && 2 * at + 1 < own.end;
        // An average is for what the picture has. What is beside it somebody else has said, and that is not made smoother here.
        let has_some = |column: usize, row: usize| {
            let first = |row: usize| (row - finer.rows.start) * finer.columns.len() + 2 * column - 1 - finer.columns.start;
            (2 * row - 1..2 * row + 2).any(|row| of_picture[first(row)..first(row) + 3].contains(&true))
        };
        let (mut heights, mut own) = (Vec::with_capacity(columns.len() * rows.len()), Vec::new());
        for row in rows.clone() {
            for column in columns.clone() {
                let is_average = known(&finer.columns, column) && known(&finer.rows, row) && has_some(column, row);
                let (height, is_of_picture) = if is_average { (finer.average(column, row), true) } else { take(level, column, row)? };
                heights.push(height);
                own.push(is_of_picture);
            }
        }
        of_picture = own;
        all.push(Heights { level, window: Window::new(columns, rows, heights) });
    }
    all.reverse();
    // Those between the last level and the finest one are of no more use.
    all.retain(|heights| heights.level <= last || heights.level == finest);
    Ok(all)
}

/// Goes over all tiles, each after the one that it is a quarter of. Gives away where it stands among those of its level, the
/// numbers that tell it, and the heights that come out of them, behind those of all tiles that it is in.
fn walk<'a>(
    place: &Place,
    steps: &[u16],
    of_level: &impl Fn(u8) -> &'a Heights,
    mut each: impl FnMut(Tile, usize, &[crate::pack::Number], &[Grid]) -> Result<(), String>,
) -> Result<(), String> {
    let mut teller = Teller::default();
    let mut grids = vec![Grid::flat(); steps.len()];
    let mut waiting: Vec<Tile> = place.tiles(place.first).collect();
    waiting.reverse();
    while let Some(tile) = waiting.pop() {
        let level = usize::from(tile.level - place.first);
        let places = |at: u32| at as usize * CELLS..at as usize * CELLS + SIDE;
        let heights = of_level(tile.level).window.part(places(tile.x), places(tile.y));
        let (coarser, own) = grids.split_at_mut(level);
        let quarter = tile.within().map_or(0, |(_, quarter)| quarter);
        let numbers = teller.tell(tile, heights.all(), coarser.last().map(|coarser| (coarser, quarter)), steps[level], &mut own[0])?;
        each(tile, place.of(tile).ok_or(LOST)?, numbers, &grids[..=level])?;
        if level + 1 < steps.len() {
            waiting.extend([3, 2, 1, 0].map(|i| tile.quarter(i)).into_iter().filter(|quarter| place.of(*quarter).is_some()));
        }
    }
    Ok(())
}
