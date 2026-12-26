//! Photos of the ground, out of pictures that are made up here, so that it is known what has to come out.
#![forbid(unsafe_code)]

use atlas_assembler::{NOTHING, PhotoAbout, PhotoLevel, PhotoSources, from_plane, photos, to_plane};
use atlas_gate::tiff::Plane;
use atlas_gate::{PhotoWay, Photos};
use atlas_geo::cube::{FACES, Tile, to_unit};
use atlas_geo::photo::{BLOCK, CELLS, CORNERS, Cells, HEM, SIDE};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, geodetic_to_ecef};
use std::collections::HashMap;

const ABOUT: PhotoAbout<'static> = PhotoAbout { name: "Nowhere", when: "never", notice: "made up" };
/// All of the light.
const ALL: f64 = 65_534.0;

/// A picture whose light is known at every place of a plane.
struct Picture<'a> {
    plane: Plane,
    cell: f64,
    /// The west and the north, in cells.
    from: [i64; 2],
    /// Cells across and down.
    size: [usize; 2],
    /// Light from 0 to 1 at a place on the plane, in metres to the east and the north. Below 0 there is no picture.
    light: &'a dyn Fn(f64, f64) -> [f64; 3],
}

impl Picture<'_> {
    /// Adds it in parts of so many cells, or the last part first.
    fn add(&self, sources: &mut PhotoSources, part: usize, turned: bool) {
        let mut parts: Vec<[usize; 2]> =
            (0..self.size[1]).step_by(part).flat_map(|y| (0..self.size[0]).step_by(part).map(move |x| [x, y])).collect();
        if turned {
            parts.reverse();
        }
        for [x, y] in parts {
            let [wide, high] = [self.size[0] - x, self.size[1] - y].map(|left| left.min(part));
            let west = (self.from[0] + x as i64) as f64 * self.cell;
            let north = (self.from[1] - y as i64) as f64 * self.cell;
            let light = |i: usize| {
                let [east, north] = [west + ((i % wide) as f64 + 0.5) * self.cell, north - ((i / wide) as f64 + 0.5) * self.cell];
                let light = (self.light)(east, north);
                if light[0] < 0.0 { NOTHING } else { light.map(|light| (ALL * light).round() as u16) }
            };
            let cells: Vec<[u16; 3]> = (0..wide * high).map(light).collect();
            sources.add(self.plane, self.cell, [west, north], wide, &cells).unwrap();
        }
    }
}

fn made(pictures: &[Picture<'_>], step: u16) -> (Vec<u8>, Vec<PhotoLevel>) {
    let mut sources = PhotoSources::default();
    pictures.iter().for_each(|picture| picture.add(&mut sources, 170, false));
    photos(sources, ABOUT, [step; 2], 3).unwrap()
}

/// All tiles of a file in which there is a photo.
fn tiles(file: &[u8]) -> HashMap<Tile, Cells> {
    let photos = Photos::new(file, file.len() as u64).unwrap();
    let mut way = PhotoWay::new(&photos, file);
    let mut all = HashMap::new();
    let mut waiting: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    while let Some(tile) = waiting.pop() {
        if let Some(found) = way.to(tile).unwrap() {
            waiting.extend((0..4).filter(|i| found.quarters()[*i as usize]).map(|i| tile.quarter(i)));
            if let Some(cells) = found.cells().filter(|cells| cells.is_some()) {
                all.insert(tile, cells.clone());
            }
        }
    }
    all
}

/// Where the middle of a cell is, or a place next to it, in metres on a plane. The first cells are those of the hem.
fn place(plane: Plane, tile: Tile, column: f64, row: f64) -> [f64; 2] {
    let s = tile.at((column - HEM as f64) / CELLS as f64, (row - HEM as f64) / CELLS as f64);
    let [lon, lat] = [s.y.atan2(s.x), (s.z * WGS84_A / WGS84_B).atan2(s.x.hypot(s.y))];
    to_plane(plane, Geodetic { lat, lon, height: 0.0 })
}

fn srgb(light: f64) -> f64 {
    255.0 * if light <= 0.003_130_8 { 12.92 * light } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }
}

/// Hills of light, one every few kilometres, another in each colour.
fn hills(east: f64, north: f64) -> [f64; 3] {
    let wave = |long: f64, slant: f64| 0.35 + 0.3 * ((east + slant * north) / long).sin() * ((north - slant * east) / long).cos();
    [wave(900.0, 0.3), wave(1200.0, -0.2), wave(700.0, 0.6)]
}

/// Light and dark without any order, cell by cell.
fn noise(east: f64, north: f64) -> [f64; 3] {
    let cell = |of: f64| ((east / 50.0).floor() * 12.9898 * of + (north / 50.0).floor() * 78.233).sin().abs() * 43_758.545;
    [1.0, 1.7, 2.3].map(|of| cell(of).fract())
}

/// 20 x 15 km of the Alps in cells of 50 m.
fn alps(light: &dyn Fn(f64, f64) -> [f64; 3]) -> Picture<'_> {
    Picture { plane: Plane::Swiss, cell: 50.0, from: [52_400, 22_100], size: [400, 300], light }
}

#[test]
fn every_cell_has_the_colour_that_is_there() {
    let (file, levels) = made(&[alps(&hills)], 4);
    let all = tiles(&file);
    assert_eq!(levels.len(), 10, "cells of 50 m belong on level 9");
    let mut seen = [0; 10];
    let mut off = [0.0; 10];
    for (tile, cells) in &all {
        let level = usize::from(tile.level);
        for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))) {
            if cells.share(x, y) < 255 {
                continue;
            }
            let [east, north] = place(Plane::Swiss, *tile, x as f64 + 0.5, y as f64 + 0.5);
            let right = hills(east, north).map(srgb);
            let own = cells.colour(x, y).map(f64::from);
            if (HEM..SIDE - HEM).contains(&x) && (HEM..SIDE - HEM).contains(&y) {
                seen[level] += 1;
                off[level] += own.iter().zip(right).map(|(own, right)| (own - right).powi(2)).sum::<f64>();
            }
            // (Coarser cells have the middle of what is around them, where the light bends.)
            let most = [1.5, 3.0].get(9 - level).copied().unwrap_or(f64::MAX);
            assert!(own.iter().zip(right).all(|(own, right)| (own - right).abs() < most), "{tile:?} {x} {y}: {own:?} and not {right:?}");
        }
    }
    assert!(seen[9] > 60_000 && seen[8] > 12_000, "{seen:?}");
    // What the maker says is what is so.
    for (number, level) in levels.iter().enumerate() {
        let photos = all.keys().filter(|tile| usize::from(tile.level) == number).count();
        assert_eq!((level.photos, level.cells), (photos, seen[number]), "{number}");
        assert!(level.tiles >= photos && (level.tiles > 0) == (level.bytes > 0));
    }
    let own = (off[9] / (3 * seen[9]) as f64).sqrt();
    assert!(levels[9].off < 1.0 && (own - levels[9].off).abs() < 0.5, "{own} and {}", levels[9].off);
    let blocks: usize = levels.iter().map(|level| level.bytes).sum();
    assert!(blocks < file.len() && file.len() < blocks + 400);
}

#[test]
fn there_is_a_photo_where_all_of_it_is_known() {
    // A lake of nothing in the middle, 600 m wide.
    let middle = [2_630_000.0, 1_097_500.0];
    let far = |east: f64, north: f64| (east - middle[0]).hypot(north - middle[1]);
    let light = |east: f64, north: f64| if far(east, north) < 300.0 { [-1.0; 3] } else { hills(east, north) };
    let (file, _) = made(&[alps(&light)], 64);
    let (mut some, mut none) = (0, [0; 2]);
    for (tile, cells) in tiles(&file) {
        // Cells of the picture's copy, and how far those can be that one of a tile is made of.
        let wide = 50.0 * f64::from(1 << (9 - tile.level));
        for (x, y) in (0..CORNERS).flat_map(|y| (0..CORNERS).map(move |x| (x, y))) {
            // How far inside of the picture the cells of its four blocks are, and how far from the lake.
            let (mut inside, mut dry) = (f64::MAX, f64::MAX);
            for (i, j) in (0..=16).flat_map(|j| (0..=16).map(move |i| (i, j))) {
                let at = [x, y].map(|at| (at * BLOCK) as f64 - 8.0);
                let [east, north] = place(Plane::Swiss, tile, at[0] + f64::from(i), at[1] + f64::from(j));
                inside = inside.min(east - 2_620_000.0).min(2_640_000.0 - east).min(north - 1_090_000.0).min(1_105_000.0 - north);
                dry = dry.min(far(east, north) - 300.0);
            }
            let is = cells.corner(x, y);
            if inside.min(dry) > 2.0 * wide {
                assert!(is, "{tile:?} {x} {y}: {inside} m inside, {dry} m from the lake");
                some += 1;
            } else if inside < -wide || dry < -wide {
                assert!(!is, "{tile:?} {x} {y}: {inside} m inside, {dry} m from the lake");
                none[usize::from(inside > 0.0)] += 1;
            }
        }
    }
    assert!(some > 1_500 && none[0] > 5_000 && none[1] > 10, "{some} {none:?}");

    // And no tile is missing: wherever the picture goes on for 1,500 m more on every side (16 cells of up to 76 m, at a slant) there is a photo on the finest level.
    let all = tiles(&file);
    for (i, j) in (0..=60).flat_map(|j| (0..=60).map(move |i| (i, j))) {
        let [east, north] = [2_621_500.0 + 17_000.0 / 60.0 * f64::from(i), 1_091_500.0 + 200.0 * f64::from(j)];
        if far(east, north) < 1_800.0 {
            continue;
        }
        let place = from_plane(Plane::Swiss, [east, north], 0.0);
        let (tile, [u, v]) = Tile::seen(to_unit(geodetic_to_ecef(place)), 9);
        let cell = [u, v].map(|at| (at * CELLS as f64) as usize + HEM);
        assert_eq!(all.get(&tile).map(|cells| cells.share(cell[0], cell[1])), Some(255), "{east} {north}: {tile:?}");
    }
}

/// A tile may have no more of a picture than a corner. It has a photo there all the same: 25.6 km of the Arctic, where the plane lies aslant
/// to the tiles, so that the corner of one comes in between two of the places, 64 cells apart, that are looked at to find out where there is
/// something.
#[test]
fn a_tile_has_a_photo_if_only_its_corner_is_in_the_picture() {
    let (plane, cell, size) = (Plane::Arctic, 100.0, 256);
    let light = |_: f64, _: f64| [0.5; 3];
    let from = [57 * 256, 8 * 256];
    let (file, levels) = made(&[Picture { plane, cell, from, size: [size; 2], light: &light }], 100);
    assert_eq!(levels.len(), 9);
    let [west, north] = from.map(|cells| cells as f64 * cell);
    let wide = size as f64 * cell;
    let narrow = Tile { level: 8, face: 4, x: 146, y: 153 };
    let all = tiles(&file);
    let mut seen = [0; 2];
    for tile in (0..9).map(|i| Tile { x: narrow.x - 1 + i % 3, y: narrow.y - 1 + i / 3, ..narrow }) {
        // The corners of its blocks around which 16 x 16 cells, and two of the picture's more, are in it.
        let is_inside = |x: usize, y: usize| {
            [[0.0, 0.0], [16.0, 0.0], [0.0, 16.0], [16.0, 16.0]].iter().all(|[i, j]| {
                let [east, up] = place(plane, tile, (x * BLOCK) as f64 - 8.0 + i, (y * BLOCK) as f64 - 8.0 + j);
                (east - west).min(west + wide - east).min(north - up).min(up - north + wide) > 2.0 * cell
            })
        };
        let corners: Vec<(usize, usize)> =
            (0..CORNERS).flat_map(|y| (0..CORNERS).map(move |x| (x, y))).filter(|(x, y)| is_inside(*x, *y)).collect();
        let is_there = |(x, y): &(usize, usize)| all.get(&tile).is_some_and(|cells| cells.corner(*x, *y));
        assert!(corners.iter().all(is_there), "{tile:?}: {corners:?}");
        seen[usize::from(tile == narrow)] += corners.len();
    }
    assert!(seen[0] > 100 && (1..10).contains(&seen[1]), "{seen:?} corners");
}

/// With what the chances begin is learned from the photos themselves. Else each tile would have to learn it anew, and most are too short
/// for that.
#[test]
fn a_photo_takes_few_bytes() {
    // It is 6,552 and 1,801 bytes. If every chance began at one half it would be 7,401 and 2,267.
    for (light, step, most) in [(&hills as &dyn Fn(f64, f64) -> [f64; 3], 160, 6_900), (&noise, 2000, 2_000)] {
        let (file, _) = made(&[alps(light)], step);
        assert!(file.len() <= most, "{} bytes in steps of {step}", file.len());
    }
}

/// Half as much light is not half as much of a number in a photo.
#[test]
fn a_coarser_cell_has_the_light_of_all_that_is_in_it() {
    let stripes = |east: f64, _: f64| if (east / 50.0).floor() % 2.0 == 0.0 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.2] };
    let (file, _) = made(&[alps(&stripes)], 8);
    let right = [srgb(0.5), 0.0, srgb(0.6)];
    let mut seen = 0;
    for (tile, cells) in tiles(&file).iter().filter(|(tile, _)| tile.level < 9) {
        for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))).filter(|(x, y)| cells.share(*x, *y) == 255) {
            let own = cells.colour(x, y);
            assert!(
                own.iter().zip(right).all(|(own, right)| (f64::from(*own) - right).abs() < 3.0),
                "{tile:?} {x} {y}: {own:?} and not {right:?}"
            );
            seen += 1;
        }
    }
    assert!(seen > 15_000, "{seen}");
}

/// Where a picture ends, and around what it does not know, nothing is made up on any level: all that is shown is as dark as all of the picture is.
#[test]
fn nothing_is_made_up_where_a_picture_ends() {
    // Lakes of nothing, one every 5 km, and edges that no cell of a copy ends at.
    let is_lake = |at: f64| (at / 5000.0).fract() * 5000.0 < 330.0;
    let dark = |east: f64, north: f64| if is_lake(east) && is_lake(north) { [-1.0; 3] } else { [0.10, 0.06, 0.03] };
    let (file, _) = made(&[Picture { from: [52_397, 22_103], ..alps(&dark) }], 8);
    let right = [0.10, 0.06, 0.03].map(srgb);
    let mut seen = [0; 10];
    for (tile, cells) in tiles(&file) {
        for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))).filter(|(x, y)| cells.share(*x, *y) > 0) {
            let own = cells.colour(x, y);
            assert!(
                own.iter().zip(right).all(|(own, right)| (f64::from(*own) - right).abs() < 3.0),
                "{tile:?} {x} {y}: {own:?} and not {right:?}"
            );
            seen[usize::from(tile.level)] += 1;
        }
    }
    assert!(seen[8] > 5_000 && seen[9] > 40_000, "{seen:?}");
}

/// What two tiles have in common is the same in both to the last digit, however coarse the steps are.
#[test]
fn neighbours_have_the_same_at_their_border() {
    for step in [40, 700] {
        let (file, _) = made(&[alps(&noise)], step);
        let all = tiles(&file);
        let (mut borders, mut cells) = (0, 0);
        for (tile, own) in &all {
            for (beside, [along, up]) in [
                (Tile { x: tile.x + 1, ..*tile }, [1, 0]),
                (Tile { y: tile.y + 1, ..*tile }, [0, 1]),
                (Tile { x: tile.x + 1, y: tile.y + 1, ..*tile }, [1, 1]),
            ] {
                let Some(theirs) = all.get(&beside) else { continue };
                borders += 1;
                for (x, y) in (along * CELLS..SIDE).flat_map(|x| (up * CELLS..SIDE).map(move |y| (x, y))) {
                    let there = (x - along * CELLS, y - up * CELLS);
                    assert_eq!(own.colour(x, y), theirs.colour(there.0, there.1), "{tile:?} {x} {y}");
                    assert_eq!(own.share(x, y), theirs.share(there.0, there.1), "{tile:?} {x} {y}");
                    cells += usize::from(own.share(x, y) == 255);
                }
            }
        }
        assert!(borders > 6 && cells > 6_000, "{borders} borders, {cells} cells");
    }
}

#[test]
fn the_finer_picture_goes_before_the_coarser_one() {
    let (red, blue) = (|_: f64, _: f64| [0.8, 0.1, 0.1], |_: f64, _: f64| [0.1, 0.1, 0.8]);
    // 5 x 5 km in the middle in cells of 12.5 m.
    let finer = Picture { cell: 12.5, from: [210_200, 87_960], size: [400, 400], ..alps(&red) };
    for order in [[0, 1], [1, 0]] {
        let mut sources = PhotoSources::default();
        let both = [alps(&blue), Picture { light: &red, ..finer }];
        order.iter().for_each(|i| both[*i].add(&mut sources, 170, false));
        let (file, levels) = photos(sources, ABOUT, [64; 2], 2).unwrap();
        assert_eq!(levels.len(), 12);
        let mut seen = [[0; 2]; 12];
        for (tile, cells) in tiles(&file) {
            let wide = 12.5 * f64::from(1 << (11 - tile.level));
            for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))).filter(|(x, y)| cells.share(*x, *y) == 255) {
                let [east, north] = place(Plane::Swiss, tile, x as f64 + 0.5, y as f64 + 0.5);
                let inside = (east - 2_627_500.0).min(2_632_500.0 - east).min(north - 1_094_500.0).min(1_099_500.0 - north);
                let [r, _, b] = cells.colour(x, y);
                // (Waves are cut off, so a change of colour is felt some cells beside it, but which of the two it is stays plain.)
                if inside.abs() > 3.0 * wide {
                    assert_eq!(r > b, inside > 0.0, "{tile:?} {x} {y}: {r} {b}, {inside} m");
                    seen[usize::from(tile.level)][usize::from(inside > 0.0)] += 1;
                }
            }
        }
        assert!(seen[9][0] > 50_000 && seen[9][1] > 5_000, "{seen:?}");
        // Where there is nothing so fine there is no photo that only looks like it.
        assert!([10, 11].iter().all(|level: &usize| seen[*level][0] == 0 && seen[*level][1] > 20_000), "{seen:?}");
    }
}

#[test]
fn a_file_depends_on_the_pictures_alone() {
    let mut files = [(1, 170, false), (3, 170, true), (4, 61, false)].iter().map(|(threads, part, turned)| {
        let mut sources = PhotoSources::default();
        alps(&noise).add(&mut sources, *part, *turned);
        photos(sources, ABOUT, [160, 200], *threads).unwrap().0
    });
    let first = files.next().unwrap();
    assert!(files.all(|file| file == first));
}

#[test]
fn a_file_says_where_its_photos_are() {
    let frame = |file: &[u8]| {
        let photos = Photos::new(&file[..Photos::FIRST.min(file.len())], file.len() as u64).unwrap();
        assert_eq!([photos.name(), photos.when(), photos.notice()], [ABOUT.name, ABOUT.when, ABOUT.notice]);
        photos.frame().map(|place| [place.lat(), place.lon()].map(|steps| f64::from(steps) * 1e-7))
    };
    // From swisstopo's own formulas for the corners: 45.96 to 46.10 north, 7.69 to 7.95 east.
    let [low, high] = frame(&made(&[alps(&hills)], 200).0);
    assert!((low[0] - 45.96).abs() < 0.01 && (high[0] - 46.10).abs() < 0.01, "{low:?} {high:?}");
    assert!((low[1] - 7.69).abs() < 0.01 && (high[1] - 7.95).abs() < 0.01, "{low:?} {high:?}");
    // In the Arctic, on both sides of the line where the date changes.
    let light = |_: f64, _: f64| [0.5; 3];
    let arctic = Picture { plane: Plane::Arctic, cell: 100.0, from: [-15_100, 15_100], size: [200, 200], light: &light };
    let (file, levels) = made(&[arctic], 200);
    let [low, high] = frame(&file);
    assert!(low[1] > 179.0 && high[1] < -179.0 && low[0] > 70.0 && high[0] < 72.0 && low[0] < high[0], "{low:?} {high:?}");
    assert!(levels[8].photos > 0);
}

#[test]
fn what_cannot_be_made_is_refused() {
    let mut sources = PhotoSources::default();
    let cells = [[1; 3]; 6];
    let refused = |result: Result<(), String>, part: &str| {
        let why = result.unwrap_err();
        assert!(why.contains(part), "{why}");
    };
    refused(sources.add(Plane::Swiss, 50.0, [2_620_010.0, 1_105_000.0], 3, &cells), "do not begin with a whole one");
    refused(sources.add(Plane::Swiss, 50.0, [2_620_000.0, 1_105_010.0], 3, &cells), "do not begin with a whole one");
    refused(sources.add(Plane::Swiss, 50.0, [2_620_000.0, 1_105_000.0], 0, &cells), "do not begin with a whole one");
    refused(sources.add(Plane::Swiss, 0.001, [2_620_000.0, 1_105_000.0], 3, &cells), "no level");
    let make = |about: PhotoAbout<'_>, steps: [u16; 2], some: bool| {
        let mut sources = PhotoSources::default();
        if some {
            alps(&hills).add(&mut sources, 200, false);
        }
        photos(sources, about, steps, 1).map(|_| ())
    };
    refused(make(ABOUT, [100; 2], false), "no pictures");
    refused(make(ABOUT, [0, 100], true), "steps");
    refused(make(ABOUT, [100, 5000], true), "steps");
    refused(make(PhotoAbout { notice: "", ..ABOUT }, [100; 2], true), "no text");
    refused(make(PhotoAbout { name: "two\nlines", ..ABOUT }, [100; 2], true), "no text");
    refused(make(PhotoAbout { notice: "  ", ..ABOUT }, [100; 2], true), "nothing that is seen");
    refused(make(PhotoAbout { when: "2023\u{200b}", ..ABOUT }, [100; 2], true), "a sign that nobody sees");
    refused(make(PhotoAbout { when: &"long".repeat(30), ..ABOUT }, [100; 2], true), "no text");
}
