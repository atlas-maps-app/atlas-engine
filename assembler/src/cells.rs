//! Areas in the tiles of the last level, the cells. What the outlines in a cell are is worked out of what
//! touches it and of nothing else. So it is the same for everybody who knows that.
//!
//! In a cell all outlines are cut where they cross each other, and for each part it is counted how many
//! areas lie on both of its sides. A part that has some on one side only is an outline of all of them
//! together. The count begins at the lower left corner of the cell. How many areas hold that is known from
//! one place of which the map says it: every outline that is passed on the way from there to the corner
//! leads out of an area or into one.

use crate::grid::{Grid, long, numbered};
use crate::inside::Edge;
use crate::rim::{Field, Fields};
use crate::tiles::distance_squared;
use crate::union::{Spent, apart, sides};
use crate::ways::Step;
use crate::whole::{Point, Segment, on_a_face, on_the_map};
use atlas_geo::Place;
use atlas_geo::cube::{BELOW, FACES, RIGHT, Tile};

/// No segment.
const NONE: u32 = u32::MAX;
/// How far a place has to be from every outline, in units, if the map is asked what is there. On the globe an
/// outline is 5 mm at most beside where the map has it: 1.3 units at a corner of the cube, where they are
/// smallest, 3.9 mm. And all its places are on whole units, as is that place, each up to 0.71 units beside
/// where it was. That is 2.7 together.
const CLEAR: i64 = 4;
/// So many places are tried. (If half of what is looked at is close to outlines, one time in 10^19 none
/// of them is clear.)
const PLACES: u32 = 64;

/// From here on to the right so many areas more hold what is just above the lower side of a row of cells.
/// And then, once all are added up: so many in all.
#[derive(Clone, Copy, Debug)]
struct Change {
    face: u8,
    row: i64,
    x: i64,
    by: i32,
}

/// Where along a side of a cell it is inside, just in that cell, in units from the end of the side that is
/// further left, or lower.
#[derive(Clone, Copy, Debug)]
struct Along {
    cell: u64,
    side: u8,
    from: i64,
    to: i64,
    key: u32,
}

/// Areas in cells.
pub struct Cells {
    grid: Grid,
    fields: Fields,
    /// In the order of faces, rows and places.
    numbers: Vec<Change>,
    /// The cells that outlines pass, and where along their sides it is inside. All others are inside as a
    /// whole, or outside.
    passed: Vec<u64>,
    along: Vec<Along>,
}

/// A cell on its face, in units.
struct Square {
    low: [i64; 2],
    side: i64,
}

impl Square {
    /// How far round its border a point is, against the clock from the lower left corner. That corner
    /// itself comes last. `None` if it is not on the border.
    fn round(&self, p: Point) -> Option<i64> {
        let [x, y] = [0, 1].map(|axis| i64::from(p[axis]) - self.low[axis]);
        let far = [(y == 0 && x > 0, x), (x == self.side, self.side + y), (y == self.side, 3 * self.side - x), (x == 0, 4 * self.side - y)];
        far.into_iter().find(|(is_there, _)| *is_there).map(|(_, far)| far)
    }

    /// The point that is so far round.
    fn after(&self, round: i64) -> Point {
        let along = round % self.side;
        self.point(match round / self.side {
            0 => [along, 0],
            1 => [self.side, along],
            2 => [self.side - along, self.side],
            3 => [0, self.side - along],
            _ => [0, 0],
        })
    }

    fn point(&self, at: [i64; 2]) -> Point {
        [0, 1].map(|axis| (self.low[axis] + at[axis]) as i32)
    }

    /// The side on which two points are, if they are on one, and how far along it the first one of them is,
    /// and the other one.
    fn side_of(&self, two: [Point; 2]) -> Option<(u8, [i64; 2])> {
        let on = |axis: usize| two.map(|p| i64::from(p[axis]) - self.low[axis]);
        (0..2).find_map(|axis| {
            let [a, b] = on(axis);
            let is_low = a == 0;
            let mut along = on(1 - axis);
            along.sort_unstable();
            (a == b && (is_low || a == self.side)).then_some((2 * axis as u8 + u8::from(is_low), along))
        })
    }
}

/// What a segment changes for whoever passes it on the way to the right: one that goes up has its area on
/// the left, and that ends there.
fn to_the_right(segment: &Segment) -> i32 {
    if segment.to[1] > segment.from[1] { -1 } else { 1 }
}

/// For [`crate::union`] a face is a map like any other: up is north.
fn north_up([x, y]: Point) -> Place {
    Place::new(y, x).expect("a face has fewer units than a map has steps")
}

fn on_face(p: Place) -> Point {
    [p.lon(), p.lat()]
}

impl Cells {
    /// Areas in the cells of a grid, as far as those are in the fields, and the outlines there of all of them
    /// together. They have what lies in them on the left of all `segments`. `holds` says how many of them
    /// hold a place of the map.
    pub fn of(segments: Vec<Segment>, grid: Grid, fields: Fields, holds: impl Fn(Place) -> i32) -> Result<(Self, Vec<Step>), String> {
        let mut cells = Self { grid, fields, numbers: Vec::new(), passed: Vec::new(), along: Vec::new() };
        // (One more for each border that is passed. Here is the most memory that anything takes, so nothing has to
        // move for more room, and what is not needed any more goes.)
        let mut pieces: Vec<Step> = Vec::with_capacity(segments.len() + (long(&segments) / grid.side()) as usize);
        let mut borders: Vec<(u64, u8)> = Vec::new();
        for (segment, key) in segments.iter().zip(0..) {
            let face = segment.face;
            let Some(field) = fields[usize::from(face)] else { continue };
            if let Some(sides) = grid.sides(segment) {
                // What lies on a border as a whole is in no cell. It makes two neighbours differ.
                borders.extend(sides.map(|(cell, side)| (cell.number(), side)));
            } else {
                grid.cut(segment, |at, from, to| {
                    if field.has(at) {
                        pieces.push(Step { cell: grid.tile(face, at).number(), face, is_back: false, key, from, to });
                    }
                });
            }
            let [a, b] = segment.ends();
            for row in grid.between(a[1], b[1]).filter(|row| field.has([field.from[0], *row])) {
                let x = segment.at(1, grid.border(row));
                if x > grid.border(field.from[0]) {
                    cells.numbers.push(Change { face, row, x, by: to_the_right(segment) });
                }
            }
        }
        for (face, field) in (0..FACES).zip(fields) {
            if let Some(field) = field {
                let here: Vec<&Segment> = segments.iter().filter(|segment| segment.face == face).collect();
                let begins = first_column(grid, face, field, &here, &holds)?;
                let x = grid.border(field.from[0]);
                cells.numbers.extend((field.from[1]..).zip(begins).map(|(row, by)| Change { face, row, x, by }));
            }
        }
        drop(segments);
        cells.numbers.sort_unstable_by_key(|change| (change.face, change.row, change.x));
        for row in cells.numbers.chunk_by_mut(|a, b| (a.face, a.row) == (b.face, b.row)) {
            (1..row.len()).for_each(|i| row[i].by += row[i - 1].by);
        }

        let (mut outlines, mut spent) = (Vec::with_capacity(pieces.len()), Spent::default());
        pieces.sort_unstable_by_key(|piece| (piece.cell, piece.key));
        for pieces in pieces.chunk_by(|a, b| a.cell == b.cell) {
            cells.unite(pieces, &mut spent, &mut outlines)?;
        }
        drop(pieces);
        borders.extend(cells.passed.iter().flat_map(|cell| (0..4).map(|side| (*cell, side))));
        for border in &mut borders {
            // Two cells share it. It is told by the one that comes first.
            let (other, side) = numbered(grid.0, border.0).beside(border.1);
            *border = (*border).min((other.number(), side));
        }
        borders.sort_unstable();
        borders.dedup();
        let mut on_borders = Vec::new();
        borders.iter().for_each(|(cell, side)| cells.compare(numbered(grid.0, *cell), *side, &mut on_borders));
        outlines.reserve_exact(on_borders.len());
        outlines.append(&mut on_borders);
        Ok((cells, outlines))
    }

    fn square(&self, cell: Tile) -> Square {
        Square { low: [cell.x, cell.y].map(|at| self.grid.border(at.into())), side: self.grid.side() }
    }

    /// How many areas hold what is in a cell close to its lower left corner. The cell has to be in a field.
    fn number(&self, cell: Tile) -> i32 {
        let here = (cell.face, i64::from(cell.y), self.grid.border(cell.x.into()));
        let after = self.numbers.partition_point(|change| (change.face, change.row, change.x) <= here);
        self.numbers[after - 1].by
    }

    /// Where along a side of a cell it is inside, just in that cell. `None` if nobody knows.
    fn inside_along(&self, cell: Tile, side: u8) -> Option<Vec<Along>> {
        let field = self.fields[usize::from(cell.face)]?;
        if !field.has([cell.x, cell.y].map(i64::from)) {
            return None;
        }
        let number = cell.number();
        if self.passed.binary_search(&number).is_ok() {
            let first = self.along.partition_point(|along| (along.cell, along.side) < (number, side));
            return Some(self.along[first..].iter().take_while(|along| (along.cell, along.side) == (number, side)).copied().collect());
        }
        let all = Along { cell: number, side, from: 0, to: self.grid.side(), key: NONE };
        Some(if self.number(cell) > 0 { vec![all] } else { vec![] })
    }

    /// Whether it is inside just above the lower side of a row of cells, between `x` and the next unit to
    /// the right. That has to be in a field.
    pub fn is_inside(&self, face: u8, x: i64, row: i64) -> bool {
        let column = self.grid.before(x);
        let there = self.inside_along(self.grid.tile(face, [column, row]), BELOW).expect("a cell in a field");
        there.iter().any(|along| (along.from..along.to).contains(&(x - self.grid.border(column))))
    }

    /// Puts the outlines in a cell behind others. `pieces`: all that is in it.
    fn unite(&mut self, pieces: &[Step], spent: &mut Spent, outlines: &mut Vec<Step>) -> Result<(), String> {
        let (cell, face) = (pieces[0].cell, pieces[0].face);
        let tile = numbered(self.grid.0, cell);
        let square = self.square(tile);
        let ends = pieces.iter().map(|piece| [piece.from, piece.to].map(north_up)).zip(0..);
        let mut edges: Vec<Edge> = ends.map(|([from, to], area)| Edge { from, to, area }).collect();
        // Its border, too, for the outlines end there and the areas do not. Whatever comes in from there
        // leads out of an area for whoever goes on round it, and what goes out leads into one.
        let mut turns: Vec<(i64, i32)> = (1..=4).map(|corner| (corner * square.side, 0)).collect();
        for piece in pieces {
            turns.extend(square.round(piece.from).map(|round| (round, -1)));
            turns.extend(square.round(piece.to).map(|round| (round, 1)));
        }
        turns.sort_unstable();
        let first = self.number(tile);
        // Edges of the border, and how many areas are on their left.
        let mut weights: Vec<i32> = Vec::new();
        let (mut from, mut number) = (0, first);
        for (to, by) in turns {
            if to > from && number != 0 {
                // (Where rounding has put two outlines on the wrong side of each other, fewer than none hold what
                // is between them. That is an edge the other way round.)
                let [a, b] = if number > 0 { [from, to] } else { [to, from] }.map(|round| north_up(square.after(round)));
                edges.push(Edge { from: a, to: b, area: (pieces.len() + weights.len()) as u32 });
                weights.push(number.abs());
            }
            (from, number) = (to, number + by);
        }
        if number != first {
            return Err(format!("outlines that end in {tile:?}"));
        }
        let mut edges = apart(&edges, spent)?;
        let weight = |edge: &Edge| (edge.area as usize).checked_sub(pieces.len()).map_or(1, |i| weights[i]);
        let cross = |number: i32, edge: &Edge| if edge.from < edge.to { number - weight(edge) } else { number + weight(edge) };
        let begin = self.along.len();
        sides(&mut edges, cross, |[a, b], [left, right], same| {
            if (left > 0) == (right > 0) {
                return;
            }
            let (from, to) = if left > 0 { (a, b) } else { (b, a) };
            let keys =
                same.iter().filter(|edge| edge.from == from).filter_map(|edge| pieces.get(edge.area as usize)).map(|piece| piece.key);
            let key = keys.min().unwrap_or(NONE);
            let [from, to] = [from, to].map(on_face);
            match square.side_of([from, to]) {
                Some((side, [from, to])) => self.along.push(Along { cell, side, from, to, key }),
                None => outlines.push(Step { cell, face, is_back: false, key, from, to }),
            }
        });
        self.along[begin..].sort_unstable_by_key(|along| (along.side, along.from));
        self.passed.push(cell);
        Ok(())
    }

    /// Puts the outlines on the border between a cell and the one beside it behind others: where it is
    /// inside on one side only. They belong to that side.
    fn compare(&self, cell: Tile, side: u8, outlines: &mut Vec<Step>) {
        let (other, back) = cell.beside(side);
        let (Some(here), Some(there)) = (self.inside_along(cell, side), self.inside_along(other, back)) else { return };
        let mut ends: Vec<i64> = here.iter().chain(&there).flat_map(|along| [along.from, along.to]).collect();
        ends.sort_unstable();
        ends.dedup();
        for two in ends.windows(2) {
            let holding = |all: &[Along]| all.iter().find(|along| along.from <= two[0] && two[1] <= along.to).map(|along| along.key);
            let (tile, side, key) = match (holding(&here), holding(&there)) {
                (Some(key), None) => (cell, side, key),
                (None, Some(key)) => (other, back, key),
                _ => continue,
            };
            let square = self.square(tile);
            let on = |along: i64| {
                let out = if side % 2 == 0 { square.side } else { 0 };
                square.point(if side / 2 == 0 { [out, along] } else { [along, out] })
            };
            // It has the cell on its left.
            let [from, to] = if side == BELOW || side == RIGHT { [two[0], two[1]] } else { [two[1], two[0]] }.map(on);
            outlines.push(Step { cell: tile.number(), face: tile.face, is_back: false, key, from, to });
        }
    }
}

/// A place on a line up a face, half a unit to the right of whole ones, where a segment passes it.
struct Passing {
    /// How far up, as a fraction.
    height: [i64; 2],
    /// Whether the segment is lower to the right of it.
    falls: bool,
    /// So many areas more there are above it.
    by: i32,
}

impl Passing {
    fn of(segment: &Segment, x: i64) -> Option<Self> {
        let [a, b] = segment.ends();
        if (a[0] <= x) == (b[0] <= x) {
            return None;
        }
        let (by, [a, b]) = if a[0] < b[0] { (1, [a, b]) } else { (-1, [b, a]) };
        let (east, north) = (b[0] - a[0], b[1] - a[1]);
        Some(Self { height: [2 * east * a[1] + north * (2 * (x - a[0]) + 1), 2 * east], falls: north < 0, by })
    }

    /// Whether it is above what is just above `y` and just left of the middle between two units.
    fn is_above(&self, y: i64) -> bool {
        let [height, whole] = self.height;
        height > y * whole || (height == y * whole && self.falls)
    }
}

/// How many areas hold the lower left corners of the first cells of all rows of a field: just above their
/// lower side, and as far to the right of the corner as what is still rounded to it.
fn first_column(grid: Grid, face: u8, field: Field, segments: &[&Segment], holds: &impl Fn(Place) -> i32) -> Result<Vec<i32>, String> {
    let left = grid.border(field.from[0]);
    let (known, at) = known(grid, face, field, segments)?;
    // From the place that the map knows to the left, and then down, below everything.
    let mut number = holds(known);
    for segment in segments {
        let [a, b] = segment.ends();
        if (a[1] <= at[1]) != (b[1] <= at[1]) && (left + 1..=at[0]).contains(&segment.at(1, at[1])) {
            number -= to_the_right(segment);
        }
    }
    // For each row what is between its lower side and the one below it, and at last what is above all.
    let rows: Vec<i64> = (field.from[1]..field.to[1]).collect();
    let mut changes = vec![0; rows.len() + 1];
    for passing in segments.iter().filter_map(|segment| Passing::of(segment, left)) {
        if !passing.is_above(at[1]) {
            number -= passing.by;
        }
        changes[rows.partition_point(|row| passing.is_above(grid.border(*row)))] += passing.by;
    }
    changes.pop();
    changes.iter_mut().for_each(|change| {
        number += *change;
        *change = number;
    });
    Ok(changes)
}

/// Places in a field, as parts of its sides, that have nothing to do with each other: the first ones are
/// spread over it as evenly as all of them (by powers of 1 / 1.3247, whose third is as much as one less
/// the second).
fn place(i: u32) -> [f64; 2] {
    [(0.37, 0.754_877_666_246_692_8), (0.61, 0.569_840_290_998_053_3)].map(|(first, next)| (first + f64::from(i) * next).fract())
}

/// A place of the map in a field, and where it is on the face: one so far from all outlines that it does
/// not matter by how much those are beside where the map has them.
fn known(grid: Grid, face: u8, field: Field, segments: &[&Segment]) -> Result<(Place, [i64; 2]), String> {
    let [low, high] = [field.from, field.to].map(|at| at.map(|at| grid.border(at)));
    let is_clear = |p: Point| {
        let far = |segment: &&Segment| {
            let [p, a, b] = [p, segment.from, segment.to].map(|p| p.map(f64::from));
            distance_squared(p, a, b)
        };
        (0..2).all(|axis| (low[axis] + CLEAR..high[axis] - CLEAR).contains(&p[axis].into()))
            && segments.iter().map(far).all(|far| far > (CLEAR * CLEAR) as f64)
    };
    let there = |i: u32| {
        let part = place(i);
        let at = [0, 1].map(|axis| low[axis] as f64 + part[axis] * (high[axis] - low[axis]) as f64);
        let known = on_the_map(face, at)?;
        let (other, p) = on_a_face(known);
        (other == face && is_clear(p)).then_some((known, p.map(i64::from)))
    };
    (0..PLACES).find_map(there).ok_or_else(|| "outlines everywhere".into())
}
