//! Heights of a part of the Earth, from a picture of that part to the tiles that the engine asks for. What should come out is worked
//! out here in f64, by latitude and longitude, out of the picture and out of what is said to be around it.
#![forbid(unsafe_code)]

use atlas_assembler::{Cutout, Level, heights_of_a_part};
use atlas_gate::Heights;
use atlas_geo::cube::{Tile, from_face, to_unit};
use atlas_geo::heights::{CELLS, SIDE};
use atlas_geo::{Geodetic, geodetic_to_ecef};
use atlas_math::DVec3;

const LIMIT: usize = 4 << 20;
const NOTICE: &str = "made up for a test";

/// SplitMix64: the same numbers on every machine.
fn random(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (*seed ^ *seed >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ z >> 31) >> 11) as f64 / (1u64 << 53) as f64
}

/// Longitude and latitude in degrees of a direction from the centre, where the ellipsoid is a sphere.
fn degrees(s: DVec3) -> [f64; 2] {
    // What the sine of the reduced latitude is, by WGS84's flattening.
    let reduced = (s.z / s.length()).asin();
    [s.y.atan2(s.x).to_degrees(), (reduced.tan() / (1.0 - 1.0 / 298.257_223_563)).atan().to_degrees()]
}

/// What is around the picture: low land that rises to the east. It is far from the heights at the picture's border.
fn around(lon: f64) -> f64 {
    100.0 + 3.0 * lon
}

/// 1.5 degrees of longitude and 1 of latitude, with 120 heights in each, each of them another one, and one peak.
fn mountains() -> Cutout {
    let mut seed = 7;
    let (columns, rows) = (181, 121);
    let mut heights: Vec<f32> = (0..columns * rows).map(|_| (3000.0 + 900.0 * random(&mut seed)) as f32).collect();
    heights[60 * columns + 91] = 8848.86;
    Cutout { first: [86.2, 28.4], per_degree: [120, 120], columns, heights }
}

fn made(cutout: &Cutout, levels: [u8; 2], metres: f64) -> Result<(Vec<u8>, Heights, Vec<Level>), String> {
    let (file, levels) = heights_of_a_part(cutout, &mut |s| Ok(around(degrees(s)[0])), levels, metres, NOTICE)?;
    let heights = Heights::new(&file, file.len() as u64, LIMIT).map_err(|refused| refused.to_string())?;
    Ok((file, heights, levels))
}

/// Where a place of a level is on the globe: its longitude and latitude.
fn place(face: u8, level: u8, [column, row]: [u64; 2]) -> [f64; 2] {
    let on = |at: u64| 2.0 * at as f64 / (CELLS << level) as f64 - 1.0;
    degrees(from_face(face, DVec3::new(on(column), on(row), 1.0)))
}

/// The height at a place of a level, before any rounding, and whether the picture has all that is needed for it.
fn truth(cutout: &Cutout, face: u8, level: u8, finest: u8, at: [u64; 2]) -> (f64, bool) {
    let [lon, lat] = place(face, level, at);
    if level == finest {
        let x = (lon - cutout.first[0]) * f64::from(cutout.per_degree[0]);
        let y = (cutout.first[1] - lat) * f64::from(cutout.per_degree[1]);
        let rows = cutout.heights.len() / cutout.columns;
        if x < 0.0 || y < 0.0 || x > (cutout.columns - 1) as f64 || y > (rows - 1) as f64 {
            return (around(lon), false);
        }
        let mut sum = 0.0;
        for (column, row) in [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| (x as usize + i, y as usize + j)) {
            let part = (1.0 - (x - column as f64).abs()) * (1.0 - (y - row as f64).abs());
            sum += if part > 0.0 { part * f64::from(cutout.heights[row * cutout.columns + column]) } else { 0.0 };
        }
        return (sum, true);
    }
    // The four cells that meet here have nine corners, and one of them is in all four.
    let (mut sum, mut all) = (0.0, true);
    for (i, j) in (0..9).map(|n| (n % 3, n / 3)) {
        let weight = f64::from([1, 2, 1][i as usize] * [1, 2, 1][j as usize]) / 16.0;
        let (height, is_there) = truth(cutout, face, level + 1, finest, [2 * at[0] + i - 1, 2 * at[1] + j - 1]);
        (sum, all) = (sum + weight * height, all && is_there);
    }
    (sum, all)
}

/// On every level each height is the average of the picture, to half a step, wherever the picture has it. Where it is not there is the
/// ground of whoever knows about the rest. What is between the two is between their heights.
#[test]
fn e2e_heights_of_a_part_are_those_of_its_picture() {
    let cutout = mountains();
    let (file, heights, levels) = made(&cutout, [4, 7], 1.0).unwrap();
    assert_eq!((heights.first_level(), heights.levels(), heights.notice()), (4, 8, Some(NOTICE)));
    let mut way = heights.way(&file);
    let (mut inside, mut outside, mut tiles) = (0, 0, 0);
    for level in 4..8 {
        let step = f64::from(1 << (7 - level));
        assert_eq!((heights.error(level).unwrap(), levels[usize::from(level) - 4].step), (step / 2.0, step));
        for tile in heights.tiles(level) {
            tiles += 1;
            let rows = way.to(tile).unwrap().rows();
            // (Every place on the coarse levels, and some of the others.)
            for n in (0..SIDE * SIDE).step_by(if level < 6 { 7 } else { 31 }) {
                let [x, y] = [n % SIDE, n / SIDE];
                let at = [u64::from(tile.x) * CELLS as u64 + x as u64, u64::from(tile.y) * CELLS as u64 + y as u64];
                let height = f64::from(rows[y][x]) / 64.0;
                // (Level 7 has cells of 0.7 km there, and the picture some of 0.9 km.)
                let (truth, is_there) = truth(&cutout, tile.face, level, 7, at);
                let beside = around(place(tile.face, level, at)[0]);
                if is_there {
                    inside += 1;
                    assert!((height - truth).abs() <= step / 2.0 + 1e-3, "{tile:?} {x} {y}: {height} m, and the picture has {truth} m");
                } else if (truth - beside).abs() < 1.0 {
                    outside += 1;
                    assert!((height - beside).abs() <= step / 2.0 + 1.0, "{tile:?} {x} {y}: {height} m, and around there are {beside} m");
                }
            }
        }
    }
    println!("{tiles} tiles; {inside} places in the picture, {outside} beside it");
    assert!(inside > 1000 && outside > 1000 && tiles > 12);
    // It has all that the picture is of, on every level, and little more.
    for [lon, lat] in [[86.2, 28.4], [87.7, 28.4], [86.2, 27.4], [87.7, 27.4], [87.0, 28.0]] {
        for level in 4..8 {
            let (tile, _) = Tile::seen(to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))), level);
            assert!(heights.bounds(tile).is_ok(), "{tile:?} is not there");
        }
    }
    assert_eq!(heights.tiles(4).count(), 1);
    assert!(heights.tiles(7).count() <= 4 * 4);
}

/// A tile of a coarse level reaches far beyond the picture, and from high up nothing finer is drawn in its place. So on every level the
/// ground is what it is, in the picture and around it: land is land, water is water, and nothing is off by more than a step of 16 m. (The
/// file about Mount Everest once had steps of 256 m on its first level, and a part of the plain of the Ganges was a sea.)
#[test]
fn e2e_on_every_level_of_a_part_land_is_land_and_water_is_water() {
    // A plain with a coast, from 50 m below the sea to 130 m above it, so gentle that an average is as high as the middle.
    let height = |[lon, lat]: [f64; 2]| 40.0 + 90.0 * (1.1 * (lon - 80.0)).sin() * (0.9 * (lat - 20.0)).cos();
    let (first, columns) = ([87.0, 26.5], 181);
    let at = |i: usize| [first[0] + (i % columns) as f64 / 3600.0, first[1] - (i / columns) as f64 / 3600.0];
    let heights = (0..columns * columns).map(|i| height(at(i)) as f32).collect();
    let cutout = Cutout { first, per_degree: [3600, 3600], columns, heights };
    let (file, levels) = heights_of_a_part(&cutout, &mut |s| Ok(height(degrees(s))), [4, 11], 2.0, NOTICE).unwrap();
    assert_eq!(levels.iter().map(|level| level.step).collect::<Vec<_>>(), [16.0, 16.0, 16.0, 16.0, 16.0, 8.0, 4.0, 2.0]);
    let heights = Heights::new(&file, file.len() as u64, LIMIT).unwrap();
    let mut way = heights.way(&file);
    for level in 4..12 {
        let step = levels[usize::from(level) - 4].step;
        let (mut land, mut water, mut worst) = (0, 0, 0f64);
        for tile in heights.tiles(level) {
            let rows = way.to(tile).unwrap().rows();
            for n in 0..SIDE * SIDE {
                let [x, y] = [n % SIDE, n / SIDE];
                let at = [u64::from(tile.x) * CELLS as u64 + x as u64, u64::from(tile.y) * CELLS as u64 + y as u64];
                let (own, truth) = (f64::from(rows[y][x]) / 64.0, height(place(tile.face, level, at)));
                // (Averages of a hill are a little lower than it is.)
                assert!(truth.abs() < 1.0 || (own > 0.0) == (truth > 0.0), "{tile:?} {x} {y}: {own} m, and it is at {truth} m");
                let most = if truth.abs() < step / 2.0 + 1.0 { step } else { step / 2.0 };
                assert!((own - truth).abs() < most + 1.0, "{tile:?} {x} {y}: {own} m, and it is at {truth} m");
                (land, water) = (land + u32::from(truth > 1.0), water + u32::from(truth < -1.0));
                worst = worst.max((own - truth).abs());
            }
        }
        println!("level {level}: {land} places on land, {water} in water, {worst:.2} m off at most");
        assert!(land > 1000 && (level > 5 || water > 500));
    }
}

/// Beside its picture a part has on every level what somebody else says of the ground there, at that very place, and no average of it:
/// else both files would have other mountains, and the wall between them would be as high as these differ.
#[test]
fn e2e_beside_its_picture_a_part_is_what_the_other_file_says() {
    // Rough on every level: peaks 11 km apart, from 200 m below the sea to 1,000 m.
    let around = |[lon, lat]: [f64; 2]| 400.0 + 600.0 * (60.0 * lon).sin() * (60.0 * lat).cos();
    let cutout = Cutout { first: [86.2, 28.4], per_degree: [120, 120], columns: 61, heights: vec![7000.0; 61 * 61] };
    let (file, levels) = heights_of_a_part(&cutout, &mut |s| Ok(around(degrees(s))), [4, 7], 2.0, NOTICE).unwrap();
    let heights = Heights::new(&file, file.len() as u64, LIMIT).unwrap();
    let mut way = heights.way(&file);
    let (mut land, mut water) = (0, 0);
    for level in 4..8 {
        let step = levels[usize::from(level) - 4].step;
        // Two cells of this level around the picture. They are widest from south to north, 6 km on level 4.
        let around_it = 2.0 * 0.09 / f64::from(1 << (level - 4));
        for tile in heights.tiles(level) {
            let rows = way.to(tile).unwrap().rows();
            for n in 0..SIDE * SIDE {
                let [x, y] = [n % SIDE, n / SIDE];
                let at = [u64::from(tile.x) * CELLS as u64 + x as u64, u64::from(tile.y) * CELLS as u64 + y as u64];
                let [lon, lat] = place(tile.face, level, at);
                if (86.2 - around_it..86.7 + around_it).contains(&lon) && (27.9 - around_it..28.4 + around_it).contains(&lat) {
                    continue;
                }
                let (own, truth) = (f64::from(rows[y][x]) / 64.0, around([lon, lat]));
                let most = if truth.abs() < step / 2.0 + 0.1 { step } else { step / 2.0 };
                assert!((own - truth).abs() < most + 0.1, "{tile:?} {x} {y}: {own} m, and beside the picture there are {truth} m");
                assert!(truth.abs() < 0.001 || (own > 0.0) == (truth > 0.0), "{tile:?} {x} {y}: {own} m, and {truth} m");
                (land, water) = (land + u32::from(truth > 0.0), water + u32::from(truth < 0.0));
            }
        }
    }
    assert!(land > 50_000 && water > 5000, "{land} places on land, and {water} in water");
}

/// The peak is in the bounds of all tiles that it is in, though their heights are averages. And no height of the picture is farther
/// from the surface of a tile than the tile says.
#[test]
fn e2e_a_part_knows_what_its_tiles_leave_out() {
    let cutout = mountains();
    let (file, heights, _) = made(&cutout, [4, 6], 4.0).unwrap();
    let mut way = heights.way(&file);
    let direction = |i: usize| {
        let [column, row] = [i % cutout.columns, i / cutout.columns];
        let [lon, lat] = [cutout.first[0] + column as f64 / 120.0, cutout.first[1] - row as f64 / 120.0];
        to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0)))
    };
    for level in 4..7 {
        for (i, metres) in cutout.heights.iter().enumerate() {
            let (tile, _) = Tile::seen(direction(i), level);
            let bounds = heights.bounds(tile).unwrap();
            assert!(
                (f64::from(bounds.lowest)..=f64::from(bounds.highest)).contains(&f64::from(*metres)),
                "{metres} m in {tile:?}: {bounds:?}"
            );
            // (And not much higher where the peak is.)
            assert!(*metres < 8848.0 || bounds.highest == 8849, "{bounds:?}");
        }
        // The heights at the places of the finest level that the picture is good for are what the ground is.
        let mut worst = vec![0.0; heights.tiles(level).count()];
        for (at, tile) in heights.tiles(level).enumerate() {
            let (grid, off) = (way.to(tile).unwrap(), heights.off(tile).unwrap());
            let finer = 1u64 << (7 - level);
            let mut seed = at as u64;
            for _ in 0..400 {
                let [x, y] = [random(&mut seed), random(&mut seed)].map(|at| (at * (CELLS as u64 * finer) as f64) as u64);
                let from = [u64::from(tile.x), u64::from(tile.y)].map(|at| at * CELLS as u64 * finer);
                let (truth, _) = truth(&cutout, tile.face, 7, 7, [from[0] + x, from[1] + y]);
                let [x, y] = [x, y].map(|at| at as f64 / (CELLS as u64 * finer) as f64);
                worst[at] = f64::max(worst[at], (grid.ground(x, y) - truth).abs());
            }
            assert!(worst[at] <= off + 0.01, "{tile:?} is {} m off, and says {off} m", worst[at]);
        }
        assert!(worst.iter().any(|worst| *worst > 100.0));
    }
}

/// Neighbours have the same heights on their border.
#[test]
fn e2e_there_are_no_cracks_in_a_part() {
    let (file, heights, _) = made(&mountains(), [4, 7], 1.0).unwrap();
    let mut way = heights.way(&file);
    let mut borders = 0;
    for tile in (4..8).flat_map(|level| heights.tiles(level)) {
        let own = way.to(tile).unwrap().rows().to_vec();
        if let Ok(right) = way.to(Tile { x: tile.x + 1, ..tile }) {
            borders += 1;
            assert!((0..=CELLS).all(|i| right.rows()[i][0] == own[i][CELLS]), "{tile:?} and the one to the right");
        }
        if let Ok(above) = way.to(Tile { y: tile.y + 1, ..tile }) {
            borders += 1;
            assert!(above.rows()[0] == own[CELLS], "{tile:?} and the one above it");
        }
    }
    assert!(borders > 10, "{borders}");
}

#[test]
fn e2e_a_part_that_cannot_be_made_is_refused() {
    let flat = |first: [f64; 2]| Cutout { first, per_degree: [60, 60], columns: 31, heights: vec![10.0; 31 * 31] };
    let refused = |cutout: &Cutout, levels, metres| made(cutout, levels, metres).map(|_| ()).unwrap_err();
    assert_eq!(made(&flat([80.0, 20.0]), [4, 5], 1.0).map(|_| ()), Ok(()));
    // 45 and 135 degrees east are where faces meet.
    assert!(refused(&flat([44.8, 20.0]), [4, 5], 1.0).contains("two faces"));
    assert_eq!(made(&flat([45.01, 20.0]), [4, 5], 1.0).map(|_| ()), Ok(()));
    let good = flat([80.0, 20.0]);
    assert!(refused(&good, [4, 7], 1.0).contains("none beyond 6"));
    assert!(refused(&good, [5, 4], 1.0).contains("levels 5 to 4"));
    assert!(refused(&good, [4, 5], 0.001).contains("steps of 0.001 m"));
    assert!(refused(&good, [4, 5], 16.5).contains("steps of 16.5 m, and 16 m are the longest"));
    let mut high = flat([80.0, 20.0]);
    high.heights[100] = 9001.0;
    assert!(refused(&high, [4, 5], 1.0).contains("a height of 9001 m"));
    // The sign for a place that a picture knows nothing of, if the picture does not say that it is one. The Dead Sea is no such place.
    for nothing in [-9999.0, -32767.0, -501.0] {
        high.heights[100] = nothing;
        assert!(refused(&high, [4, 5], 1.0).contains(&format!("a height of {nothing} m")), "{nothing}");
    }
    high.heights[100] = -430.0;
    assert_eq!(made(&high, [4, 5], 1.0).map(|_| ()), Ok(()));
    for (columns, heights) in [(31, 31 * 31 - 1), (1, 40), (40, 40), (0, 0)] {
        let cutout = Cutout { columns, heights: vec![0.0; heights], ..flat([80.0, 20.0]) };
        assert!(refused(&cutout, [4, 5], 1.0).contains("without cells"), "{columns} {heights}");
    }
    for notice in ["", "two\nlines", " ", "\u{202e}ti si esohw", &"long".repeat(251)] {
        let made = heights_of_a_part(&good, &mut |_| Ok(0.0), [4, 5], 1.0, notice);
        assert!(made.unwrap_err().contains("where the heights come from"), "{notice}");
    }
    // Whoever knows what is around it may not know it.
    let made = heights_of_a_part(&good, &mut |_| Err("nobody knows".into()), [4, 5], 1.0, NOTICE);
    assert_eq!(made.unwrap_err(), "nobody knows");
}
