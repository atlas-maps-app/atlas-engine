//! Several maps of the same ground as one: surveys with cells of a few metres, and around them and where they have nothing the picture of a
//! part of the Earth (`part.rs`).
//!
//! A survey is taken on the first level whose cells are nowhere longer than its own, between the four of its cells around a place. That
//! level is never written. Every coarser one is an average of the next finer one, wherever some of what is in it is a survey's, and else
//! what the picture says there. So a height stands for what lies in its cell, on every level.
//!
//! - **From one map to the next** it goes over [`BORDER`] metres. Where a survey has no cell, or less than one cell away from there, it
//!   says nothing. From there on it counts more and more.
//! - **The sea** is where the picture has it, for in a survey it can be anything: waves, and clouds. But the picture's cells are ten times as wide. So
//!   up to [`NEAR`] metres from its shore, on both sides, the survey says where the sea is, and the picture how sure it has to be of land: where all
//!   four cells around a place are the sea's, whatever is no higher than [`ROCK`] is sea, where none is, whatever is no higher than [`SHORE`],
//!   and in between it goes from one to the other. Everywhere else on land it is land, and above 0.
//! - **What heights are over** is the caller's to say for each survey. By so much they are lowered before anything else happens.
//!
//! Where a place is on the plane of a survey is worked out for every 32nd column and row, and goes straight in between: over 50 m that is
//! wrong by less than a tenth of a millimetre. The columns and rows are always the same ones, so everybody gets the same height for a place.

use crate::ground::{FINE, Window};
use crate::part::{Around as Beside, Cutout, Heights, bounds_on};
use crate::planes::{from_plane, to_plane};
use atlas_gate::tiff::Plane;
use atlas_geo::cube::{Tile, from_face, to_unit};
use atlas_geo::heights::{CELLS, POSSIBLE};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, geodetic_to_ecef};
use atlas_math::DVec3;
use std::ops::Range;
use std::rc::Rc;

/// Over so many metres one map becomes the next.
pub const BORDER: f64 = 100.0;
/// What a survey has on a shore no higher than this is water, and land is never lower, in metres. (Those who make ArcticDEM put the sea where
/// the geoid is, and are within 7 cm of it nearly everywhere.)
pub const SHORE: f64 = 0.1;
/// What a survey has higher than that in the sea of the picture is land that the picture does not know, in metres. (Around the islands of Lofoten
/// ArcticDEM has the sea up to 2 m too high.)
pub const ROCK: f64 = 3.0;
/// So far from the shore of the picture there can be another one, in metres.
const NEAR: f64 = 100.0;
/// It is known for squares of so many cells whether a survey has all of them.
const BLOCK: i64 = 16;
/// Every so many places it is worked out where they are.
const APART: usize = 32;
/// Finer than on this level no survey is taken: cells of 1.5 m in the middle of a face.
const FINEST: u8 = 16;
/// The surveys are gone over tile by tile of this level.
pub const BY: u8 = 12;

/// Heights of a part of the ground in square cells on a plane, in pieces.
pub struct Survey<'a> {
    pub plane: Plane,
    /// How wide a cell is, in metres.
    pub cell: f64,
    /// Which cells each piece has.
    pub pieces: Vec<Piece>,
    /// Reads a piece: metres, row by row from above, and what is no number where there is no height. It may be asked for again.
    pub read: &'a mut dyn FnMut(usize) -> Result<Vec<f32>, String>,
    /// By how much the heights are too high at a latitude and a longitude (in degrees), because they are over something else than the
    /// geoid.
    pub over: &'a dyn Fn(f64, f64) -> Result<f64, String>,
    /// So many bytes of it may stay in memory.
    pub kept: usize,
}

/// A rectangle of cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// What [`Survey::read`] is asked for.
    pub number: usize,
    /// The column and the row of its upper left cell, from the plane's own zero on to the right and down.
    pub first: [i64; 2],
    pub columns: usize,
    pub rows: usize,
}

/// A rectangle in degrees: from its south-western corner to the north-eastern one, each longitude first.
pub type Rectangle = [[f64; 2]; 2];

impl Piece {
    /// Which of these columns and rows it has, if any.
    fn within(&self, columns: &Range<i64>, rows: &Range<i64>) -> Option<[Range<i64>; 2]> {
        let columns = columns.start.max(self.first[0])..columns.end.min(self.first[0] + self.columns as i64);
        let rows = rows.start.max(self.first[1])..rows.end.min(self.first[1] + self.rows as i64);
        (!columns.is_empty() && !rows.is_empty()).then_some([columns, rows])
    }
}

impl Survey<'_> {
    /// Where on a face of the cube a piece is, in parts of the face.
    pub fn on_a_face(&self, piece: &Piece, face: u8) -> Result<[Range<f64>; 2], String> {
        // (Its sides are bent there, but by less than a centimetre for a kilometre.)
        let corners = [[0, 0], [piece.columns, 0], [0, piece.rows], [piece.columns, piece.rows]].map(|[column, row]| {
            let at = [(piece.first[0] + column as i64) as f64 * self.cell, (piece.first[1] + row as i64) as f64 * -self.cell];
            to_unit(geodetic_to_ecef(from_plane(self.plane, at, 0.0)))
        });
        bounds_on(face, corners.into_iter()).ok_or_else(|| "a survey that is not on the face of the cube on which the picture is".into())
    }
}

/// Where places of a level are, for some columns and rows of [`APART`]: any numbers that change evenly from one to the next.
struct Net<const N: usize> {
    first: [usize; 2],
    columns: usize,
    knots: Vec<[f64; N]>,
}

impl<const N: usize> Net<N> {
    fn new(
        columns: &Range<usize>,
        rows: &Range<usize>,
        mut at: impl FnMut(usize, usize) -> Result<[f64; N], String>,
    ) -> Result<Self, String> {
        let [across, along] = [columns, rows].map(|places| places.start / APART..(places.end - 1) / APART + 2);
        let mut knots = Vec::with_capacity(across.len() * along.len());
        for row in along.clone() {
            for column in across.clone() {
                knots.push(at(column * APART, row * APART)?);
            }
        }
        Ok(Self { first: [across.start, along.start], columns: across.len(), knots })
    }

    /// What is at each place of a row, one after the other.
    fn row(&self, columns: Range<usize>, row: usize) -> impl Iterator<Item = [f64; N]> {
        let (from, down) = ((row / APART - self.first[1]) * self.columns, (row % APART) as f64 / APART as f64);
        let between = |a: [f64; N], b: [f64; N], x: f64| std::array::from_fn::<f64, N, _>(|i| a[i] + (b[i] - a[i]) * x);
        let mut knot = usize::MAX;
        let mut ends = [[0.0; N]; 2];
        columns.map(move |column| {
            let own = column / APART - self.first[0];
            if own != knot {
                knot = own;
                ends = [own, own + 1].map(|own| between(self.knots[from + own], self.knots[from + self.columns + own], down));
            }
            between(ends[0], ends[1], (column % APART) as f64 / APART as f64)
        })
    }
}

/// Longitude and latitude of a direction in degrees.
fn degrees(s: DVec3) -> [f64; 2] {
    [s.y.atan2(s.x).to_degrees(), (s.z * (WGS84_A / WGS84_B)).atan2((s.x * s.x + s.y * s.y).sqrt()).to_degrees()]
}

/// The direction of a place on a face.
pub fn direction(face: u8, level: u8, column: usize, row: usize) -> DVec3 {
    let on_face = |at: usize| 2.0 * at as f64 / (CELLS << level) as f64 - 1.0;
    from_face(face, DVec3::new(on_face(column), on_face(row), 1.0))
}

/// How much a survey counts: metres to where it has nothing, up to [`BORDER`] and a little more, at the corners of all blocks.
struct Weights {
    /// The first block, and how many there are.
    first: [i64; 2],
    columns: usize,
    rows: usize,
    far: Vec<f32>,
}

impl Weights {
    /// `whole` says of so many blocks from `first` on which ones the survey has whole.
    fn new(first: [i64; 2], columns: usize, whole: &[bool], cell: f64) -> Self {
        let rows = whole.len() / columns;
        let (wide, most) = (BLOCK as f64 * cell, BORDER + 2.0 * cell);
        let reach = (most / wide).ceil() as i64;
        let has = |x: i64, y: i64| x >= 0 && y >= 0 && x < columns as i64 && y < rows as i64 && whole[y as usize * columns + x as usize];
        let mut far = Vec::with_capacity((columns + 1) * (rows + 1));
        for y in 0..=rows as i64 {
            for x in 0..=columns as i64 {
                let mut nearest = most;
                for j in -reach..reach {
                    for i in -reach..reach {
                        // From the corner to the nearest point of a block.
                        let off = |i: i64| i.max(-i - 1).max(0) as f64 * wide;
                        let to = off(i).hypot(off(j));
                        if to < nearest && !has(x + i, y + j) {
                            nearest = to;
                        }
                    }
                }
                far.push(nearest as f32);
            }
        }
        Self { first, columns, rows, far }
    }

    /// From 0 to 1, at a place that is told in cells.
    fn at(&self, x: f64, y: f64, cell: f64) -> f64 {
        let [x, y] = [x / BLOCK as f64 - self.first[0] as f64, y / BLOCK as f64 - self.first[1] as f64];
        if !(0.0..self.columns as f64).contains(&x) || !(0.0..self.rows as f64).contains(&y) {
            return 0.0;
        }
        let (column, row) = (x as usize, y as usize);
        let [x, y] = [x - column as f64, y - row as f64];
        let at = |column: usize, row: usize| f64::from(self.far[row * (self.columns + 1) + column]);
        let along = |row: usize| at(column, row) * (1.0 - x) + at(column + 1, row) * x;
        ((along(row) * (1.0 - y) + along(row + 1) * y - cell) / BORDER).clamp(0.0, 1.0)
    }
}

/// A survey of which only some pieces are in memory.
struct Sheets<'a> {
    survey: Survey<'a>,
    weights: Weights,
    kept: Vec<Option<Rc<Vec<f32>>>>,
    /// When a piece was used last, by a clock that goes on whenever one is read, and how many bytes are in memory.
    used: Vec<u64>,
    clock: u64,
    bytes: usize,
}

impl<'a> Sheets<'a> {
    fn new(survey: Survey<'a>) -> Result<Self, String> {
        if survey.pieces.is_empty() || survey.pieces.iter().any(|piece| piece.columns == 0 || piece.rows == 0) {
            return Err("a survey without cells".into());
        }
        let count = survey.pieces.len();
        let blocks = |i: usize| {
            let first = survey.pieces.iter().map(|piece| piece.first[i]).min().unwrap_or(0);
            let end = survey.pieces.iter().map(|piece| piece.first[i] + [piece.columns, piece.rows][i] as i64).max().unwrap_or(0);
            first.div_euclid(BLOCK)..(end - 1).div_euclid(BLOCK) + 1
        };
        let [across, along] = [blocks(0), blocks(1)];
        let columns = (across.end - across.start) as usize;
        let mut cells = vec![0u16; columns * (along.end - along.start) as usize];
        let (first, cell) = ([across.start, along.start], survey.cell);
        let nothing = Weights { first, columns: 0, rows: 0, far: Vec::new() };
        let mut sheets = Self { survey, weights: nothing, kept: vec![None; count], used: vec![0; count], clock: 0, bytes: 0 };
        for i in 0..count {
            let (piece, heights) = (sheets.survey.pieces[i], sheets.piece(i)?);
            for (row, of_row) in (piece.first[1]..).zip(heights.chunks(piece.columns)) {
                for (column, _) in (piece.first[0]..).zip(of_row).filter(|(_, height)| !height.is_nan()) {
                    let [x, y] = [column.div_euclid(BLOCK) - first[0], row.div_euclid(BLOCK) - first[1]].map(|at| at as usize);
                    cells[y * columns + x] += 1;
                }
            }
        }
        // (Whoever has a cell twice counts it twice.)
        let whole = (BLOCK * BLOCK) as u16;
        if cells.iter().any(|cells| *cells > whole) {
            return Err("pieces of a survey that lie on each other".into());
        }
        let whole: Vec<bool> = cells.iter().map(|cells| *cells == whole).collect();
        sheets.weights = Weights::new(first, columns, &whole, cell);
        Ok(sheets)
    }

    fn piece(&mut self, i: usize) -> Result<Rc<Vec<f32>>, String> {
        if let Some(heights) = &self.kept[i] {
            self.used[i] = self.clock;
            return Ok(heights.clone());
        }
        let Piece { number, columns, rows, .. } = self.survey.pieces[i];
        let heights = (self.survey.read)(number)?;
        if heights.len() != columns * rows {
            return Err(format!("piece {number} of a survey has {} cells instead of {}", heights.len(), columns * rows));
        }
        // (Over the ellipsoid the ground can be a hundred metres higher or lower.)
        let possible = f32::from(*POSSIBLE.start())..=f32::from(*POSSIBLE.end());
        if let Some(metres) = heights.iter().find(|metres| !metres.is_nan() && !possible.contains(metres)) {
            return Err(format!("a height of {metres} m in piece {number} of a survey"));
        }
        self.bytes += 4 * heights.len();
        // Those that nobody has asked for since long go.
        while self.bytes > self.survey.kept {
            let kept = (0..self.kept.len()).filter(|i| self.kept[*i].is_some()).min_by_key(|i| self.used[*i]);
            let Some(oldest) = kept.and_then(|i| self.kept[i].take()) else { break };
            self.bytes -= 4 * oldest.len();
        }
        self.clock += 1;
        self.used[i] = self.clock;
        let heights = Rc::new(heights);
        self.kept[i] = Some(heights.clone());
        Ok(heights)
    }

    /// The heights of a rectangle of cells, and what is no number where there is none.
    fn cells(&mut self, columns: Range<i64>, rows: Range<i64>) -> Result<Vec<f32>, String> {
        let wide = (columns.end - columns.start) as usize;
        let mut out = vec![f32::NAN; wide * (rows.end - rows.start) as usize];
        for i in 0..self.survey.pieces.len() {
            let own = self.survey.pieces[i];
            let Some([across, along]) = own.within(&columns, &rows) else { continue };
            let (piece, long) = (self.piece(i)?, (across.end - across.start) as usize);
            for row in along {
                let from = (row - own.first[1]) as usize * own.columns + (across.start - own.first[0]) as usize;
                let to = (row - rows.start) as usize * wide + (across.start - columns.start) as usize;
                out[to..to + long].copy_from_slice(&piece[from..from + long]);
            }
        }
        Ok(out)
    }
}

/// Heights at places of a level, and which of them are a survey's, at least in part.
pub struct Taken {
    pub window: Window,
    pub own: Vec<bool>,
    /// The lowest and the highest height of all cells of surveys that are in these.
    pub extent: [f64; 2],
}

/// The surveys and the picture around them.
pub struct Surveys<'a, 'b> {
    /// The finest one first.
    sheets: Vec<Sheets<'a>>,
    cutout: &'b Cutout,
    shores: Shores,
    beside: Beside<'b>,
    face: u8,
    finest: u8,
}

impl<'a, 'b> Surveys<'a, 'b> {
    /// `surveys` are in the order in which they count: where the first one has a height no other one is asked, but for its border.
    pub fn new(surveys: Vec<Survey<'a>>, cutout: &'b Cutout, beside: Beside<'b>, face: u8) -> Result<Self, String> {
        let cell = surveys.iter().map(|survey| survey.cell).fold(f64::MAX, f64::min);
        // In the middle of a face, where they are largest.
        let finest = (BY + 1..=FINEST).find(|level| 2.0 * WGS84_A / (CELLS << level) as f64 <= cell);
        let finest = finest.ok_or_else(|| format!("no survey, or one with cells of {cell} m"))?;
        let sheets = surveys.into_iter().map(Sheets::new).collect::<Result<Vec<_>, _>>()?;
        Ok(Self { sheets, cutout, shores: Shores::new(cutout), beside, face, finest })
    }

    /// The level on which the surveys are taken.
    pub fn finest(&self) -> u8 {
        self.finest
    }

    /// The heights on the finest level, if there is anything of a survey in them.
    pub fn within(&mut self, columns: Range<usize>, rows: Range<usize>) -> Result<Option<Taken>, String> {
        if self.untouched(&columns, &rows)? { Ok(None) } else { self.take(columns, rows).map(Some) }
    }

    /// Whether no survey has a cell around these places.
    fn untouched(&self, columns: &Range<usize>, rows: &Range<usize>) -> Result<bool, String> {
        for i in 0..self.sheets.len() {
            let [across, along] = self.reach(i, columns, rows)?.1;
            if self.sheets[i].survey.pieces.iter().any(|piece| piece.within(&across, &along).is_some()) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Where places of the finest level are on the plane of a survey, in cells from the plane's own zero on, to the right and down. And
    /// which cells it takes for them.
    fn reach(&self, i: usize, columns: &Range<usize>, rows: &Range<usize>) -> Result<(Net<2>, [Range<i64>; 2]), String> {
        let (survey, cutout) = (&self.sheets[i].survey, self.cutout);
        let net = Net::new(columns, rows, |column, row| {
            let [lon, lat] = degrees(direction(self.face, self.finest, column, row));
            // On the Swiss plane 40 m of height are a millimetre.
            let height = cutout.between(cutout.cell([lon, lat])).unwrap_or(0.0);
            let [right, up] = to_plane(survey.plane, Geodetic::from_degrees(lat, lon, height));
            Ok([right / survey.cell, -up / survey.cell])
        })?;
        let cells = [0, 1].map(|i| {
            let [from, to] = net.knots.iter().fold([f64::MAX, f64::MIN], |[from, to], knot| [from.min(knot[i]), to.max(knot[i])]);
            (from - 1.0).floor() as i64..(to + 1.0).ceil() as i64 + 1
        });
        Ok((net, cells))
    }

    /// The heights on the finest level.
    pub fn take(&mut self, columns: Range<usize>, rows: Range<usize>) -> Result<Taken, String> {
        let (face, level, cutout) = (self.face, self.finest, self.cutout);
        let lon_lat = |column: usize, row: usize| degrees(direction(face, level, column, row));
        let net = Net::new(&columns, &rows, |column, row| Ok(cutout.cell(lon_lat(column, row))))?;
        let mut heights = Vec::with_capacity(columns.len() * rows.len());
        for row in rows.clone() {
            for (column, at) in columns.clone().zip(net.row(columns.clone(), row)) {
                heights.push(match cutout.between(at) {
                    Some(metres) => metres,
                    None => (self.beside)(direction(face, level, column, row))?,
                });
            }
        }
        let mut own = vec![false; heights.len()];
        let mut extent = [f64::MAX, f64::MIN];
        // The first one last, so nothing is over it.
        for i in (0..self.sheets.len()).rev() {
            let (on_plane, [across, along]) = self.reach(i, &columns, &rows)?;
            let sheets = &mut self.sheets[i];
            let cell = sheets.survey.cell;
            let cells = sheets.cells(across.clone(), along.clone())?;
            // (Then nobody has to know what its heights are over there, either.)
            if cells.iter().all(|height| height.is_nan()) {
                continue;
            }
            let too_high = Net::new(&columns, &rows, |column, row| {
                let [lon, lat] = lon_lat(column, row);
                Ok([(sheets.survey.over)(lat, lon)?])
            })?;
            let wide = (across.end - across.start) as usize;
            for (i, row) in rows.clone().enumerate() {
                let here = i * columns.len()..(i + 1) * columns.len();
                let places = on_plane.row(columns.clone(), row).zip(too_high.row(columns.clone(), row)).zip(net.row(columns.clone(), row));
                for ((([x, y], [over]), at), (height, own)) in places.zip(heights[here.clone()].iter_mut().zip(&mut own[here])) {
                    let weight = sheets.weights.at(x, y, cell);
                    if weight == 0.0 {
                        continue;
                    }
                    // Its height is that of the middle of a cell.
                    let [x, y] = [x - 0.5 - across.start as f64, y - 0.5 - along.start as f64];
                    let first = y as usize * wide + x as usize;
                    let four = [cells[first], cells[first + 1], cells[first + wide], cells[first + wide + 1]]
                        .map(|height| f64::from(height) - over);
                    let [x, y] = [x.fract(), y.fract()];
                    let metres = (four[0] * (1.0 - x) + four[1] * x) * (1.0 - y) + (four[2] * (1.0 - x) + four[3] * x) * y;
                    if metres.is_nan() {
                        continue;
                    }
                    let metres = match self.shores.at(at) {
                        Around::Sea => 0.0,
                        Around::Both if metres <= SHORE + (ROCK - SHORE) * cutout.sea(at) => 0.0,
                        Around::Both | Around::Land => {
                            extent = four.iter().fold(extent, |[low, high], height| [low.min(*height), high.max(*height)]);
                            metres.max(SHORE)
                        }
                        Around::Unknown => metres,
                    };
                    *height += (metres - *height) * weight;
                    *own = true;
                }
            }
        }
        let heights = heights.into_iter().map(|metres| (metres * f64::from(FINE)).round() as i32).collect();
        Ok(Taken { window: Window::new(columns, rows, heights), own, extent })
    }

    /// What the picture says at places of a level, or whoever is asked beside it.
    fn picture(&mut self, level: u8, columns: Range<usize>, rows: Range<usize>) -> Result<Vec<i32>, String> {
        let (face, cutout) = (self.face, self.cutout);
        let net = Net::new(&columns, &rows, |column, row| Ok(cutout.cell(degrees(direction(face, level, column, row)))))?;
        let mut heights = Vec::with_capacity(columns.len() * rows.len());
        for row in rows {
            for (column, at) in columns.clone().zip(net.row(columns.clone(), row)) {
                let metres = match cutout.between(at) {
                    Some(metres) => metres,
                    None => (self.beside)(direction(face, level, column, row))?,
                };
                heights.push((metres * f64::from(FINE)).round() as i32);
            }
        }
        Ok(heights)
    }

    /// The heights in the place of a tile of the level [`BY`], on all levels from this one to the last one before the finest.
    fn block(&mut self, tile: Tile) -> Result<Vec<Taken>, String> {
        // On every level one more on each side than the next coarser one asks for.
        let mut places = vec![[tile.x, tile.y].map(|at| at as usize * CELLS..(at as usize + 1) * CELLS + 1)];
        let mut beyond = false;
        for level in BY..self.finest {
            let last = CELLS << (level + 1);
            places.push(places[places.len() - 1].clone().map(|own| {
                beyond |= own.start == 0 || 2 * own.end > last + 1;
                (2 * own.start).saturating_sub(1)..(2 * own.end).min(last + 1)
            }));
        }
        let [columns, rows] = places.pop().ok_or("no level")?;
        if self.untouched(&columns, &rows)? {
            let finest = self.finest;
            let picture = |(level, [columns, rows]): (u8, [Range<usize>; 2])| {
                let heights = self.picture(level, columns.clone(), rows.clone())?;
                Ok(Taken { own: vec![false; heights.len()], window: Window::new(columns, rows, heights), extent: [f64::MAX, f64::MIN] })
            };
            return (BY..finest).zip(places).map(picture).collect();
        }
        if beyond {
            return Err("a survey at the edge of a face of the cube".into());
        }
        let mut taken = vec![self.take(columns, rows)?];
        for (level, [columns, rows]) in (BY..self.finest).zip(places).rev() {
            let picture = self.picture(level, columns.clone(), rows.clone())?;
            taken.push(coarser(&taken[taken.len() - 1], columns, rows, picture));
        }
        taken.reverse();
        taken.pop();
        Ok(taken)
    }

    /// Puts what the surveys say into the heights of all levels, of which `all` has those up to the one before [`BY`] already, out of the
    /// picture alone. `areas` are the tiles of the others: the first column and row, and how many there are.
    pub fn put_into(&mut self, all: &mut Vec<Heights>, areas: &[[[u32; 2]; 2]]) -> Result<Vec<bool>, String> {
        let first = all.len();
        for (level, [from, size]) in (BY..).zip(areas) {
            let [columns, rows] = [0, 1].map(|i| from[i] as usize * CELLS..(from[i] + size[i]) as usize * CELLS + 1);
            let nothing = vec![0; columns.len() * rows.len()];
            all.push(Heights { level, window: Window::new(columns, rows, nothing) });
        }
        let Some([[left, below], [columns, rows]]) = areas.first().copied() else { return Err("no tiles for the surveys".into()) };
        let wide = columns as usize * CELLS + 1;
        let mut own = vec![false; wide * (rows as usize * CELLS + 1)];
        for (x, y) in (0..rows).flat_map(|y| (0..columns).map(move |x| (x, y))) {
            let blocks = self.block(Tile { level: BY, face: self.face, x: left + x, y: below + y })?;
            for (row, of_row) in blocks[0].own.chunks(CELLS + 1).enumerate() {
                own[(y as usize * CELLS + row) * wide + x as usize * CELLS..][..CELLS + 1].copy_from_slice(of_row);
            }
            for (heights, block) in all[first..].iter_mut().zip(&blocks) {
                heights.window.put(&block.window);
            }
        }
        // From here on all heights of a level are in memory.
        let of_first = own.clone();
        for i in (0..first).rev() {
            let (coarse, finer) = all.split_at_mut(i + 1);
            let (coarse, finer) = (&mut coarse[i].window, &finer[0].window);
            let mut of_coarse = vec![false; coarse.columns.len() * coarse.rows.len()];
            for row in coarse.rows.clone() {
                let inside = |at: usize, finer: &Range<usize>| 2 * at > finer.start && 2 * at + 1 < finer.end;
                for column in coarse.columns.clone().filter(|column| inside(*column, &finer.columns) && inside(row, &finer.rows)) {
                    if any_of_nine(&own, finer, column, row) {
                        coarse.set(column, row, finer.average(column, row));
                        of_coarse[(row - coarse.rows.start) * coarse.columns.len() + column - coarse.columns.start] = true;
                    }
                }
            }
            own = of_coarse;
        }
        Ok(of_first)
    }
}

/// Whether one of the nine finer places around a place is a survey's.
fn any_of_nine(own: &[bool], finer: &Window, column: usize, row: usize) -> bool {
    let first = |row: usize| (row - finer.rows.start) * finer.columns.len() + 2 * column - 1 - finer.columns.start;
    (2 * row - 1..2 * row + 2).any(|row| own[first(row)..first(row) + 3].contains(&true))
}

/// The next coarser level: averages where there is anything of a survey, and elsewhere what the picture says.
fn coarser(finer: &Taken, columns: Range<usize>, rows: Range<usize>, picture: Vec<i32>) -> Taken {
    let (mut window, mut own) = (Window::new(columns.clone(), rows.clone(), picture), Vec::new());
    for row in rows {
        for column in columns.clone() {
            let is_own = any_of_nine(&finer.own, &finer.window, column, row);
            if is_own {
                window.set(column, row, finer.window.average(column, row));
            }
            own.push(is_own);
        }
    }
    Taken { window, own, extent: finer.extent }
}

/// What the picture has around a place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Around {
    /// Nothing but the sea, up to [`NEAR`] metres from there.
    Sea,
    Land,
    Both,
    /// There is no picture, or land that is lower than the sea and far from it.
    Unknown,
}

/// That for each square between four heights of the picture.
struct Shores {
    columns: usize,
    rows: usize,
    around: Vec<Around>,
}

impl Shores {
    fn new(cutout: &Cutout) -> Self {
        let (across, along) = (cutout.columns, cutout.rows());
        // Along a parallel a degree is shorter: here where the picture is, in its middle.
        let middle = cutout.first[1] - 0.5 * (along - 1) as f64 / f64::from(cutout.per_degree[1]);
        let degree = WGS84_A.to_radians();
        let per_metre = [f64::from(cutout.per_degree[0]) / (degree * middle.to_radians().cos()), f64::from(cutout.per_degree[1]) / degree];
        let reach = per_metre.map(|per_metre| (NEAR * per_metre).ceil() as usize);
        // How many of all heights above and to the left of one are the sea's.
        let mut before = vec![0u32; (across + 1) * (along + 1)];
        for row in 0..along {
            let mut of_row = 0;
            for column in 0..across {
                of_row += u32::from(cutout.heights[row * across + column] == 0.0);
                before[(row + 1) * (across + 1) + column + 1] = before[row * (across + 1) + column + 1] + of_row;
            }
        }
        let mut around = Vec::with_capacity((across - 1) * (along - 1));
        for row in 0..along - 1 {
            for column in 0..across - 1 {
                let [left, above] = [column.saturating_sub(reach[0]), row.saturating_sub(reach[1])];
                let [right, below] = [(column + 2 + reach[0]).min(across), (row + 2 + reach[1]).min(along)];
                let at = |column: usize, row: usize| before[row * (across + 1) + column];
                let sea = at(right, below) + at(left, above) - at(right, above) - at(left, below);
                let first = row * across + column;
                let is_low = [0, 1, across, across + 1].iter().any(|i| cutout.heights[first + i] < 0.0);
                around.push(match sea as usize {
                    0 if is_low => Around::Unknown,
                    0 => Around::Land,
                    all if all == (right - left) * (below - above) => Around::Sea,
                    _ => Around::Both,
                });
            }
        }
        Self { columns: across - 1, rows: along - 1, around }
    }

    /// At a place that is told in columns and rows of the picture.
    fn at(&self, [x, y]: [f64; 2]) -> Around {
        if !(0.0..=self.columns as f64).contains(&x) || !(0.0..=self.rows as f64).contains(&y) {
            return Around::Unknown;
        }
        self.around[(y as usize).min(self.rows - 1) * self.columns + (x as usize).min(self.columns - 1)]
    }
}
