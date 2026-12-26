//! The heights of a picture of the Earth, on the grids of the tiles of every level.
//!
//! On the finest level a height is taken from the picture: between the centres of the four cells
//! around its place. On every other one it is an average over the next finer level: of each of the
//! four cells there that meet at its place, the average of the corners. So the place itself counts
//! four times, those beside it twice, and those at the corners once. No average is beyond what it
//! is made of, and a level has the same mean height as the next finer one.
//!
//! On the edge of a face two of the four cells are on another face, and at a corner of the cube
//! only three meet, each on a face of its own. Every face averages what is on it, on all levels, as
//! if there were nothing beyond. For its edges the averages of the two faces, at its corners those of
//! the three, are averaged in the end. That gives the same as if every level had looked beyond.

use atlas_geo::cube::{ABOVE, BELOW, FACES, LEFT, RIGHT, Tile, from_face};
use atlas_geo::heights::{Bounds, CELLS, MAX_LEVELS, POSSIBLE, SIDE};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
use std::ops::Range;

/// Heights are whole numbers here too, so many to a metre: a sum of them does not depend on the
/// order, and what two faces share is the same for both.
pub const FINE: i32 = 4096;

/// Heights of the whole Earth in cells of equal degrees. The first cell begins at 180 degrees west
/// and at the north pole; a row goes east, and the next one is south of it. The picture is cut into
/// square parts in the same order. Those at its right and at its lower end have only the cells that
/// are in the picture.
pub struct Picture<'a> {
    /// Cells to a degree, both ways.
    pub per_degree: u32,
    /// Cells along a side of a part.
    pub side: u32,
    /// So many bytes of it may stay in memory. (Four parts at least do.)
    pub kept: usize,
    /// Reads a part: metres, row by row. A part may be asked for again.
    pub part: &'a mut dyn FnMut(usize) -> Result<Vec<f32>, String>,
}

/// The lowest and the highest height of every tile of a level, in the order of [`Tile::number`].
#[derive(Clone)]
pub struct Extents(Vec<[i32; 2]>);

/// Of a tile without heights.
const NOTHING: [i32; 2] = [i32::MAX, i32::MIN];

/// What holds both.
fn joined([low, high]: [i32; 2], [other_low, other_high]: [i32; 2]) -> [i32; 2] {
    [low.min(other_low), high.max(other_high)]
}

impl Extents {
    pub fn new(level: u8) -> Self {
        Self(vec![NOTHING; usize::from(FACES) << (2 * level)])
    }

    pub fn widen(&mut self, tile: Tile, by: [i32; 2]) {
        let own = &mut self.0[tile.number() as usize];
        *own = joined(*own, by);
    }

    pub fn widen_all(&mut self, by: &Self) {
        self.0.iter_mut().zip(&by.0).for_each(|(own, by)| *own = joined(*own, *by));
    }

    /// Of all tiles together.
    pub fn whole(&self) -> [i32; 2] {
        self.0.iter().copied().fold(NOTHING, joined)
    }

    /// Of the next coarser level.
    pub fn coarser(&self) -> Self {
        Self(self.0.chunks(4).map(|quarters| quarters.iter().copied().fold(NOTHING, joined)).collect())
    }

    /// In whole metres, which do not leave anything out.
    pub fn bounds(&self) -> Vec<Bounds> {
        let metres = |[low, high]: &[i32; 2]| Bounds { lowest: low.div_euclid(FINE) as i16, highest: -(-high).div_euclid(FINE) as i16 };
        self.0.iter().map(metres).collect()
    }
}

/// A picture of which only some parts are in memory.
struct Parts<'a> {
    picture: Picture<'a>,
    /// Cells of the whole picture, and parts in a row.
    columns: usize,
    rows: usize,
    across: usize,
    kept: Vec<Option<Vec<f32>>>,
    /// When a part was used last, by a clock that goes on whenever one is read.
    used: Vec<u64>,
    clock: u64,
    /// The mean of the first row and of the last one. That is what the poles have.
    poles: [f64; 2],
    /// Of the tiles of the finest level: all cells that have their centre in it, and all heights on
    /// its grid.
    extents: Extents,
    finest: u8,
    /// Whose cells are in these.
    seen: Vec<bool>,
}

impl<'a> Parts<'a> {
    fn new(picture: Picture<'a>, finest: u8) -> Result<Self, String> {
        let [columns, rows] = [360, 180].map(|degrees| degrees * picture.per_degree as usize);
        let side = picture.side as usize;
        let across = columns.div_ceil(side);
        let count = across * rows.div_ceil(side);
        let mut parts = Self {
            picture,
            columns,
            rows,
            across,
            kept: vec![None; count],
            used: vec![0; count],
            clock: 0,
            poles: [0.0; 2],
            extents: Extents::new(finest),
            finest,
            seen: vec![false; count],
        };
        for (pole, row) in [0, rows - 1].into_iter().enumerate() {
            let mut sum = 0.0;
            for column in 0..columns {
                sum += parts.two(column, row)?[0];
            }
            parts.poles[pole] = sum / columns as f64;
        }
        Ok(parts)
    }

    /// The heights of a cell and of the next one in its row, behind the last of which comes the first.
    fn two(&mut self, column: usize, row: usize) -> Result<[f64; 2], String> {
        let side = self.picture.side as usize;
        let at = column % side;
        let width = side.min(self.columns - (column - at));
        let first = row % side * width + at;
        let part = self.part(row / side * self.across + column / side)?;
        let height = f64::from(part[first]);
        if at + 1 < width {
            return Ok([height, f64::from(part[first + 1])]);
        }
        // It is the first of its row in another part.
        let next = if column + 1 == self.columns { 0 } else { column + 1 };
        let width = side.min(self.columns - next);
        let part = self.part(row / side * self.across + next / side)?;
        Ok([height, f64::from(part[row % side * width])])
    }

    fn part(&mut self, part: usize) -> Result<&[f32], String> {
        if self.kept[part].is_none() {
            self.read(part)?;
        }
        self.used[part] = self.clock;
        self.kept[part].as_deref().ok_or_else(|| "a part of a picture that is not there".into())
    }

    fn read(&mut self, part: usize) -> Result<(), String> {
        let heights = (self.picture.part)(part)?;
        let side = self.picture.side as usize;
        let [left, top] = [part % self.across * side, part / self.across * side];
        let [width, height] = [side.min(self.columns - left), side.min(self.rows - top)];
        if heights.len() != width * height {
            return Err(format!("part {part} of the picture has {} cells instead of {}", heights.len(), width * height));
        }
        let possible = f32::from(*POSSIBLE.start())..=f32::from(*POSSIBLE.end());
        if let Some(metres) = heights.iter().find(|metres| !possible.contains(metres)) {
            return Err(format!("a height of {metres} m in part {part} of the picture"));
        }
        if !self.seen[part] {
            self.seen[part] = true;
            let degrees = |cell: usize| (cell as f64 + 0.5) / f64::from(self.picture.per_degree);
            let columns: Vec<(f64, f64)> = (left..left + width).map(|column| (degrees(column) - 180.0).to_radians().sin_cos()).collect();
            for (row, heights) in (top..).zip(heights.chunks(width)) {
                let (up, out) = (90.0 - degrees(row)).to_radians().sin_cos();
                for ((sin, cos), metres) in columns.iter().zip(heights) {
                    let (tile, _) = Tile::seen(DVec3::new(out * cos, out * sin, up * (WGS84_B / WGS84_A)), self.finest);
                    let fine = f64::from(*metres) * f64::from(FINE);
                    self.extents.widen(tile, [fine.floor() as i32, fine.ceil() as i32]);
                }
            }
        }
        // The one that nobody has asked for since long goes.
        let kept = || (0..self.kept.len()).filter(|i| self.kept[*i].is_some());
        let most = (self.picture.kept / (4 * side * side)).max(4);
        let oldest = if kept().count() < most { None } else { kept().min_by_key(|i| self.used[*i]) };
        if let Some(oldest) = oldest {
            self.kept[oldest] = None;
        }
        self.kept[part] = Some(heights);
        self.clock += 1;
        Ok(())
    }

    /// The height at the place that is seen from the centre in the direction `s` (unit space), in
    /// metres.
    fn height(&mut self, s: DVec3) -> Result<f64, String> {
        let cells = f64::from(self.picture.per_degree);
        let east = s.y.atan2(s.x).to_degrees();
        let north = (s.z * (WGS84_A / WGS84_B)).atan2((s.x * s.x + s.y * s.y).sqrt()).to_degrees();
        // From the centre of the first cell on.
        let [x, y] = [(east + 180.0) * cells - 0.5, (90.0 - north) * cells - 0.5];
        let [column, row] = [x.floor(), y.floor()];
        let last = (self.rows - 1) as f64;
        // From the first and the last row to the pole is only half a cell.
        let down = if row < 0.0 {
            2.0 * y + 1.0
        } else if row >= last {
            2.0 * (y - last)
        } else {
            y - row
        };
        let upper = self.between(column as i64, row as i64, x - column)?;
        let lower = self.between(column as i64, row as i64 + 1, x - column)?;
        Ok(upper * (1.0 - down) + lower * down)
    }

    /// Between a cell and the next one in its row. Before the first row is the north pole, behind the
    /// last one the south pole.
    fn between(&mut self, column: i64, row: i64, x: f64) -> Result<f64, String> {
        let Some(row) = usize::try_from(row).ok().filter(|row| *row < self.rows) else {
            return Ok(self.poles[usize::from(row >= 0)]);
        };
        let [left, right] = self.two(column.rem_euclid(self.columns as i64) as usize, row)?;
        Ok(left * (1.0 - x) + right * x)
    }
}

/// The first level whose cells are as small as those of a picture with so many to a degree.
pub fn finest_for(per_degree: u32) -> Result<u8, String> {
    // In the middle of a face, where they are largest.
    let cell = (1.0 / f64::from(per_degree)).to_radians();
    Ok((0..MAX_LEVELS).find(|level| 2.0 / (CELLS << level) as f64 <= cell).ok_or("a picture with cells of less than 3 m")?)
}

/// Heights of a part of a face on one level: of so many columns and rows of places, row by row.
pub struct Window {
    pub columns: Range<usize>,
    pub rows: Range<usize>,
    heights: Vec<i32>,
}

impl Window {
    /// The heights of one of its rows, at all of its columns.
    pub fn row(&self, row: usize) -> &[i32] {
        &self.heights[(row - self.rows.start) * self.columns.len()..][..self.columns.len()]
    }

    fn holds(&self, columns: &Range<usize>, rows: &Range<usize>) -> bool {
        let within = |own: &Range<usize>, other: &Range<usize>| own.start <= other.start && other.end <= own.end;
        within(&self.columns, columns) && within(&self.rows, rows)
    }

    pub fn new(columns: Range<usize>, rows: Range<usize>, heights: Vec<i32>) -> Self {
        assert_eq!(heights.len(), columns.len() * rows.len());
        Self { columns, rows, heights }
    }

    /// Changes a height.
    pub fn set(&mut self, column: usize, row: usize, height: i32) {
        self.heights[(row - self.rows.start) * self.columns.len() + column - self.columns.start] = height;
    }

    /// Takes the heights of another one wherever that has some.
    pub fn put(&mut self, other: &Self) {
        let columns = self.columns.start.max(other.columns.start)..self.columns.end.min(other.columns.end);
        for row in self.rows.start.max(other.rows.start)..self.rows.end.min(other.rows.end) {
            if !columns.is_empty() {
                let to = (row - self.rows.start) * self.columns.len() + columns.start - self.columns.start;
                self.heights[to..to + columns.len()]
                    .copy_from_slice(&other.row(row)[columns.start - other.columns.start..][..columns.len()]);
            }
        }
    }

    /// All of them, row by row.
    pub fn all(&self) -> &[i32] {
        &self.heights
    }

    pub fn part(&self, columns: Range<usize>, rows: Range<usize>) -> Self {
        let from = columns.start - self.columns.start;
        let heights = rows.clone().flat_map(|row| &self.row(row)[from..from + columns.len()]).copied().collect();
        Self { columns, rows, heights }
    }

    /// The average at a place of the next coarser level that has all nine around it here.
    pub fn average(&self, column: usize, row: usize) -> i32 {
        self.averages(column..column + 1, row..row + 1, usize::MAX).heights[0]
    }

    /// The averages at these places of the next coarser level. `last` is the last column and row of
    /// this one. Beyond that and before the first is nothing: what is on the other side counts for
    /// both.
    fn averages(&self, columns: Range<usize>, rows: Range<usize>, last: usize) -> Self {
        let beside = |at: usize| [if at == 0 { 1 } else { at - 1 }, if at == last { last - 1 } else { at + 1 }];
        let mut heights = Vec::with_capacity(columns.len() * rows.len());
        for row in rows.clone() {
            let [below, above] = beside(2 * row).map(|row| self.row(row));
            let here = self.row(2 * row);
            for column in columns.clone() {
                let at = 2 * column - self.columns.start;
                let [left, right] = beside(2 * column).map(|column| column - self.columns.start);
                let along = |row: &[i32]| row[left] + 2 * row[at] + row[right];
                heights.push((along(below) + 2 * along(here) + along(above) + 8) >> 4);
            }
        }
        Self { columns, rows, heights }
    }
}

/// The heights of a picture on all levels up to the first one whose cells are as small as those of the
/// picture: from south to north everywhere, from west to east up to 50 degrees north and south. Closer
/// to the poles the picture has more cells side by side than any level has places.
pub struct Ground<'a> {
    parts: Parts<'a>,
    finest: u8,
    /// Every level up to two before the finest, face by face. The others are made when they are
    /// asked for: they would be the larger part by far.
    levels: Vec<Vec<Window>>,
    /// For every level before the finest what is on the four sides of each face.
    edges: Vec<Vec<[Vec<i32>; 4]>>,
    /// What was taken from the picture last, and for which face. After a tile of the last level but one
    /// its quarters are asked for.
    taken: (u8, Window),
}

impl<'a> Ground<'a> {
    pub fn new(picture: Picture<'a>) -> Result<Self, String> {
        if picture.per_degree == 0 || picture.side == 0 {
            return Err("a picture without cells".into());
        }
        let finest = finest_for(picture.per_degree)?;
        let nothing = Window { columns: 0..0, rows: 0..0, heights: Vec::new() };
        let mut ground = Self { parts: Parts::new(picture, finest)?, finest, levels: Vec::new(), edges: Vec::new(), taken: (0, nothing) };
        if finest >= 2 {
            ground.levels = ground.coarse(finest - 2)?;
        }
        for level in 0..finest {
            let edges = ground.edges_of(level)?;
            ground.edges.push(edges);
        }
        Ok(ground)
    }

    pub fn finest(&self) -> u8 {
        self.finest
    }

    /// Of every tile of the finest level: what is on its grid, and all cells of the picture that have
    /// their centre in it. Every tile must have been asked for, on whatever level.
    pub fn extents(&mut self) -> Result<Extents, String> {
        for part in 0..self.parts.seen.len() {
            if !self.parts.seen[part] {
                self.parts.read(part)?;
            }
        }
        Ok(self.parts.extents.clone())
    }

    /// The heights of a tile, row by row from below.
    pub fn tile(&mut self, tile: Tile) -> Result<Vec<i32>, String> {
        let places = |at: u32| at as usize * CELLS..at as usize * CELLS + SIDE;
        let mut heights = self.window(tile.face, tile.level, places(tile.x), places(tile.y))?.heights;
        if let Some(edges) = self.edges.get(usize::from(tile.level)) {
            let last = (1 << tile.level) - 1;
            for (side, on_edge) in [(RIGHT, tile.x == last), (LEFT, tile.x == 0), (ABOVE, tile.y == last), (BELOW, tile.y == 0)] {
                let along = places(if side < ABOVE { tile.y } else { tile.x });
                for (i, height) in edges[usize::from(tile.face)][usize::from(side)][along].iter().enumerate().filter(|_| on_edge) {
                    heights[match side {
                        RIGHT => i * SIDE + CELLS,
                        LEFT => i * SIDE,
                        ABOVE => CELLS * SIDE + i,
                        _ => i,
                    }] = *height;
                }
            }
        }
        Ok(heights)
    }

    /// Goes over all heights of the finest level in the place of a tile, borders included, in windows
    /// that are not too large to have in memory.
    pub fn finest_in(&mut self, tile: Tile, mut each: impl FnMut(&Window)) -> Result<(), String> {
        let finer = self.finest - tile.level;
        let (cells, part) = (CELLS << finer, CELLS << finer.min(2));
        let [left, below] = [tile.x, tile.y].map(|at| at as usize * cells);
        for rows in (below..below + cells).step_by(part) {
            for columns in (left..left + cells).step_by(part) {
                each(&self.window(tile.face, self.finest, columns..columns + part + 1, rows..rows + part + 1)?);
            }
        }
        Ok(())
    }

    /// The whole faces up to a level, which is made from the finest one in parts.
    fn coarse(&mut self, level: u8) -> Result<Vec<Vec<Window>>, String> {
        let last = CELLS << level;
        let mut faces = Vec::new();
        for face in 0..FACES {
            let mut whole = Window { columns: 0..last + 1, rows: 0..last + 1, heights: vec![0; (last + 1) * (last + 1)] };
            for rows in (0..last).step_by(CELLS) {
                for columns in (0..last).step_by(CELLS) {
                    let part = self.window(face, level, columns..columns + SIDE, rows..rows + SIDE)?;
                    for row in rows..rows + SIDE {
                        whole.heights[row * (last + 1) + columns..][..SIDE].copy_from_slice(part.row(row));
                    }
                }
            }
            faces.push(whole);
        }
        let mut levels = vec![faces];
        for level in (0..level).rev() {
            let end = (CELLS << level) + 1;
            let coarser = levels[levels.len() - 1].iter().map(|face| face.averages(0..end, 0..end, 2 * (end - 1))).collect();
            levels.push(coarser);
        }
        levels.reverse();
        Ok(levels)
    }

    /// A part of a face as if there were nothing beyond its edges.
    fn window(&mut self, face: u8, level: u8, columns: Range<usize>, rows: Range<usize>) -> Result<Window, String> {
        if let Some(faces) = self.levels.get(usize::from(level)) {
            return Ok(faces[usize::from(face)].part(columns, rows));
        }
        if level == self.finest {
            if self.taken.0 != face || !self.taken.1.holds(&columns, &rows) {
                self.taken = (face, self.take(face, columns.clone(), rows.clone())?);
            }
            return Ok(self.taken.1.part(columns, rows));
        }
        let last = CELLS << (level + 1);
        let finer = |places: &Range<usize>| (2 * places.start).saturating_sub(1)..(2 * places.end).min(last + 1);
        Ok(self.window(face, level + 1, finer(&columns), finer(&rows))?.averages(columns, rows, last))
    }

    /// The same on the finest level, out of the picture.
    fn take(&mut self, face: u8, columns: Range<usize>, rows: Range<usize>) -> Result<Window, String> {
        let last = CELLS << self.finest;
        let on_face = |at: usize| 2.0 * at as f64 / last as f64 - 1.0;
        // A place on a border is in the tiles on both sides of it.
        let tiles = |at: usize| at.saturating_sub(1) / CELLS..=(at / CELLS).min(last / CELLS - 1);
        let mut heights = Vec::with_capacity(columns.len() * rows.len());
        for row in rows.clone() {
            for column in columns.clone() {
                let metres = self.parts.height(from_face(face, DVec3::new(on_face(column), on_face(row), 1.0)))?;
                heights.push((metres * f64::from(FINE)).round() as i32);
            }
            let here = &heights[heights.len() - columns.len()..];
            for x in *tiles(columns.start).start()..=*tiles(columns.end - 1).end() {
                let within = (x * CELLS).max(columns.start)..(x * CELLS + SIDE).min(columns.end);
                let of_tile = here[within.start - columns.start..within.end - columns.start].iter().map(|height| [*height; 2]);
                let extent = of_tile.fold(NOTHING, joined);
                for y in tiles(row) {
                    self.parts.extents.widen(Tile { level: self.finest, face, x: x as u32, y: y as u32 }, extent);
                }
            }
        }
        Ok(Window { columns, rows, heights })
    }

    /// What is on the sides of the faces on a level, by [`Tile::beside`]'s count.
    fn edges_of(&mut self, level: u8) -> Result<Vec<[Vec<i32>; 4]>, String> {
        let last = CELLS << level;
        let mut own = Vec::new();
        for face in 0..FACES {
            let mut sides = [const { Vec::new() }; 4];
            for (side, heights) in (RIGHT..=BELOW).zip(&mut sides) {
                let [across, along] = [if side % 2 == 0 { last..last + 1 } else { 0..1 }, 0..last + 1];
                let [columns, rows] = if side < ABOVE { [across, along] } else { [along, across] };
                *heights = self.window(face, level, columns, rows)?.heights;
            }
            own.push(sides);
        }
        // What the face on the other side of a side has there.
        let beyond = |face: u8, side: u8, at: usize| {
            let (other, back) = Tile::whole(face).beside(side);
            own[usize::from(other.face)][usize::from(back)][at]
        };
        let edge = |face: u8, side: u8| {
            let own = &own[usize::from(face)][usize::from(side)];
            let mut both: Vec<i32> = own.iter().enumerate().map(|(at, height)| (height + beyond(face, side, at) + 1) >> 1).collect();
            // At its ends begins another side, and there is a third face.
            let ends = if side < ABOVE { [BELOW, ABOVE] } else { [LEFT, RIGHT] };
            for (at, other_side) in [0, last].into_iter().zip(ends) {
                let three = own[at] + beyond(face, side, at) + beyond(face, other_side, if side % 2 == 0 { last } else { 0 });
                both[at] = (2 * three + 3).div_euclid(6);
            }
            both
        };
        Ok((0..FACES).map(|face| [RIGHT, LEFT, ABOVE, BELOW].map(|side| edge(face, side))).collect())
    }
}
