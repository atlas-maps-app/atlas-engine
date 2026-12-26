//! Surveys with cells of a few metres in the ground of a part of the Earth: what should come out is worked out here in another way, place by
//! place and in f64, and compared with what is read out of the file.
#![forbid(unsafe_code)]

use atlas_assembler::{Cutout, Level, Piece, Survey, from_plane, heights_of_surveys, to_plane};
use atlas_gate::Heights;
use atlas_gate::tiff::Plane;
use atlas_geo::cube::{Tile, from_face, to_unit};
use atlas_geo::heights::{CELLS, SIDE};
use atlas_geo::{Geodetic, geodetic_to_ecef};
use atlas_math::DVec3;
use std::collections::HashMap;

const LIMIT: usize = 8 << 20;
const NOTICE: &str = "made up for a test";
/// The level on which surveys with cells of 2 m are taken.
const FINEST: u8 = 16;
/// Cells of a survey in each of its pieces, along a side.
const PIECE: usize = 100;

/// SplitMix64: the same numbers on every machine.
fn random(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (*seed ^ *seed >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ z >> 31) >> 11) as f64 / (1u64 << 53) as f64
}

/// Ground that a survey has: so many cells from a corner on, which is told in cells from the plane's own zero on.
struct Ground {
    plane: Plane,
    cell: f64,
    first: [i64; 2],
    columns: usize,
    /// What is no number is a cell without a height.
    heights: Vec<f32>,
    /// By how much they are too high.
    over: fn(f64, f64) -> f64,
}

impl Ground {
    fn rows(&self) -> usize {
        self.heights.len() / self.columns
    }

    /// The height of a cell of the plane.
    fn cell(&self, column: i64, row: i64) -> f64 {
        let [x, y] = [column - self.first[0], row - self.first[1]];
        let is_there = x >= 0 && y >= 0 && x < self.columns as i64 && y < self.rows() as i64;
        if is_there { f64::from(self.heights[y as usize * self.columns + x as usize]) } else { f64::NAN }
    }

    fn pieces(&self) -> Vec<Piece> {
        let mut pieces = Vec::new();
        for row in (0..self.rows()).step_by(PIECE) {
            for column in (0..self.columns).step_by(PIECE) {
                pieces.push(Piece {
                    number: pieces.len(),
                    first: [self.first[0] + column as i64, self.first[1] + row as i64],
                    columns: PIECE.min(self.columns - column),
                    rows: PIECE.min(self.rows() - row),
                });
            }
        }
        pieces
    }

    fn piece(&self, piece: &Piece) -> Vec<f32> {
        let places = (0..piece.rows as i64).flat_map(|row| (0..piece.columns as i64).map(move |column| (column, row)));
        places.map(|(column, row)| self.cell(piece.first[0] + column, piece.first[1] + row) as f32).collect()
    }

    /// How many metres it is from a corner of the blocks of 16 x 16 cells to the nearest block that has not all cells, up to a bit more than 100 m.
    fn far(&self, at: [i64; 2]) -> f64 {
        let wide = 16.0 * self.cell;
        let mut nearest = 100.0 + 2.0 * self.cell;
        for y in at[1] - 8..at[1] + 8 {
            for x in at[0] - 8..at[0] + 8 {
                let off = |own: i64, block: i64| (block - own).max(own - block - 1).max(0) as f64 * wide;
                let to = (off(at[0], x).powi(2) + off(at[1], y).powi(2)).sqrt();
                if to < nearest && (0..256).any(|i| self.cell(16 * x + i % 16, 16 * y + i / 16).is_nan()) {
                    nearest = to;
                }
            }
        }
        nearest
    }
}

/// What the picture and the surveys say together.
struct Truth<'a> {
    grounds: Vec<&'a Ground>,
    cutout: &'a Cutout,
    face: u8,
    far: HashMap<(usize, [i64; 2]), f64>,
    seas: HashMap<[i64; 2], Option<bool>>,
    known: HashMap<(u8, u64, u64), (f64, bool)>,
}

/// Where a place of a level is on the globe: its longitude and latitude in degrees.
fn place(face: u8, level: u8, [column, row]: [u64; 2]) -> [f64; 2] {
    let on = |at: u64| 2.0 * at as f64 / (CELLS << level) as f64 - 1.0;
    let s = from_face(face, DVec3::new(on(column), on(row), 1.0));
    // What the sine of the reduced latitude is, by WGS84's flattening.
    let reduced = (s.z / s.length()).asin();
    [s.y.atan2(s.x).to_degrees(), (reduced.tan() / (1.0 - 1.0 / 298.257_223_563)).atan().to_degrees()]
}

/// The place of a level that is closest to a longitude and a latitude, and its face.
fn closest(level: u8, [lon, lat]: [f64; 2]) -> (u8, [u64; 2]) {
    let (tile, on) = Tile::seen(to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))), level);
    let at = |tile: u32, on: f64| u64::from(tile) * CELLS as u64 + (on * CELLS as f64).round() as u64;
    (tile.face, [at(tile.x, on[0]), at(tile.y, on[1])])
}

impl<'a> Truth<'a> {
    fn new(grounds: Vec<&'a Ground>, cutout: &'a Cutout) -> Self {
        let (face, _) = closest(0, cutout.first);
        Self { grounds, cutout, face, far: HashMap::new(), seas: HashMap::new(), known: HashMap::new() }
    }

    /// Four heights of the picture around a place, what is between them, and how much of the four is the sea's.
    fn picture(&self, [lon, lat]: [f64; 2]) -> ([f64; 4], f64, f64) {
        let x = (lon - self.cutout.first[0]) * f64::from(self.cutout.per_degree[0]);
        let y = (self.cutout.first[1] - lat) * f64::from(self.cutout.per_degree[1]);
        let four = [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[i, j]| {
            let at = (y.floor() as usize + j) * self.cutout.columns + x.floor() as usize + i;
            f64::from(self.cutout.heights[at])
        });
        let [x, y] = [x - x.floor(), y - y.floor()];
        let shares = [(1.0 - x) * (1.0 - y), x * (1.0 - y), (1.0 - x) * y, x * y];
        let between = |of: [f64; 4]| of.iter().zip(shares).map(|(of, share)| of * share).sum();
        (four, between(four), between(four.map(|height| f64::from(u8::from(height == 0.0)))))
    }

    /// Whether the picture has nothing but the sea around a place, or nothing but land: `None` where it has both, up to 100 m from there.
    fn sea(&mut self, [lon, lat]: [f64; 2]) -> Option<bool> {
        let cutout = self.cutout;
        let rows = cutout.heights.len() / cutout.columns;
        let x = (lon - cutout.first[0]) * f64::from(cutout.per_degree[0]);
        let y = (cutout.first[1] - lat) * f64::from(cutout.per_degree[1]);
        let cell = [x.floor() as i64, y.floor() as i64];
        *self.seas.entry(cell).or_insert_with(|| {
            let middle = cutout.first[1] - 0.5 * (rows - 1) as f64 / f64::from(cutout.per_degree[1]);
            let per_metre = [f64::from(cutout.per_degree[0]) / middle.to_radians().cos(), f64::from(cutout.per_degree[1])];
            let [wide, high] = per_metre.map(|per_degree| (100.0 * per_degree / 6_378_137f64.to_radians()).ceil() as i64);
            let mut found = [false; 2];
            for row in (cell[1] - high).max(0)..=(cell[1] + 1 + high).min(rows as i64 - 1) {
                for column in (cell[0] - wide).max(0)..=(cell[0] + 1 + wide).min(cutout.columns as i64 - 1) {
                    found[usize::from(cutout.heights[row as usize * cutout.columns + column as usize] == 0.0)] = true;
                }
            }
            (found[0] != found[1]).then_some(found[1])
        })
    }

    /// How much a survey counts at a place that is told in cells of its plane.
    fn weight(&mut self, i: usize, [x, y]: [f64; 2]) -> f64 {
        let ground = self.grounds[i];
        let block = [x / 16.0, y / 16.0].map(|at| at.floor() as i64);
        let [u, v] = [x / 16.0 - block[0] as f64, y / 16.0 - block[1] as f64];
        // In a block that has not all of its cells it does not count, nor where there is none.
        let mut far = 0.0;
        for (dx, dy, share) in [(0, 0, (1.0 - u) * (1.0 - v)), (1, 0, u * (1.0 - v)), (0, 1, (1.0 - u) * v), (1, 1, u * v)] {
            let at = [block[0] + dx, block[1] + dy];
            far += share * *self.far.entry((i, at)).or_insert_with(|| ground.far(at));
        }
        ((far - ground.cell) / 100.0).clamp(0.0, 1.0)
    }

    /// The height on the level on which the surveys are taken, and whether it is one of theirs.
    fn taken(&mut self, at: [u64; 2]) -> (f64, bool) {
        let [lon, lat] = place(self.face, FINEST, at);
        let (_, picture, of_the_sea) = self.picture([lon, lat]);
        let (mut height, mut own) = (picture, false);
        for i in (0..self.grounds.len()).rev() {
            let ground = self.grounds[i];
            let [right, up] = to_plane(ground.plane, Geodetic::from_degrees(lat, lon, picture));
            let [x, y] = [right / ground.cell, -up / ground.cell];
            let weight = self.weight(i, [x, y]);
            let [x, y] = [x - 0.5, y - 0.5];
            let mut metres = -(ground.over)(lat, lon);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let [column, row] = [x.floor() as i64 + dx, y.floor() as i64 + dy];
                metres += ground.cell(column, row) * (1.0 - (x - column as f64).abs()) * (1.0 - (y - row as f64).abs());
            }
            if weight == 0.0 || metres.is_nan() {
                continue;
            }
            let is_sea = self.sea([lon, lat]).unwrap_or(metres <= 0.1 + 2.9 * of_the_sea);
            height = height * (1.0 - weight) + weight * if is_sea { 0.0 } else { metres.max(0.1) };
            own = true;
        }
        (height, own)
    }

    /// The height at a place of a level: the average of the nine finer ones around it if one of these is a survey's, and else the picture's.
    fn height(&mut self, level: u8, at: [u64; 2]) -> (f64, bool) {
        if let Some(known) = self.known.get(&(level, at[0], at[1])) {
            return *known;
        }
        let mut height = if level == FINEST { self.taken(at) } else { (0.0, false) };
        if level < FINEST {
            for (dx, dy) in (0..3).flat_map(|dx| (0..3).map(move |dy| (dx, dy))) {
                let (finer, own) = self.height(level + 1, [2 * at[0] + dx - 1, 2 * at[1] + dy - 1]);
                height.0 += finer * [0.25, 0.5, 0.25][dx as usize] * [0.25, 0.5, 0.25][dy as usize];
                height.1 |= own;
            }
            if !height.1 && level >= 11 {
                height.0 = self.picture(place(self.face, level, at)).1;
            }
        }
        self.known.insert((level, at[0], at[1]), height);
        height
    }
}

fn made(
    grounds: &[&Ground],
    cutout: &Cutout,
    levels: [u8; 2],
    within: &[(u8, [[f64; 2]; 2])],
    metres: f64,
) -> Result<(Vec<u8>, Vec<Level>), String> {
    let pieces: Vec<Vec<Piece>> = grounds.iter().map(|ground| ground.pieces()).collect();
    let overs: Vec<_> = grounds.iter().map(|ground| |lat: f64, lon: f64| Ok((ground.over)(lat, lon))).collect();
    let mut reads: Vec<_> = grounds.iter().zip(&pieces).map(|(ground, pieces)| |i: usize| Ok(ground.piece(&pieces[i]))).collect();
    let surveys = grounds.iter().zip(&pieces).zip(&overs).zip(&mut reads);
    let surveys = surveys.map(|(((ground, pieces), over), read)| Survey {
        plane: ground.plane,
        cell: ground.cell,
        pieces: pieces.clone(),
        read,
        over,
        // Four of its pieces.
        kept: 16 * PIECE * PIECE,
    });
    heights_of_surveys(surveys.collect(), cutout, &mut |_| Ok(700.0), levels, within, metres, NOTICE)
}

/// 2,000 heights in a degree around a place: 0.12 degrees of longitude and 0.08 of latitude.
fn cutout(west: f64, north: f64, mut height: impl FnMut(f64, f64) -> f64) -> Cutout {
    let (columns, rows) = (241, 161);
    let degrees = |i: usize| [west + (i % columns) as f64 / 2000.0, north - (i / columns) as f64 / 2000.0];
    let heights = (0..columns * rows).map(|i| height(degrees(i)[0], degrees(i)[1]) as f32).collect();
    Cutout { first: [west, north], per_degree: [2000, 2000], columns, heights }
}

/// Mountains around the Matterhorn, and a survey in them, 1,000 x 900 m. One of its cells has no height.
fn mountains() -> (Ground, Cutout) {
    let mut seed = 4478;
    let (columns, rows) = (500, 450);
    let mut heights: Vec<f32> = Vec::new();
    for i in 0..columns * rows {
        let (x, y) = ((i % columns) as f64, (i / columns) as f64);
        heights.push((3000.0 + 2.0 * x - y + 200.0 * (x / 60.0).sin() * (y / 45.0).cos() + 5.0 * random(&mut seed)) as f32);
    }
    heights[290 * columns + 330] = f32::NAN;
    let ground = Ground { plane: Plane::Swiss, cell: 2.0, first: [1_308_517, -545_967], columns, heights, over: |_, _| 0.0 };
    let mut seed = 30;
    let around = cutout(7.60, 46.02, |lon, lat| 2800.0 + 9000.0 * (lon - 7.66) + 4000.0 * (46.0 - lat) + 30.0 * random(&mut seed));
    (ground, around)
}

/// Compares all heights of a level in the file, or as many as that, with what they should be. Says how many of them are a survey's.
fn compared(file: &[u8], truth: &mut Truth<'_>, level: u8, half_a_step: f64, most: usize) -> usize {
    let heights = Heights::new(file, file.len() as u64, LIMIT).unwrap();
    let mut way = heights.way(file);
    let tiles: Vec<Tile> = heights.tiles(level).collect();
    let mut seed = u64::from(level);
    let mut own = 0;
    for _ in 0..most {
        let tile = tiles[(random(&mut seed) * tiles.len() as f64) as usize];
        let [column, row] = [0; 2].map(|_| (random(&mut seed) * SIDE as f64) as usize);
        let metres = f64::from(way.to(tile).unwrap().rows()[row][column]) / 64.0;
        let at = [u64::from(tile.x) * CELLS as u64 + column as u64, u64::from(tile.y) * CELLS as u64 + row as u64];
        let (right, is_own) = truth.height(level, at);
        assert!((metres - right).abs() <= half_a_step + 0.002, "{tile:?} {column} {row}: {metres} m, and not {right} ({is_own})");
        own += usize::from(is_own);
    }
    own
}

#[test]
fn e2e_surveys_are_in_the_heights_of_all_levels() {
    let (ground, cutout) = mountains();
    let (file, levels) = made(&[&ground], &cutout, [9, 15], &[], 0.25).unwrap();
    assert_eq!(levels.iter().map(|level| level.step).collect::<Vec<f64>>(), [8.0, 4.0, 2.0, 2.0, 1.0, 0.5, 0.25]);
    let mut truth = Truth::new(vec![&ground], &cutout);
    // On every level some places are the survey's, and some are the picture's.
    for (level, most, least) in [(15, 4000, 500), (14, 3000, 300), (13, 1500, 100), (12, 800, 20)] {
        let own = compared(&file, &mut truth, level, levels[usize::from(level) - 9].step / 2.0, most);
        assert!(own > least && own < most, "level {level}: {own} of {most} heights are the survey's");
    }
    // On the coarser ones it has few. They are looked for.
    let heights = Heights::new(&file, file.len() as u64, LIMIT).unwrap();
    let mut way = heights.way(&file);
    for level in [11, 10, 9] {
        let (face, middle) = closest(level, [7.6645, 45.9725]);
        let mut own = 0;
        for (dx, dy) in (0..5).flat_map(|dx| (0..5).map(move |dy| (dx, dy))) {
            let at = [middle[0] + dx - 2, middle[1] + dy - 2];
            let (right, is_own) = truth.height(level, at);
            let tile = Tile { level, face, x: (at[0] / 128) as u32, y: (at[1] / 128) as u32 };
            let metres = f64::from(way.to(tile).unwrap().rows()[at[1] as usize % 128][at[0] as usize % 128]) / 64.0;
            assert!((metres - right).abs() <= levels[usize::from(level) - 9].step / 2.0 + 0.002, "{level} {at:?}: {metres} m, not {right}");
            own += u32::from(is_own);
        }
        assert!(own > 3, "level {level}: {own} heights are the survey's");
    }
}

/// Neighbours have the same heights on their border, a tile's bounds hold all that is in it, and it says how far the ground is from it.
#[test]
fn e2e_tiles_of_surveys_fit_and_know_what_is_in_them() {
    let (ground, cutout) = mountains();
    // From level 14 on there are only the tiles in the middle of the survey.
    let middle = [[7.6625, 45.9715], [7.6655, 45.9735]];
    let (file, levels) = made(&[&ground], &cutout, [10, 15], &[(14, middle)], 0.5).unwrap();
    let heights = Heights::new(&file, file.len() as u64, LIMIT).unwrap();
    let (all, _) = made(&[&ground], &cutout, [10, 15], &[], 0.5).unwrap();
    let count = |heights: &Heights, level: u8| heights.tiles(level).count();
    let all = Heights::new(&all, all.len() as u64, LIMIT).unwrap();
    assert_eq!([12, 13].map(|level| count(&heights, level)), [12, 13].map(|level| count(&all, level)));
    assert!([14, 15].iter().all(|level| 2 * count(&heights, *level) < count(&all, *level)), "{levels:?}");
    let mut truth = Truth::new(vec![&ground], &cutout);
    let mut way = heights.way(&file);
    let mut borders = 0;
    for level in 10..=15 {
        for tile in heights.tiles(level) {
            let own = way.to(tile).unwrap().rows().to_vec();
            let next = Tile { x: tile.x + 1, ..tile };
            if heights.tiles(level).any(|tile| tile == next) {
                let other = way.to(next).unwrap().rows();
                assert!((0..SIDE).all(|row| own[row][CELLS] == other[row][0]), "{tile:?} and the one on its right");
                borders += 1;
            }
            let next = Tile { y: tile.y + 1, ..tile };
            if heights.tiles(level).any(|tile| tile == next) {
                assert_eq!(own[CELLS], way.to(next).unwrap().rows()[0], "{tile:?} and the one above it");
                borders += 1;
            }
        }
    }
    assert!(borders > 30, "{borders} borders");

    // Every cell of the survey that is so far within it that nothing else counts there: 100 m, a block of 16 cells, and one more.
    let mut finer = 0;
    for row in (70..300).step_by(3) {
        for column in (70..250).step_by(3) {
            let at = [ground.first[0] + column, ground.first[1] + row];
            let place = from_plane(Plane::Swiss, [(at[0] as f64 + 0.5) * 2.0, (at[1] as f64 + 0.5) * -2.0], 3000.0);
            let s = to_unit(geodetic_to_ecef(Geodetic { height: 0.0, ..place }));
            let metres = ground.cell(at[0], at[1]);
            for level in 10..=15 {
                let (tile, [x, y]) = Tile::seen(s, level);
                let Ok(bounds) = heights.bounds(tile) else { continue };
                assert!(f64::from(bounds.lowest) <= metres && metres <= f64::from(bounds.highest), "{tile:?}: {metres} m, and {bounds:?}");
                finer += u32::from(level > 13);
                // (Here the ground is up to a cell's noise away from its cells.)
                let shown = way.to(tile).unwrap().ground(x, y);
                let (off, step) = (heights.off(tile).unwrap(), levels[usize::from(level) - 10].step);
                assert!((shown - metres).abs() <= off + step + 5.0, "{tile:?}: {shown} m, {metres} m, and says {off}");
            }
        }
    }
    assert!(finer > 100, "{finer}");
    // It is told by the level on which the survey was taken, though that is in no file.
    let mut seed = 1;
    let mut own = 0;
    for level in [15, 14, 13, 12, 11] {
        for _ in 0..300 {
            let [column, row] = [500.0, 450.0].map(|cells| random(&mut seed) * cells);
            let at = [ground.first[0] as f64 + column, ground.first[1] as f64 + row];
            let seen = from_plane(Plane::Swiss, [at[0] * 2.0, at[1] * -2.0], 3000.0);
            let (face, at) = closest(FINEST, [seen.lon.to_degrees(), seen.lat.to_degrees()]);
            let far = (CELLS as u64) << (FINEST - level);
            let tile = Tile { level, face, x: (at[0] / far) as u32, y: (at[1] / far) as u32 };
            let Ok(off) = heights.off(tile) else { continue };
            let (right, is_own) = truth.taken(at);
            let shown = way.to(tile).unwrap().ground((at[0] % far) as f64 / far as f64, (at[1] % far) as f64 / far as f64);
            assert!((shown - right).abs() <= off + 0.01, "{tile:?} {at:?}: {shown} m, {right} m, and it says {off} ({is_own})");
            own += u32::from(is_own);
        }
    }
    assert!(own > 500, "{own}");
}

/// A shore: the picture has the sea in the west, up to 60 m too far or not far enough, and the survey says where it begins. Its heights are 37 m
/// too high, more in the north.
#[test]
fn e2e_a_shore_is_where_the_survey_has_it_and_the_sea_where_the_picture_has() {
    let shore = |right: f64, up: f64| 0.4 * (right - 2_056_600.0) + 30.0 * ((up + 1_283_000.0) / 80.0).sin();
    let up_there = |up: f64| up > -1_283_100.0;
    let (columns, rows) = (600, 500);
    let first = [1_028_000i64, 641_300];
    let over = |lat: f64, _: f64| 37.0 + 5.0 * (lat - 67.9);
    let mut heights = Vec::new();
    for i in 0..columns * rows {
        let [right, up] = [first[0] + i % columns, first[1] + i / columns].map(|at| (at as f64 + 0.5) * 2.0);
        let own = shore(right, -up);
        let lat = from_plane(Plane::Arctic, [right, -up], 0.0).lat.to_degrees();
        // Far out in the sea somebody has taken a cloud for a mountain, and on land there is a pit.
        let wrong = if (100..110).contains(&(i % columns)) {
            150.0
        } else if (500..505).contains(&(i % columns)) {
            -3.0
        } else {
            // Where the picture has too much of the sea the survey has that 1 m too high.
            own.max(if up_there(-up) { 0.0 } else { 1.0 })
        };
        heights.push((wrong + over(lat, 0.0)) as f32);
    }
    let ground = Ground { plane: Plane::Arctic, cell: 2.0, first, columns: columns as usize, heights, over };
    let place = from_plane(Plane::Arctic, [2_056_600.0, -1_283_100.0], 0.0);
    let around = cutout(place.lon.to_degrees() - 0.06, place.lat.to_degrees() + 0.04, |lon, lat| {
        let [right, up] = to_plane(Plane::Arctic, Geodetic::from_degrees(lat, lon, 0.0));
        let own = shore(right + if up_there(up) { 60.0 } else { -60.0 }, up);
        if own <= 0.0 { 0.0 } else { own }
    });
    let (file, levels) = made(&[&ground], &around, [11, 15], &[], 0.25).unwrap();
    let mut truth = Truth::new(vec![&ground], &around);
    let own = compared(&file, &mut truth, 15, levels[4].step, 6000);
    assert!(own > 1000, "{own}");

    let heights = Heights::new(&file, file.len() as u64, LIMIT).unwrap();
    let mut way = heights.way(&file);
    // (What is not above 0 is told by the nearest step that is not above it either.)
    let is_sea = |metres: f64| (-levels[4].step..=0.0).contains(&metres);
    let mut seen = [0; 4];
    // (Closer to its end than 100 m and a block of 16 cells the survey does not count alone.)
    for row in (80..424).step_by(4) {
        for column in 70..528 {
            let at = [(first[0] + column) as f64 * 2.0 + 1.0, -((first[1] + row) as f64 * 2.0 + 1.0)];
            let place = from_plane(Plane::Arctic, at, 0.0);
            let on = [place.lon.to_degrees(), place.lat.to_degrees()];
            let sea = truth.picture(on).0.iter().filter(|height| **height == 0.0).count();
            let (tile, [x, y]) = Tile::seen(to_unit(geodetic_to_ecef(place)), 15);
            let (shown, own) = (way.to(tile).unwrap().ground(x, y), shore(at[0], at[1]));
            match truth.sea(on) {
                Some(true) => {
                    assert!(is_sea(shown), "{column} {row}: the picture has only sea there, and not {shown} m");
                    seen[0] += usize::from((100..110).contains(&column));
                }
                Some(false) => {
                    assert!(shown > 0.0, "{column} {row}: the picture has land there, and it is {shown} m high");
                    seen[1] += usize::from((501..504).contains(&column));
                }
                // (Between the last place in the sea and the first on land the ground rises.)
                None if own < -4.0 => {
                    assert!(is_sea(shown), "{column} {row}: the survey has sea there, {own}, and not {shown} m");
                    seen[2] += usize::from(sea == 0);
                }
                None if own > 5.0 => {
                    assert!((shown - own).abs() < 3.0, "{column} {row}: the survey has {own} m there, not {shown}");
                    seen[3] += usize::from(sea == 4);
                }
                None => {}
            }
        }
    }
    assert!(seen.iter().all(|seen| *seen > 100), "{seen:?}");
}

/// Where the first survey has a height nobody asks the second one, but for the border of the first.
#[test]
fn e2e_the_first_survey_counts_and_then_the_second() {
    let flat = |metres: f32, first: [i64; 2], columns: usize, rows: usize| Ground {
        plane: Plane::Swiss,
        cell: 2.0,
        first,
        columns,
        heights: vec![metres; columns * rows],
        over: |_, _| 0.0,
    };
    let [inner, outer] = [flat(2000.0, [1_308_600, -545_900], 200, 200), flat(1000.0, [1_308_400, -546_100], 600, 600)];
    let around = cutout(7.60, 46.02, |_, _| 500.0);
    let (file, levels) = made(&[&inner, &outer], &around, [11, 14], &[], 0.5).unwrap();
    let mut truth = Truth::new(vec![&inner, &outer], &around);
    compared(&file, &mut truth, 14, levels[3].step / 2.0, 3000);
    let heights = Heights::new(&file, file.len() as u64, LIMIT).unwrap();
    let mut way = heights.way(&file);
    let mut height = |east: f64, north: f64| {
        let place = from_plane(Plane::Swiss, [2_617_400.0 + east, 1_091_600.0 + north], 0.0);
        let (tile, [x, y]) = Tile::seen(to_unit(geodetic_to_ecef(place)), 14);
        way.to(tile).unwrap().ground(x, y)
    };
    // From the middle to the east: 200 m to the end of the inner one, 600 to that of the outer one.
    let line = [0.0, 60.0, 150.0, 230.0, 460.0, 550.0, 640.0].map(|east| height(east, 0.0));
    assert!((line[0] - 2000.0).abs() < 1.0 && (line[1] - 2000.0).abs() < 1.0, "{line:?}");
    assert!((1200.0..1800.0).contains(&line[2]), "half way out of the inner one: {line:?}");
    assert!((line[3] - 1000.0).abs() < 1.0 && (line[4] - 1000.0).abs() < 1.0, "{line:?}");
    assert!((600.0..900.0).contains(&line[5]) && (line[6] - 500.0).abs() < 1.0, "{line:?}");
    // And it goes there evenly, without a step.
    let steps: Vec<f64> = (0..100).map(|i| height(80.0 + 1.3 * f64::from(i), 0.0)).collect();
    assert!(steps.windows(2).all(|two| (0.0..25.0).contains(&(two[0] - two[1]))), "{steps:?}");
}

#[test]
fn e2e_surveys_that_do_not_fit_are_refused() {
    let (ground, cutout) = mountains();
    let refused =
        |grounds: &[&Ground], levels: [u8; 2], within: &[(u8, [[f64; 2]; 2])]| made(grounds, &cutout, levels, within, 1.0).unwrap_err();
    let middle = [[7.6625, 45.9715], [7.6655, 45.9735]];
    for levels in [[9, 11], [12, 13], [9, 16]] {
        assert!(refused(&[&ground], levels, &[]).contains("surveys begin with level 12"), "{levels:?}");
    }
    assert_eq!(refused(&[&ground], [9, 13], &[(14, middle)]), "a rectangle for another level than 12 to 13");
    assert_eq!(refused(&[&ground], [9, 13], &[(11, middle)]), "a rectangle for another level than 12 to 13");
    assert_eq!(refused(&[&ground], [9, 13], &[(13, [[7.0, 45.9], [7.1, 46.0]])]), "level 13 has nothing of a survey");
    assert_eq!(refused(&[&ground], [9, 13], &[(13, [middle[1], middle[0]])]), "a rectangle without anything in it");
    assert_eq!(
        refused(&[&ground], [9, 13], &[(13, [[7.6, 40.0], [7.7, 45.98]])]),
        "a rectangle that is not on the face of the cube on which the picture is"
    );
    assert_eq!(refused(&[], [9, 13], &[]), "level 12 has nothing of a survey");
    // Cells of half a metre would need a finer level than there is.
    let fine = Ground { cell: 0.5, first: ground.first.map(|at| 4 * at), heights: ground.heights.clone(), ..ground };
    assert_eq!(refused(&[&fine], [9, 13], &[]), "no survey, or one with cells of 0.5 m");

    // What is read is looked at.
    let read =
        |pieces: Vec<Piece>, read: &mut dyn FnMut(usize) -> Result<Vec<f32>, String>, over: &dyn Fn(f64, f64) -> Result<f64, String>| {
            let survey = Survey { plane: Plane::Swiss, cell: 2.0, pieces, read, over, kept: 0 };
            heights_of_surveys(vec![survey], &cutout, &mut |_| Ok(0.0), [11, 12], &[], 1.0, NOTICE).map(|_| ()).unwrap_err()
        };
    let piece = Piece { number: 7, first: [1_308_600, -545_900], columns: 150, rows: 150 };
    let none = |_: f64, _: f64| Ok(0.0);
    assert_eq!(read(vec![piece], &mut |_| Ok(vec![0.0; 10]), &none), "piece 7 of a survey has 10 cells instead of 22500");
    assert_eq!(read(vec![piece], &mut |_| Ok(vec![-32_768.0; 22_500]), &none), "a height of -32768 m in piece 7 of a survey");
    assert_eq!(read(vec![piece], &mut |i| Err(format!("{i} is not there")), &none), "7 is not there");
    assert_eq!(read(vec![piece; 2], &mut |_| Ok(vec![5.0; 22_500]), &none), "pieces of a survey that lie on each other");
    assert_eq!(read(vec![Piece { rows: 0, ..piece }], &mut |_| Ok(vec![]), &none), "a survey without cells");
    assert_eq!(read(vec![piece], &mut |_| Ok(vec![5.0; 22_500]), &|_, _| Err("nobody knows".into())), "nobody knows");
}

/// A shaft of 40 m and a tower as high, each a single cell wide, are in the bounds of every tile that they stand on, though no height in the file is as low
/// or as high: the places at which a survey is taken do not fall onto the middles of its cells. Flat ground all around says nothing in their place.
#[test]
fn e2e_a_single_cell_of_a_survey_is_in_the_bounds_of_its_tiles() {
    let (mut ground, _) = mountains();
    ground.heights.fill(3000.0);
    let spots: [([usize; 2], f64); 6] =
        [([110, 90], -40.0), ([181, 143], 40.0), ([243, 211], -40.0), ([302, 268], 40.0), ([357, 122], -40.0), ([398, 331], 40.0)];
    for ([column, row], more) in spots {
        ground.heights[row * ground.columns + column] += more as f32;
    }
    let (file, _) = made(&[&ground], &cutout(7.60, 46.02, |_, _| 3000.0), [10, 15], &[], 0.25).unwrap();
    let heights = Heights::new(&file, file.len() as u64, LIMIT).unwrap();
    let mut way = heights.way(&file);
    let mut hidden = 0;
    for ([column, row], more) in spots {
        let at = [ground.first[0] + column as i64, ground.first[1] + row as i64];
        let place = from_plane(Plane::Swiss, [(at[0] as f64 + 0.5) * 2.0, (at[1] as f64 + 0.5) * -2.0], 3000.0);
        let s = to_unit(geodetic_to_ecef(Geodetic { height: 0.0, ..place }));
        for level in 10..=15 {
            let tile = Tile::seen(s, level).0;
            let bounds = heights.bounds(tile).unwrap();
            let (lowest, highest) = (f64::from(bounds.lowest), f64::from(bounds.highest));
            assert!(lowest <= 3000.0 + more && 3000.0 + more <= highest, "{tile:?}: {more} m, and {bounds:?}");
            // (Whole metres, and nothing else is as low or as high. Around the picture the ground is at 700 m, and coarser tiles reach there.)
            assert!(highest <= 3041.0 && (lowest >= 2959.0 || level < 13), "{tile:?}: {bounds:?}");
            let own = way.to(tile).unwrap().rows().as_flattened().iter().map(|height| f64::from(*height) / 64.0);
            let most = own.map(|metres| (metres - 3000.0) * more.signum()).fold(0.0, f64::max);
            hidden += u32::from(most < 38.0);
        }
    }
    assert!(hidden > 20, "{hidden} times of 36 no height in the tile is so low or so high");
}

/// The shore of the picture may be up to 100 m beside that of the survey, in the sea or on land: up to there the survey is asked. Here it is 95 m too far south in the west and 95 m too
/// far north in the east, and both run along a parallel, across which the picture has a height every 56 m.
#[test]
fn e2e_a_shore_may_be_almost_100_m_beside_that_of_the_picture() {
    const DEGREE: f64 = 111_500.0;
    let (columns, rows) = (600, 500);
    let first = [1_028_000i64, 641_300];
    let at = |column: i64, row: i64| {
        let place = from_plane(Plane::Arctic, [(first[0] + column) as f64 * 2.0 + 1.0, -((first[1] + row) as f64 * 2.0 + 1.0)], 0.0);
        [place.lon.to_degrees(), place.lat.to_degrees()]
    };
    let [west, middle] = at(columns / 2, rows / 2);
    // How high the ground is there: land is in the north.
    let own = |lat: f64| 0.4 * (lat - middle) * DEGREE;
    let heights = (0..columns * rows).map(|i| own(at(i % columns, i / columns)[1]).max(0.0) as f32).collect();
    let ground = Ground { plane: Plane::Arctic, cell: 2.0, first, columns: columns as usize, heights, over: |_, _| 0.0 };
    // (Its rows are 22 m north of the survey's shore, 34 m and 90 m south of it, and so on: the last one before its own shore is just on this side.)
    let around =
        cutout(west - 0.06, middle + 0.04 + 22.0 / DEGREE, |lon, lat| own(lat + if lon < west { 95.0 } else { -95.0 } / DEGREE).max(0.0));
    let (file, _) = made(&[&ground], &around, [11, 15], &[], 0.25).unwrap();
    let heights = Heights::new(&file, file.len() as u64, LIMIT).unwrap();
    let mut way = heights.way(&file);
    let mut seen = [0; 2];
    // (Close to the shore of the survey, and not where it ends, nor where the picture's shore goes from one side to the other.)
    for (row, column) in (70..430).step_by(3).flat_map(|row| (70..530).step_by(3).map(move |column| (row, column))) {
        let [lon, lat] = at(column, row);
        let (tile, [x, y]) = Tile::seen(to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))), 15);
        let north = (lat - middle) * DEGREE;
        if (lon - west).abs() < 0.005 || !(10.0..30.0).contains(&north.abs()) {
            continue;
        }
        let shown = way.to(tile).unwrap().ground(x, y);
        if north > 0.0 {
            assert!((shown - own(lat)).abs() < 1.5, "{north} m north of the shore the survey has {} m, not {shown}", own(lat));
        } else {
            assert!(shown <= 0.0, "{} m south of the shore there is sea, and not {shown} m", -north);
        }
        seen[usize::from(lon < west)] += 1;
    }
    println!("{seen:?} places between 65 and 85 m from the shore of the picture");
    assert!(seen.iter().all(|seen| *seen > 100), "{seen:?}");
}
