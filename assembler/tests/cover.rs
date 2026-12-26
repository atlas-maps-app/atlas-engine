//! What covers the ground, out of maps that are made up here, so that it is known what has to come out.
#![forbid(unsafe_code)]

use atlas_assembler::{ClassMap, CoverLevel, LEAST, Sheet, cover};
use atlas_gate::{Cover, CoverWay, Covered, Ground, UnpackedCover};
use atlas_geo::cover::{CELLS, Cells, Room, SIDE};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
use std::collections::{HashMap, HashSet};

const NOTICE: &str = "made up";

/// Cells to a degree, along a side of a sheet (15 degrees), and along a side of a part. The last part of a row is narrower.
const PER_DEGREE: u32 = 24;
const SHEET: u32 = 15 * PER_DEGREE;
const PART: u32 = 100;

/// A map on which the class at a place is known: longitude and latitude in degrees. Beyond its sheets nothing is.
fn made(
    ground: &(dyn Fn(f64, f64) -> u8 + Sync),
    sheets: &[Sheet],
    levels: u8,
    threads: usize,
) -> Result<(Vec<u8>, Vec<CoverLevel>), String> {
    made_with(ground, sheets, 0, levels, threads)
}

/// The same with another class beyond them.
fn made_with(
    ground: &(dyn Fn(f64, f64) -> u8 + Sync),
    sheets: &[Sheet],
    beyond: u8,
    levels: u8,
    threads: usize,
) -> Result<(Vec<u8>, Vec<CoverLevel>), String> {
    let part = |sheet: usize, part: usize| {
        let across = SHEET.div_ceil(PART);
        let [x, y] = [part as u32 % across * PART, part as u32 / across * PART];
        let at = |place: usize, cell: u32| {
            f64::from(sheets[sheet].place[place] * SHEET + cell) / f64::from(PER_DEGREE) + 0.5 / f64::from(PER_DEGREE)
        };
        let columns = || x..(x + PART).min(SHEET);
        Ok((y..(y + PART).min(SHEET))
            .flat_map(|row| columns().map(move |column| ground(at(0, column) - 180.0, 90.0 - at(1, row))))
            .collect())
    };
    cover(&ClassMap { per_degree: PER_DEGREE, cells: SHEET, side: PART, sheets, beyond, part: &part, threads }, levels, NOTICE)
}

fn earth() -> Vec<Sheet> {
    (0..12).flat_map(|y| (0..24).map(move |x| Sheet { place: [x, y] })).collect()
}

/// All tiles of a file that have cells, and those of one class.
fn tiles(file: &[u8]) -> (HashMap<Tile, Cells>, HashMap<Tile, u8>) {
    let cover = Cover::whole(file).unwrap();
    assert_eq!(cover.notice(), NOTICE);
    let mut way = CoverWay::new(&cover, file);
    let (mut all, mut plain) = (HashMap::new(), HashMap::new());
    let mut waiting: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    while let Some(tile) = waiting.pop() {
        match way.to(tile).unwrap() {
            Covered::All(class) => {
                plain.insert(tile, class);
            }
            Covered::Cells(cells) => {
                all.insert(tile, cells.clone());
                if tile.level + 1 < cover.levels() {
                    waiting.extend([0, 1, 2, 3].map(|i| tile.quarter(i)));
                }
            }
            Covered::Coarser(_) => {}
        }
    }
    (all, plain)
}

/// Longitude and latitude of a place in a tile, in degrees.
fn degrees(tile: Tile, x: f64, y: f64) -> [f64; 2] {
    let s = tile.at(x, y);
    [s.y.atan2(s.x).to_degrees(), (s.z * WGS84_A / WGS84_B).atan2(s.x.hypot(s.y)).to_degrees()]
}

/// Large fields with borders at slants, islands in a sea, and ice at the ends.
fn fields(lon: f64, lat: f64) -> u8 {
    let wave = (0.11 * lon + 0.05 * lat).sin() + (0.07 * lat - 0.02 * lon).cos();
    match wave {
        _ if lat.abs() > 72.0 => 7,
        w if w < 0.0 => 8,
        w if w < 0.6 => 1,
        w if w < 1.1 => 3,
        w if w < 1.5 => 4,
        _ => 6,
    }
}

/// How far it is to another class, at least, in degrees of latitude, up to `far`.
fn clear(ground: &dyn Fn(f64, f64) -> u8, [lon, lat]: [f64; 2], far: f64) -> bool {
    let own = ground(lon, lat);
    let wide = far / lat.to_radians().cos().max(0.05);
    (0..32).map(|i| f64::from(i) * std::f64::consts::PI / 16.0).all(|angle| {
        [0.35, 0.7, 1.0]
            .iter()
            .all(|part| ground(lon + part * wide * angle.cos(), (lat + part * far * angle.sin()).clamp(-90.0, 90.0)) == own)
    })
}

/// Of every cell it is known what is there.
#[test]
fn every_cell_has_the_class_that_is_there() {
    let (file, levels) = made(&fields, &earth(), 3, 4).unwrap();
    let (all, plain) = tiles(&file);
    let mut looked = 0;
    for (tile, cells) in &all {
        // A cell of this level in degrees, in the middle of a face, and half as much again for its corners.
        let size = 90.0 / (CELLS << tile.level) as f64;
        for (x, y) in (0..CELLS).step_by(7).flat_map(|y| (0..CELLS).step_by(5).map(move |x| (x, y))) {
            let [u, v] = [x, y].map(|at| (at as f64 + 0.5) / CELLS as f64);
            let place = degrees(*tile, u, v);
            if clear(&fields, place, 1.6 * size) {
                assert_eq!(cells.at(u, v), fields(place[0], place[1]), "{tile:?} {x} {y}: {place:?}");
                looked += 1;
            }
        }
    }
    for (tile, class) in &plain {
        for (x, y) in [(0.1, 0.1), (0.5, 0.5), (0.9, 0.3), (0.2, 0.8)] {
            let place = degrees(*tile, x, y);
            assert_eq!(*class, fields(place[0], place[1]));
        }
    }
    assert!(looked > 100_000 && plain.len() > 1, "{looked} cells, {} tiles of one class", plain.len());
    for (number, level) in levels.iter().enumerate() {
        let blocks = all.keys().filter(|tile| usize::from(tile.level) == number).count();
        assert_eq!(level.tiles - level.plain, blocks);
        assert_eq!(level.cells.iter().sum::<u64>(), (level.tiles * CELLS * CELLS) as u64);
        assert_eq!(level.cells[0], 0);
    }
    // (Three levels, and learned from no more tiles than there are.)
    let cells: u64 = levels.iter().map(|level| level.cells.iter().sum::<u64>()).sum();
    let bits = 8.0 * levels.iter().map(|level| level.bytes).sum::<usize>() as f64 / cells as f64;
    assert!(bits < 0.08, "{bits:.3} bits for a cell of large fields");
    // It is the same however many there are to do it.
    assert!(made(&fields, &earth(), 3, 1).unwrap().0 == file);
}

/// Ground without any order: patches of every size.
fn speckled(lon: f64, lat: f64) -> u8 {
    let at = |step: f64| [(lon / step).floor() as i64, (lat / step).floor() as i64];
    let mixed = |[x, y]: [i64; 2], turn: u64| {
        let z = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (y as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9) ^ turn;
        let z = (z ^ z >> 29).wrapping_mul(0x94d0_49bb_1331_11eb);
        z >> 33
    };
    if mixed(at(0.5), 1) % 5 == 0 { 2 + (mixed(at(0.5), 2) % 8) as u8 } else { 1 + (mixed(at(6.0), 3) % 4) as u8 }
}

/// Neighbours have the same cells on both sides of a border, also where the face of the cube ends, and what is on a coarser level is
/// on the next finer one as well.
#[test]
fn neighbours_and_levels_agree() {
    let (file, _) = made(&speckled, &earth(), 3, 4).unwrap();
    let (all, plain) = tiles(&file);
    assert!(all.len() >= 6 + 24 + 90, "{} tiles, {} of one class", all.len(), plain.len());
    // The place of a cell of the hem is in another tile: there it is the same.
    let mut looked = 0;
    for (tile, cells) in &all {
        for (x, y) in (0..CELLS).flat_map(|at| [(0, at + 1), (SIDE - 1, at + 1), (at + 1, 0), (at + 1, SIDE - 1)]) {
            let [u, v] = [x, y].map(|at| (at as f64 - 0.5) / CELLS as f64);
            // Beyond the edge of a face the next cell is as far along the other face, and not straight on.
            let inside = [(tile.x, u), (tile.y, v)]
                .iter()
                .all(|(at, within)| (0.0..f64::from(1u32 << tile.level)).contains(&(f64::from(*at) + within)));
            let own = cells.rows()[y][x];
            let other = if inside {
                Tile::seen(tile.at(u, v), tile.level)
            } else {
                let side = if x == SIDE - 1 {
                    0
                } else if x == 0 {
                    1
                } else if y == SIDE - 1 {
                    2
                } else {
                    3
                };
                let (other, back) = tile.beside(side);
                let (along, near) = (if side < 2 { v } else { u }, 0.5 / CELLS as f64);
                (other, [[1.0 - near, along], [near, along], [along, 1.0 - near], [along, near]][usize::from(back)])
            };
            let there = all.get(&other.0).map_or_else(|| plain[&other.0], |cells| cells.at(other.1[0], other.1[1]));
            assert_eq!(own, there, "{tile:?} {x} {y}");
            looked += 1;
        }
    }
    assert!(looked > 100_000);

    let (mut patches, mut small) = (0, 0);
    for (tile, cells) in all.iter().filter(|(tile, _)| tile.level < 2) {
        let own = |x: usize, y: usize| cells.rows()[y + 1][x + 1];
        let mut seen = HashSet::new();
        for start in (0..CELLS * CELLS).map(|i| (i % CELLS, i / CELLS)) {
            if !seen.insert(start) {
                continue;
            }
            let (mut patch, mut next) = (vec![start], 0);
            while let Some(&(x, y)) = patch.get(next) {
                next += 1;
                for (a, b) in
                    (y.saturating_sub(1)..(y + 2).min(CELLS)).flat_map(|b| (x.saturating_sub(1)..(x + 2).min(CELLS)).map(move |a| (a, b)))
                {
                    if own(a, b) == own(x, y) && seen.insert((a, b)) {
                        patch.push((a, b));
                    }
                }
            }
            // Those at the border of the tile may go on beyond it.
            if patch.iter().any(|(x, y)| [*x, *y].iter().any(|at| *at == 0 || *at == CELLS - 1)) {
                continue;
            }
            let there = patch.iter().any(|(x, y)| {
                let quarter = tile.quarter((x / 128 + y / 128 * 2) as u32);
                let finer = |a: usize, b: usize| {
                    let [u, v] = [2 * x % 256 + a, 2 * y % 256 + b].map(|at| (at as f64 + 0.5) / 256.0);
                    all.get(&quarter).map_or_else(|| plain[&quarter], |cells| cells.at(u, v))
                };
                [(0, 0), (1, 0), (0, 1), (1, 1)].iter().any(|(a, b)| finer(*a, *b) == own(*x, *y))
            });
            assert!(there, "a patch of {} cells in {tile:?} at {start:?} is not on the next finer level", patch.len());
            patches += 1;
            small += usize::from(patch.len() < LEAST);
        }
    }
    assert!(patches > 1000 && small * 200 < patches, "{small} of {patches} patches are too small");
}

/// Some sheets by themselves give the same tiles as with others around them, but for those at its border, and beyond it nothing is known.
#[test]
fn a_part_of_the_map_is_enough_for_its_tiles() {
    let around: Vec<Sheet> = (4..7).flat_map(|y| (12..16).map(move |x| Sheet { place: [x, y] })).collect();
    let (whole, _) = tiles(&made(&speckled, &around, 5, 4).unwrap().0);
    // From 15 to 45 degrees east and from the equator to 15 degrees north.
    let sheets = [Sheet { place: [13, 5] }, Sheet { place: [14, 5] }];
    let (file, levels) = made(&speckled, &sheets, 5, 4).unwrap();
    let (part, plain) = tiles(&file);
    let (mut same, mut nothing) = (0, 0);
    for (tile, cells) in &part {
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)].map(|(x, y)| degrees(*tile, x, y));
        // So far it can matter what is beyond, on this level and on the finer ones.
        let far = 90.0 / (CELLS << tile.level) as f64 * if tile.level == 4 { 45.0 } else { 100.0 };
        if corners.iter().all(|[lon, lat]| (15.0 + far..45.0 - far).contains(lon) && (far..15.0 - far).contains(lat)) {
            assert!(whole[tile] == *cells, "{tile:?}");
            same += 1;
        }
        for (x, y) in (0..CELLS * CELLS).step_by(97).map(|i| ((i % CELLS) as f64 + 0.5, (i / CELLS) as f64 + 0.5)) {
            let [u, v] = [x, y].map(|at| at / CELLS as f64);
            let [lon, lat] = degrees(*tile, u, v);
            let cell = 1.5 * 90.0 / (CELLS << tile.level) as f64;
            if !(15.0 - cell..45.0 + cell).contains(&lon) || !(-cell..15.0 + cell).contains(&lat) {
                assert_eq!(cells.at(u, v), 0, "{tile:?} at {lon} {lat}");
                nothing += 1;
            }
        }
    }
    assert!(same > 3 && nothing > 1000, "{same} tiles are the same, {nothing} places are not known");
    assert_eq!(plain[&Tile::whole(3)], 0);
    // Every tile of the finest level in which something is known is there, though little is of some of them.
    let mut finest = HashSet::new();
    for (i, j) in (0..600).flat_map(|j| (0..1200).map(move |i| (i, j))) {
        let (lon, lat) = ((15.0125 + 0.025 * f64::from(i)).to_radians(), (0.0125 + 0.025 * f64::from(j)).to_radians());
        let beta = (lat.tan() * WGS84_B / WGS84_A).atan();
        finest.insert(Tile::seen(DVec3::new(beta.cos() * lon.cos(), beta.cos() * lon.sin(), beta.sin()), 4).0);
    }
    let there: HashSet<Tile> = part.keys().filter(|tile| tile.level == 4).copied().collect();
    assert_eq!((there == finest, levels[4].tiles), (true, finest.len()));
}

#[test]
fn what_is_no_map_is_refused() {
    let one = [Sheet { place: [13, 5] }];
    let why = |sheets: &[Sheet], levels: u8| made(&|_, _| 1, sheets, levels, 2).err();
    assert_eq!(why(&one, 2), None);
    assert_eq!(why(&one, 0).as_deref(), Some("0 levels, and there can be 1 to 16"));
    assert_eq!(why(&one, 17).as_deref(), Some("17 levels, and there can be 1 to 16"));
    assert_eq!(why(&[], 2).as_deref(), Some("a map that is not made of whole sheets"));
    assert_eq!(why(&[one[0], one[0]], 2).as_deref(), Some("sheet 1 is where another one is"));
    assert_eq!(why(&[one[0], Sheet { place: [24, 0] }], 2).as_deref(), Some("sheet 1 is not on the Earth"));
    assert_eq!(why(&[Sheet { place: [0, 12] }], 2).as_deref(), Some("sheet 0 is not on the Earth"));

    let with = |part: &(dyn Fn(usize, usize) -> Result<Vec<u8>, String> + Sync), notice: &str, cells: u32| {
        cover(&ClassMap { per_degree: PER_DEGREE, cells, side: PART, sheets: &one, beyond: 0, part, threads: 3 }, 2, notice).err()
    };
    let nothing = |_, _| Ok(vec![0; 100]);
    let has_not = "has not the cells that it should have";
    assert!(with(&nothing, NOTICE, SHEET).unwrap().ends_with(has_not));
    assert!(with(&|_, part| Ok(vec![12; if part % 4 == 3 { 6000 } else { 10_000 }]), NOTICE, SHEET).unwrap().ends_with(has_not));
    assert_eq!(with(&|_, _| Err("no such file".into()), NOTICE, SHEET).as_deref(), Some("no such file"));
    assert_eq!(with(&nothing, NOTICE, SHEET + 1).as_deref(), Some("a map that is not made of whole sheets"));
    for notice in ["", "two\nlines", " ", "\u{202e}ti si esohw", &"a".repeat(1001)] {
        assert_eq!(with(&nothing, notice, SHEET).as_deref(), Some("a text about whose data it is that is none"));
    }
    let unknown = |sheets: &[Sheet]| made(&|_, _| 0, sheets, 2, 2).err();
    assert_eq!(unknown(&one).as_deref(), Some("a map on which nothing is known"));
}

/// A small map reaches a little beyond the border of a tile, less than one coarse cell far. On coarser levels nothing is known
/// there, on finer ones there is. The way to these leads through the others.
#[test]
fn what_is_known_is_found_under_tiles_of_which_nothing_is() {
    // On the equator two tiles of level 3 meet at 14.036 degrees east. This is from 14 to 15.
    let (from, sheets) = ([14.0, 0.0], [Sheet { place: [194, 89] }]);
    let ground = |lon: f64, lat: f64| if lat > 0.5 + 0.2 * (20.0 * lon).sin() { 1 } else { 3 };
    let part = |_: usize, _: usize| {
        let at = |i: usize| (i as f64 + 0.5) / 100.0;
        Ok((0..100 * 100).map(|i| ground(from[0] + at(i % 100), from[1] + 1.0 - at(i / 100))).collect())
    };
    let map = ClassMap { per_degree: 100, cells: 100, side: 100, sheets: &sheets, beyond: 0, part: &part, threads: 2 };
    let (file, _) = cover(&map, 7, NOTICE).unwrap();
    let mut way = CoverWay::new(Cover::whole(&file).unwrap(), &file);
    let mut tile_at = |lon: f64, lat: f64, level: u8| {
        let (lon, beta) = (lon.to_radians(), (lat.to_radians().tan() * WGS84_B / WGS84_A).atan());
        let (tile, [x, y]) = Tile::seen(DVec3::new(beta.cos() * lon.cos(), beta.cos() * lon.sin(), beta.sin()), level);
        match way.to(tile).unwrap() {
            Covered::All(class) => (class, true),
            Covered::Cells(cells) => {
                (cells.at(x, y), cells.rows()[1..=CELLS].iter().all(|row| row[1..=CELLS].iter().all(|class| *class == 0)))
            }
            Covered::Coarser(_) => (0, true),
        }
    };
    // The tile to the west of that border is unknown on level 3, all of it, and not on the last level.
    assert_eq!(tile_at(14.02, 0.5, 3), (0, true));
    assert!(!tile_at(14.02, 0.5, 6).1);
    // A cell there is 0.0055 degrees wide.
    for (lon, lat) in (1..100).flat_map(|x| (1..100).map(move |y| (14.0 + 0.01 * f64::from(x), 0.01 * f64::from(y)))) {
        if clear(&ground, [lon, lat], 0.03) && lat > 0.01 && lat < 0.99 && lon < 14.99 {
            assert_eq!(tile_at(lon, lat, 6).0, ground(lon, lat), "{lon} {lat}");
        }
    }
}

/// All cells of a level on the whole globe, made in another way than the assembler makes them: slowly, face by face, without any tile,
/// window or margin.
struct Globe {
    /// Cells along a side of a face.
    n: i64,
    /// Face by face, row by row.
    cells: Vec<u8>,
}

/// The axes of space that go across a face and up it, so that they are right-handed with the one that goes out of it.
fn axes(face: usize) -> [usize; 3] {
    let out = face / 2;
    let two = [(out + 1) % 3, (out + 2) % 3];
    if face % 2 == 0 { [two[0], two[1], out] } else { [two[1], two[0], out] }
}

impl Globe {
    /// Where the cell is that is so many cells across and up on a face, or beyond one of its edges. The cube is 2 n high here,
    /// so the middle of each cell has whole numbers, and what sticks out over an edge is folded down there.
    fn cell(&self, face: usize, x: i64, y: i64) -> Option<usize> {
        let n = self.n;
        let index = |face: usize, x: i64, y: i64| Some(((face as i64 * n + y) * n + x) as usize);
        let (u, v) = (2 * x + 1 - n, 2 * y + 1 - n);
        let (u, v, out) = match (u.abs() > n, v.abs() > n) {
            (false, false) => return index(face, x, y),
            (true, true) => return None,
            (true, false) => (n * u.signum(), v, 2 * n - u.abs()),
            (false, true) => (u, n * v.signum(), 2 * n - v.abs()),
        };
        let mut place = [0; 3];
        for (axis, at) in axes(face).into_iter().zip([u, v, if face % 2 == 0 { out } else { -out }]) {
            place[axis] = at;
        }
        let on = (0..3).find(|axis| place[*axis].abs() == n)?;
        let face = 2 * on + usize::from(place[on] < 0);
        let [across, up, _] = axes(face);
        index(face, (place[across] + n - 1) / 2, (place[up] + n - 1) / 2)
    }

    /// Of 16 places in a cell each has a vote, and the centre half of one. `map` knows the class of a cell of the map by its column and
    /// its row. On the other faces nothing is looked for: there is `beyond`.
    fn seen(n: i64, faces: &[usize], beyond: u8, map: &dyn Fn(i64, i64) -> u8) -> Self {
        let per_degree = f64::from(PER_DEGREE);
        let mut cells = Vec::new();
        for (face, y) in (0..6).flat_map(|face| (0..n).map(move |y| (face, y))) {
            if !faces.contains(&face) {
                cells.extend((0..n).map(|_| beyond));
                continue;
            }
            let axes = axes(face);
            for x in 0..n {
                let class = |a: f64, b: f64| {
                    let mut s = [0.0; 3];
                    s[axes[0]] = 2.0 * (x as f64 + a) / n as f64 - 1.0;
                    s[axes[1]] = 2.0 * (y as f64 + b) / n as f64 - 1.0;
                    s[axes[2]] = if face % 2 == 0 { 1.0 } else { -1.0 };
                    let (lon, lat) = (s[1].atan2(s[0]).to_degrees(), (WGS84_A * s[2]).atan2(WGS84_B * s[0].hypot(s[1])).to_degrees());
                    map((((lon + 180.0) * per_degree) as i64) % (360 * i64::from(PER_DEGREE)), ((90.0 - lat) * per_degree) as i64)
                };
                let places: Vec<u8> =
                    [1.0, 3.0, 5.0, 7.0].iter().flat_map(|b| [1.0, 3.0, 5.0, 7.0].map(|a| class(a / 8.0, b / 8.0))).collect();
                let centre = class(0.5, 0.5);
                let votes = |class: u8| 2 * places.iter().filter(|place| **place == class).count() + usize::from(centre == class);
                cells.push((0..12).rev().max_by_key(|class| votes(*class)).unwrap());
            }
        }
        Self { n, cells }
    }

    /// Those around a cell, with it: eight and itself, or fewer at a corner of the cube.
    fn around(&self, at: usize) -> impl Iterator<Item = (bool, usize)> + '_ {
        let n = self.n as usize;
        let (face, x, y) = (at / n / n, (at % n) as i64, (at / n % n) as i64);
        // The first word says whether they have a side in common.
        (-1..2).flat_map(move |b: i64| (-1..2).filter_map(move |a: i64| Some((a.abs() + b.abs() == 1, self.cell(face, x + a, y + b)?))))
    }

    /// Patches that are too small go to that of those beside them which they have most sides in common with.
    fn merged(mut self) -> Self {
        // Who has more than that stays. The last step comes twice.
        for least in [2, 4, 8, 8] {
            // Every cell belongs to one with a lower number, and the first of a patch to itself.
            let mut first: Vec<usize> = (0..self.cells.len()).collect();
            fn of(first: &mut [usize], mut at: usize) -> usize {
                while first[at] != at {
                    first[at] = first[first[at]];
                    at = first[at];
                }
                at
            }
            for at in 0..self.cells.len() {
                for (_, other) in self.around(at).filter(|(_, other)| self.cells[*other] == self.cells[at]) {
                    let (one, two) = (of(&mut first, at), of(&mut first, other));
                    first[one.max(two)] = one.min(two);
                }
            }
            let mut many = vec![0; self.cells.len()];
            (0..self.cells.len()).for_each(|at| many[of(&mut first, at)] += 1);
            let small: Vec<bool> = (0..self.cells.len()).map(|at| self.cells[at] != 0 && many[of(&mut first, at)] < least).collect();
            let mut sides: HashMap<usize, [i32; 12]> = HashMap::new();
            for at in (0..self.cells.len()).filter(|at| small[*at]) {
                for (_, other) in self.around(at).filter(|(beside, other)| *beside && !small[*other] && self.cells[*other] != 0) {
                    sides.entry(of(&mut first, at)).or_default()[usize::from(self.cells[other])] += 1;
                }
            }
            for at in (0..self.cells.len()).filter(|at| small[*at]) {
                if let Some(sides) = sides.get(&of(&mut first, at)) {
                    self.cells[at] = (1..12).rev().max_by_key(|class| sides[usize::from(*class)]).unwrap();
                }
            }
        }
        self
    }

    /// The next coarser level: of the four classes in a cell the one that weighs most in 4 x 4 cells.
    fn coarser(&self) -> Self {
        let n = self.n / 2;
        let mut cells = Vec::new();
        for (face, y, x) in (0..6).flat_map(|face| (0..n).flat_map(move |y| (0..n).map(move |x| (face, y, x)))) {
            let fine: Vec<(bool, u32, u8)> = (0..16)
                .map(|i| {
                    let (a, b) = (i % 4 - 1, i / 4 - 1);
                    let near = |at: i64| (0..2).contains(&at);
                    let class = self.cell(face, 2 * x + a, 2 * y + b).map_or(0, |at| self.cells[at]);
                    (near(a) && near(b), if near(a) { 3 } else { 1 } * if near(b) { 3 } else { 1 }, class)
                })
                .collect();
            let weighs = |class: u8| {
                let of_it = || fine.iter().filter(move |(.., other)| *other == class);
                (of_it().map(|(_, weight, _)| weight).sum::<u32>(), of_it().filter(|(inside, ..)| *inside).count())
            };
            // Of several that weigh the same the last counts here: the lower left one.
            let inside = fine.iter().rev().filter(|(inside, ..)| *inside).map(|(.., class)| *class);
            cells.push(inside.max_by_key(|class| weighs(*class)).unwrap());
        }
        Self { n, cells }.merged()
    }
}

/// How many cells of a file are others than those of the second maker, hems and their corners included, of how many.
fn different(file: &[u8], finest: Globe) -> [usize; 2] {
    let cover = Cover::whole(file).unwrap();
    let mut way = CoverWay::new(&cover, file);
    let (mut looked, mut different) = (0, 0);
    let mut globe = finest;
    for level in (0..cover.levels()).rev() {
        let tiles = 1 << level;
        assert_eq!(globe.n, 256 * i64::from(tiles));
        for (face, x, y) in (0..FACES).flat_map(|face| (0..tiles).flat_map(move |y| (0..tiles).map(move |x| (face, x, y)))) {
            let is = way.to(Tile { level, face, x, y }).unwrap();
            for (i, j) in (0..258).flat_map(|j| (0..258).map(move |i| (i, j))) {
                let hem = [i, j].iter().any(|at| *at == 0 || *at == 257);
                let own = match is {
                    Covered::Cells(cells) => cells.rows()[j][i],
                    // One of which nothing is known is not made, whatever is in its hem.
                    Covered::All(0) if hem => continue,
                    Covered::All(class) => class,
                    Covered::Coarser(_) => panic!("a tile that is not there"),
                };
                let at = |i: usize, j: usize| {
                    let [column, row] = [(x, i), (y, j)].map(|(tile, at)| 256 * i64::from(tile) + at as i64 - 1);
                    globe.cell(usize::from(face), column, row).map(|at| globe.cells[at])
                };
                // Beyond a corner of the cube the hem has the cell at that corner once more.
                let there = at(i, j).unwrap_or_else(|| at(i.clamp(1, 256), j.clamp(1, 256)).unwrap());
                looked += 1;
                different += usize::from(own != there);
            }
        }
        if level > 0 {
            globe = globe.coarser();
        }
    }
    [different, looked]
}

/// Bricks of 5 x 5 cells of the last of two levels, which lie as the cells of the cube do. On the coarser level a brick would have
/// two and a half cells to a side. Which of two classes gets the cell between them is a tie every time, and by that a brick has four cells
/// there, or six, or nine: some stay, and some are merged. Of all eleven classes, so that few have one of their own beside them.
fn bricks(lon: f64, lat: f64) -> u8 {
    let (lon, beta) = (lon.to_radians(), (lat.to_radians().tan() * WGS84_B / WGS84_A).atan());
    let s = [beta.cos() * lon.cos(), beta.cos() * lon.sin(), beta.sin()];
    let out = (0..3).max_by(|a, b| s[*a].abs().total_cmp(&s[*b].abs())).unwrap();
    let brick = [1, 2].map(|i| ((s[(out + i) % 3] / s[out].abs() + 1.0) * 256.0 / 5.0).floor());
    let mixed = [2.0 * out as f64 + s[out].signum(), brick[0], brick[1]]
        .iter()
        .fold(7u64, |all, one| (all ^ one.to_bits()).wrapping_mul(0x94d0_49bb_1331_11eb).rotate_left(29));
    1 + ((mixed ^ mixed >> 31) % 11) as u8
}

/// Two that know nothing of each other come to the same cells: on the whole Earth, also where many cells are ties, and with some sheets
/// around a corner of the cube, of which one has unknown ground in it. Beyond these is nothing, or water.
#[test]
fn a_second_maker_comes_to_the_same() {
    let same = |what: &str, [different, looked]: [usize; 2]| {
        assert!(looked > 1_000_000 && different == 0, "{what}: {different} of {looked} cells are different");
    };
    let degrees = |column: i64, row: i64| {
        let at = |cell: i64| (cell as f64 + 0.5) / f64::from(PER_DEGREE);
        (at(column) - 180.0, 90.0 - at(row))
    };
    // (Over an edge of the cube the next face counts its cells in another order: only with ties does it matter whose order it is.)
    for (what, ground) in [("the Earth", speckled as fn(f64, f64) -> u8), ("bricks", bricks)] {
        let whole = |column: i64, row: i64| {
            let (lon, lat) = degrees(column, row);
            ground(lon, lat)
        };
        let file = made(&ground, &earth(), 2, 4).unwrap().0;
        same(what, different(&file, Globe::seen(512, &[0, 1, 2, 3, 4, 5], 0, &whole).merged()));
    }

    // The corner is at 45 degrees east and 35.4 north, in the first of these. The last one ends where a tile and the face do, and
    // beyond both ends there is no other: the tiles there have some of its ground in their hems, and nothing else.
    let sheets = [[15, 3], [14, 3], [14, 4], [15, 2], [20, 5]];
    let holes = |lon: f64, lat: f64| if (50.0..53.0).contains(&lon) && (lat + lon + 0.01) % 3.0 < 1.4 { 0 } else { speckled(lon, lat) };
    for beyond in [0, 8] {
        let all: Vec<Sheet> = sheets.iter().map(|place| Sheet { place: *place }).collect();
        let file = made_with(&holes, &all, beyond, 2, 4).unwrap().0;
        let part = |column: i64, row: i64| {
            let (lon, lat) = degrees(column, row);
            let sheet = [column, row].map(|cell| (cell / i64::from(SHEET)) as u32);
            if sheets.contains(&sheet) { holes(lon, lat) } else { beyond }
        };
        same(&format!("with {beyond} beyond"), different(&file, Globe::seen(512, &[0, 2, 4], beyond, &part).merged()));
    }
}

/// Which tiles there are does not hang on the order in which the sheets are named, and what is known at the rim of a sheet is in them.
#[test]
fn sheets_can_be_named_in_any_order() {
    // Small sheets, about as large as a tile of the last level: of 3 degrees and 2.8.
    const LEVELS: u8 = 6;
    let part = |_: usize, _: usize| Ok(vec![3; 30 * 30]);
    let made = |sheets: &[Sheet]| {
        let map = ClassMap { per_degree: 10, cells: 30, side: 30, sheets, beyond: 0, part: &part, threads: 4 };
        cover(&map, LEVELS, NOTICE).unwrap().0
    };
    let mut state = 5u64;
    let mut random = |below: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    let mut looked = 0;
    for _ in 0..4 {
        let [west, north] = [random(118) as u32, 2 + random(53) as u32];
        let mut sheets: Vec<Sheet> = (0..9).map(|i| Sheet { place: [west + i % 3, north + i / 3] }).collect();
        let file = made(&sheets);
        (1..9).for_each(|i| sheets.swap(i, random(i + 1)));
        assert!(made(&sheets) == file, "{sheets:?}");
        // One and a half cells inside of the outer border. A cell of that level is 0.011 degrees wide.
        let mut way = CoverWay::new(Cover::whole(&file).unwrap(), &file);
        let ([left, top], inside) = ([f64::from(west) * 3.0 - 180.0, 90.0 - f64::from(north) * 3.0], 0.017);
        for step in 0..900 {
            let (along, wide) = (inside + f64::from(step) * (9.0 - 2.0 * inside) / 899.0, |lat: f64| inside / lat.to_radians().cos());
            let across = |lat: f64| [left + wide(lat), left + 9.0 - wide(lat)].map(|lon| (lon, lat));
            for (lon, lat) in [(left + along, top - inside), (left + along, top - 9.0 + inside)].into_iter().chain(across(top - along)) {
                if (left + wide(lat)..left + 9.0 - wide(lat)).contains(&(lon + 1e-9)) {
                    let (lon, beta) = (lon.to_radians(), (lat.to_radians().tan() * WGS84_B / WGS84_A).atan());
                    let (tile, [x, y]) = Tile::seen(DVec3::new(beta.cos() * lon.cos(), beta.cos() * lon.sin(), beta.sin()), LEVELS - 1);
                    let class = match way.to(tile).unwrap() {
                        Covered::All(class) => class,
                        Covered::Cells(cells) => cells.at(x, y),
                        Covered::Coarser(_) => 0,
                    };
                    assert_eq!(class, 3, "{lon} {lat} in {tile:?}");
                    looked += 1;
                }
            }
        }
    }
    assert!(looked > 10_000, "{looked} places");
}

/// Two levels stand side by side: right before the faces, and before the quarters of a tile of every second level, is all that they have
/// for quarters, and nothing else. So whoever reads the file from outside has two levels with each read, if they are small.
#[test]
fn quarters_stand_right_before_their_tiles() {
    let (file, _) = made(&speckled, &earth(), 4, 4).unwrap();
    let cover = Cover::whole(&file).unwrap();
    let (mut room, mut groups) = (Room::default(), 0);
    // Where the blocks of these begin and end, and what is in each.
    let mut read = |tiles: &[Tile], above: Option<&UnpackedCover>| {
        let (mut place, mut all) = ([u64::MAX, 0], Vec::new());
        for tile in tiles {
            if let Some(Ground::Block(block)) = cover.ground(*tile, above).unwrap() {
                let block = block.range();
                let mut own = UnpackedCover::default();
                cover.read(*tile, &file[block.start as usize..block.end as usize], above, &mut room, &mut own).unwrap();
                place = [place[0].min(block.start), place[1].max(block.end)];
                all.push(own);
            }
        }
        (place, all)
    };
    let faces: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    let mut waiting = vec![read(&faces, None)];
    while let Some(([start, _], tiles)) = waiting.pop() {
        let mut before = Vec::new();
        for tile in tiles.iter().filter(|tile| tile.quarters().is_some()) {
            let quarters = [0, 1, 2, 3].map(|i| tile.tile().unwrap().quarter(i));
            let (place, finer) = read(&quarters, Some(tile));
            if !finer.is_empty() {
                before.push(place);
            }
            for tile in finer.iter().filter(|tile| tile.quarters().is_some()) {
                let next = read(&[0, 1, 2, 3].map(|i| tile.tile().unwrap().quarter(i)), Some(tile));
                if !next.1.is_empty() {
                    waiting.push(next);
                }
            }
        }
        // Each begins where the one before it ends.
        before.sort();
        let ends = before.iter().skip(1).map(|place| place[0]).chain([start]);
        assert!(before.iter().zip(ends).all(|(place, end)| place[1] == end), "{before:?} before {start}");
        groups += usize::from(before.len() > 1);
    }
    assert!(groups > 15, "{groups} groups");
}
