//! Takes the finest level from the map.

use super::merge::{MARGIN, WINDOW};
use super::{ClassMap, along, corner, in_order, over};
use atlas_geo::cover::{CLASSES, UNKNOWN};
use atlas_geo::cube::{Tile, from_face};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
use std::collections::{HashMap, HashSet};

/// Places in a cell along each way, besides its centre.
const PLACES: usize = 4;
/// Where a cell is on the Earth is worked out at the corners of so many each way, and in between it is on straight lines. On level 11, where
/// a cell is 20 m wide, that is a few millimetres off at most.
const APART: i64 = 8;
/// If they are more degrees of longitude wide than that, every place is worked out: on the first levels, and at the poles.
const STRAIGHT: f64 = 0.25;
/// Parts of the map that a thread keeps.
const KEPT: usize = 24;

/// The tiles that touch this one, at a side or at a corner, and itself.
pub fn around(tile: Tile) -> Vec<Tile> {
    let mut all: Vec<Tile> = (0..4).map(|side| tile.beside(side).0).collect();
    // Those at its corners are beside two of the four beside it.
    let next: Vec<Tile> = all.iter().flat_map(|other| (0..4).map(|side| other.beside(side).0)).collect();
    all.extend(next.iter().enumerate().filter(|(i, other)| next[..*i].contains(other)).map(|(_, other)| *other));
    all
}

/// The map, and which of its sheets is where.
pub struct Sheets<'a> {
    map: &'a ClassMap<'a>,
    sheets: HashMap<[u32; 2], usize>,
}

/// The place at `[u, v]` on a face, in cells of the map: from 180 degrees west to the east, and from the north pole to the south.
fn on_map(face: u8, [u, v]: [f64; 2], per_degree: f64) -> [f64; 2] {
    let s = from_face(face, DVec3::new(u, v, 1.0));
    let north = (s.z * (WGS84_A / WGS84_B)).atan2(s.x.hypot(s.y)).to_degrees();
    [(s.y.atan2(s.x).to_degrees() + 180.0) * per_degree, (90.0 - north) * per_degree]
}

impl<'a> Sheets<'a> {
    pub fn new(map: &'a ClassMap<'a>) -> Result<Self, String> {
        if map.per_degree == 0 || map.cells == 0 || map.side == 0 {
            return Err("a map without cells".into());
        }
        if map.sheets.is_empty() || 360 * map.per_degree % map.cells != 0 {
            return Err("a map that is not made of whole sheets".into());
        }
        let [across, down] = [360, 180].map(|degrees: u32| (degrees * map.per_degree).div_ceil(map.cells));
        let mut sheets = HashMap::new();
        for (i, sheet) in map.sheets.iter().enumerate() {
            if sheet.place[0] >= across || sheet.place[1] >= down {
                return Err(format!("sheet {i} is not on the Earth"));
            }
            if sheets.insert(sheet.place, i).is_some() {
                return Err(format!("sheet {i} is where another one is"));
            }
        }
        Ok(Self { map, sheets })
    }

    /// All tiles of a level that a sheet is in, and some around them. A narrow strip at the rim of a sheet can be in a tile that no
    /// place is in of those that are looked at: then one is in a tile that touches it.
    pub fn tiles(&self, level: u8) -> Vec<Tile> {
        // In the corners of a face a tile is narrowest: half as wide as in its middle, where it has 90 degrees by 2^level, or a little less.
        let cells = f64::from(self.map.cells);
        let degrees = cells / f64::from(self.map.per_degree);
        let steps = (degrees / (90.0 / f64::from(1u32 << level) * 0.25)).ceil().max(1.0);
        // Those that a place was in, and all.
        let (mut seen, mut tiles) = (HashSet::new(), HashSet::new());
        for sheet in self.map.sheets {
            for (i, j) in (0..=steps as u32).flat_map(|j| (0..=steps as u32).map(move |i| (i, j))) {
                let at = |step: u32, before: u32| (f64::from(step) / steps + f64::from(before)) * degrees;
                let (lon, lat) = ((at(i, sheet.place[0]) - 180.0).to_radians(), (90.0 - at(j, sheet.place[1])).max(-90.0).to_radians());
                let beta = (lat.tan() * (WGS84_B / WGS84_A)).atan();
                let (tile, _) = Tile::seen(DVec3::new(beta.cos() * lon.cos(), beta.cos() * lon.sin(), beta.sin()), level);
                if seen.insert(tile) {
                    tiles.extend(around(tile));
                }
            }
        }
        in_order(tiles)
    }

    pub fn reader(&'a self) -> Reader<'a> {
        Reader { sheets: self, kept: Vec::new(), last: 0 }
    }
}

/// A part of the map that is in memory.
struct Part {
    /// In cells of the map.
    left: u32,
    top: u32,
    columns: u32,
    rows: u32,
    /// Nothing of a sheet that there is not.
    classes: Option<Vec<u8>>,
    /// What is there instead.
    beyond: u8,
}

impl Part {
    fn at(&self, column: u32, row: u32) -> Option<u8> {
        let (x, y) = (column.wrapping_sub(self.left), row.wrapping_sub(self.top));
        (x < self.columns && y < self.rows)
            .then(|| self.classes.as_ref().map_or(self.beyond, |classes| classes[(y * self.columns + x) as usize]))
    }
}

/// Reads the map for one thread.
pub struct Reader<'a> {
    sheets: &'a Sheets<'a>,
    /// Those that were asked for last are at the end.
    kept: Vec<Part>,
    /// Which of them was asked last.
    last: usize,
}

impl Reader<'_> {
    /// The class of a cell of the map.
    fn class(&mut self, column: u32, row: u32) -> Result<u8, String> {
        if let Some(class) = self.kept.get(self.last).and_then(|part| part.at(column, row)) {
            return Ok(class);
        }
        if let Some(there) = self.kept.iter().position(|part| part.at(column, row).is_some()) {
            // To the end: from the front they go.
            let part = self.kept.remove(there);
            self.kept.push(part);
        } else {
            let part = self.read(column, row)?;
            if self.kept.len() == KEPT {
                self.kept.remove(0);
            }
            self.kept.push(part);
        }
        self.last = self.kept.len() - 1;
        self.kept[self.last].at(column, row).ok_or_else(|| "a part of a map that is not there".into())
    }

    fn read(&self, column: u32, row: u32) -> Result<Part, String> {
        let ClassMap { cells, side, beyond, .. } = *self.sheets.map;
        let place = [column / cells, row / cells];
        let [left, top] = place.map(|before| before * cells);
        let Some(&sheet) = self.sheets.sheets.get(&place) else {
            return Ok(Part { left, top, columns: cells, rows: cells, classes: None, beyond });
        };
        let [x, y] = [(column - left) / side, (row - top) / side];
        let part = (y * cells.div_ceil(side) + x) as usize;
        let [columns, rows] = [x, y].map(|before| side.min(cells - before * side));
        let classes = (self.sheets.map.part)(sheet, part)?;
        if classes.len() != columns as usize * rows as usize || classes.iter().any(|class| *class >= CLASSES) {
            return Err(format!("part {part} of sheet {sheet} has not the cells that it should have"));
        }
        Ok(Part { left: left + x * side, top: top + y * side, columns, rows, classes: Some(classes), beyond })
    }

    /// The cells of a tile and of [`MARGIN`] more on every side.
    pub fn window(&mut self, tile: Tile) -> Result<Vec<u8>, String> {
        let n = along(tile.level);
        let start = corner(tile, MARGIN);
        let mut out = vec![UNKNOWN; WINDOW * WINDOW];
        // Block by block, as they are counted from the corner of the face.
        let blocks = |start: i64| (start.div_euclid(APART)..(start + WINDOW as i64).div_euclid(APART) + 1).map(|block| APART * block);
        for bottom in blocks(start[1]) {
            for left in blocks(start[0]) {
                let inside = [left, bottom].iter().all(|at| (0..n).contains(at));
                let block = inside.then(|| Block::new(tile.face, n, [left, bottom], self.per_degree()));
                for (row, column) in (bottom..bottom + APART).flat_map(|row| (left..left + APART).map(move |column| (row, column))) {
                    let [x, y] = [column - start[0], row - start[1]];
                    if [x, y].iter().any(|at| !(0..WINDOW as i64).contains(at)) {
                        continue;
                    }
                    out[y as usize * WINDOW + x as usize] = match &block {
                        Some(block) => self.most(block, [column, row])?,
                        // Beyond an edge it is a cell of another face, and gets what it has there. Beyond a corner there is none.
                        None => {
                            let Some((face, cell)) = over(tile.face, n, [column, row]) else { continue };
                            let first = cell.map(|at| at.div_euclid(APART) * APART);
                            self.most(&Block::new(face, n, first, self.per_degree()), cell)?
                        }
                    };
                }
            }
        }
        Ok(out)
    }

    fn per_degree(&self) -> f64 {
        f64::from(self.sheets.map.per_degree)
    }

    /// The class that most of the places in a cell of a block have. The centre counts half as much as another place, so that
    /// it decides between two.
    fn most(&mut self, block: &Block, cell: [i64; 2]) -> Result<u8, String> {
        let mut count = [0u32; CLASSES as usize];
        for place in 0..PLACES * PLACES {
            let within = |place: usize| (place as f64 + 0.5) / PLACES as f64;
            let [column, row] = block.on_map(cell, [within(place % PLACES), within(place / PLACES)]);
            count[usize::from(self.class(column, row)?)] += 2;
        }
        let [column, row] = block.on_map(cell, [0.5; 2]);
        count[usize::from(self.class(column, row)?)] += 1;
        let most = count.iter().max().copied().unwrap_or(0);
        Ok(count.iter().position(|count| *count == most).unwrap_or(0) as u8)
    }
}

/// Where some cells of a face are on the map.
struct Block {
    face: u8,
    n: f64,
    per_degree: f64,
    first: [i64; 2],
    /// The places of its corners. `None`: between them there are no straight lines, for it is large, or the date line or a pole is near.
    corners: Option<[[f64; 2]; 4]>,
}

impl Block {
    fn new(face: u8, n: i64, first: [i64; 2], per_degree: f64) -> Self {
        let mut block = Self { face, n: n as f64, per_degree, first, corners: None };
        let end = APART as f64;
        let corners = [[0.0, 0.0], [end, 0.0], [0.0, end], [end, end]].map(|at| block.exact(first, at));
        let spread = |axis: usize| {
            let of = corners.map(|corner| corner[axis]);
            of.iter().copied().fold(f64::MIN, f64::max) - of.iter().copied().fold(f64::MAX, f64::min)
        };
        let from_poles = corners.iter().map(|corner| corner[1].min(180.0 * per_degree - corner[1])).fold(f64::MAX, f64::min);
        if spread(0) < STRAIGHT * per_degree && from_poles > 2.0 * per_degree {
            block.corners = Some(corners);
        }
        block
    }

    fn exact(&self, cell: [i64; 2], within: [f64; 2]) -> [f64; 2] {
        let [u, v] = [0, 1].map(|axis| 2.0 * (cell[axis] as f64 + within[axis]) / self.n - 1.0);
        on_map(self.face, [u, v], self.per_degree)
    }

    /// The column and the row of the map in which a place in a cell is.
    fn on_map(&self, cell: [i64; 2], within: [f64; 2]) -> [u32; 2] {
        let at = match &self.corners {
            None => self.exact(cell, within),
            Some([a, b, c, d]) => {
                let [x, y] = [0, 1].map(|axis| ((cell[axis] - self.first[axis]) as f64 + within[axis]) / APART as f64);
                [0, 1].map(|axis| (a[axis] * (1.0 - x) + b[axis] * x) * (1.0 - y) + (c[axis] * (1.0 - x) + d[axis] * x) * y)
            }
        };
        let last = [360.0, 180.0].map(|degrees| degrees * self.per_degree - 1.0);
        [at[0].clamp(0.0, last[0]) as u32, at[1].clamp(0.0, last[1]) as u32]
    }
}

#[cfg(test)]
mod tests {
    use super::super::Sheet;
    use super::*;

    #[test]
    fn eight_tiles_touch_one_and_seven_at_a_corner_of_the_cube() {
        for (face, i) in (0..6).flat_map(|face| (0..64).map(move |i| (face, i))) {
            let tile = Tile { level: 3, face, x: i % 8, y: i / 8 };
            let all: HashSet<Tile> = around(tile).into_iter().collect();
            // A little beyond its corners and sides, and in its middle.
            let places = [-1e-6, 0.5, 1.0 + 1e-6];
            let seen = places.iter().flat_map(|y| places.map(|x| Tile::seen(tile.at(x, *y), 3).0));
            assert_eq!(all, seen.collect(), "{tile:?}");
            assert_eq!(all.len(), if [tile.x, tile.y].iter().all(|at| [0, 7].contains(at)) { 8 } else { 9 });
        }
    }

    /// Small sheets, about as large as a tile, somewhere on the Earth. In whatever order they are named the tiles are the same, and all are there
    /// that a place of them is in, at the very rim too.
    #[test]
    fn all_tiles_that_a_sheet_reaches_are_made() {
        let mut state = 9u64;
        let mut random = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as u32
        };
        for level in (4..7).cycle().take(300) {
            let [west, north] = [random() % 120, random() % 58];
            let mut sheets: Vec<Sheet> = (0..9).map(|i| Sheet { place: [(west + i % 3) % 120, north + i / 3] }).collect();
            sheets.retain(|_| random() % 4 > 0);
            let tiles = |sheets: &[Sheet]| {
                let map =
                    ClassMap { per_degree: 10, cells: 30, side: 30, sheets, beyond: UNKNOWN, part: &|_, _| Err(String::new()), threads: 1 };
                Sheets::new(&map).map(|sheets| sheets.tiles(level)).unwrap_or_default()
            };
            let made = tiles(&sheets);
            assert_eq!(made.is_empty(), sheets.is_empty());
            for i in (1..sheets.len()).rev() {
                sheets.swap(i, random() as usize % (i + 1));
            }
            assert!(tiles(&sheets) == made, "{sheets:?}");
            let made: HashSet<Tile> = made.into_iter().collect();
            // Along the four sides of each.
            for (sheet, step) in sheets.iter().flat_map(|sheet| (0..800).map(move |step| (sheet, step))) {
                let (along, across) = (f64::from(step % 200) / 199.0, [1e-9, 1.0 - 1e-9][step as usize / 200 % 2]);
                let [x, y] = if step < 400 { [along, across] } else { [across, along] };
                let lon = ((f64::from(sheet.place[0]) + x) * 3.0 - 180.0).to_radians();
                let lat = (90.0 - (f64::from(sheet.place[1]) + y) * 3.0).to_radians();
                let beta = (lat.tan() * (WGS84_B / WGS84_A)).atan();
                let (tile, _) = Tile::seen(DVec3::new(beta.cos() * lon.cos(), beta.cos() * lon.sin(), beta.sin()), level);
                assert!(made.contains(&tile), "{tile:?} of {sheet:?}");
            }
        }
    }
}
