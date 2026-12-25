//! What covers the ground, out of maps that are made up here, so that it is known what has to come out.
#![forbid(unsafe_code)]

use atlas_assembler::{ClassMap, CoverLevel, LEAST, Sheet, cover};
use atlas_gate::{Cover, CoverWay, Covered};
use atlas_geo::cover::{CELLS, Cells, SIDE};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
use std::collections::{HashMap, HashSet};

const NOTICE: &str = "made up";

/// Cells to a degree, along a side of a sheet (15 degrees), and along a side of a part. The last part of a row is narrower.
const PER_DEGREE: u32 = 24;
const SHEET: u32 = 15 * PER_DEGREE;
const PART: u32 = 100;

/// A map on which the class at a place is known: longitude and latitude in degrees.
fn made(
    ground: &(dyn Fn(f64, f64) -> u8 + Sync),
    sheets: &[Sheet],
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
    cover(&ClassMap { per_degree: PER_DEGREE, cells: SHEET, side: PART, sheets, part: &part, threads }, levels, NOTICE)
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
        cover(&ClassMap { per_degree: PER_DEGREE, cells, side: PART, sheets: &one, part, threads: 3 }, 2, notice).err()
    };
    let nothing = |_, _| Ok(vec![0; 100]);
    let has_not = "has not the cells that it should have";
    assert!(with(&nothing, NOTICE, SHEET).unwrap().ends_with(has_not));
    assert!(with(&|_, part| Ok(vec![12; if part % 4 == 3 { 6000 } else { 10_000 }]), NOTICE, SHEET).unwrap().ends_with(has_not));
    assert_eq!(with(&|_, _| Err("no such file".into()), NOTICE, SHEET).as_deref(), Some("no such file"));
    assert_eq!(with(&nothing, NOTICE, SHEET + 1).as_deref(), Some("a map that is not made of whole sheets"));
    for notice in ["", "two\nlines", &"a".repeat(1001)] {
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
    let map = ClassMap { per_degree: 100, cells: 100, side: 100, sheets: &sheets, part: &part, threads: 2 };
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
