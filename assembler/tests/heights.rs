//! Heights of the ground from a picture of the Earth to the tiles that the engine asks for: a TIFF
//! file that is written here, the gate, the assembler, its file, the gate again. What should come
//! out is worked out here in f64, by latitude and longitude and from the picture alone.
#![forbid(unsafe_code)]

use atlas_assembler::{Level, Picture, heights};
use atlas_gate::{Heights, tiff};
use atlas_geo::cube::{ABOVE, BELOW, FACES, LEFT, RIGHT, Tile, from_face, to_face, to_unit};
use atlas_geo::heights::{Bounds, CELLS, SIDE};
use atlas_geo::mosaic::STEPS;
use atlas_geo::{Geodetic, geodetic_to_ecef};
use atlas_math::DVec3;
use atlas_measure::{CountingAlloc, HeldScope};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (self.next() >> 11) as f64 / (1u64 << 53) as f64 * (high - low)
    }
}

/// Heights of the whole Earth, so many to a degree: rows from the north pole, each from 180 degrees
/// west.
struct Earth {
    per: usize,
    cells: Vec<f32>,
}

impl Earth {
    /// By the latitude and the longitude of the centre of each cell, in degrees.
    fn new(per: usize, mut height: impl FnMut(f64, f64) -> f64) -> Self {
        let centre = |i: usize| (i as f64 + 0.5) / per as f64;
        let cells = (0..180 * per).flat_map(|row| (0..360 * per).map(move |column| (90.0 - centre(row), centre(column) - 180.0)));
        Self { per, cells: cells.map(|(lat, lon)| height(lat, lon) as f32).collect() }
    }

    fn cell(&self, column: usize, row: usize) -> f64 {
        f64::from(self.cells[row * 360 * self.per + column])
    }

    /// The height at a place: between the centres of the four cells around it, where the first one of
    /// a row comes after the last. Between the last row and a pole there is the mean of that row at
    /// the pole.
    fn height(&self, lat: f64, lon: f64) -> f64 {
        let columns = 360 * self.per;
        let x = (lon + 180.0) * self.per as f64 + columns as f64 - 0.5;
        let along = |row: usize| {
            let part = x - x.floor();
            let at = |column: usize| self.cell(column % columns, row);
            at(x as usize) + (at(x as usize + 1) - at(x as usize)) * part
        };
        let mean = |row: usize| (0..columns).map(|column| self.cell(column, row)).sum::<f64>() / columns as f64;
        let last = 180 * self.per - 1;
        let down = (90.0 - lat) * self.per as f64;
        if down < 0.5 {
            let pole = mean(0);
            return pole + (along(0) - pole) * 2.0 * down;
        }
        if down > last as f64 + 0.5 {
            let pole = mean(last);
            return pole + (along(last) - pole) * 2.0 * (last as f64 + 1.0 - down);
        }
        let row = (down - 0.5) as usize;
        let part = down - 0.5 - row as f64;
        along(row) + if part > 0.0 { (along(row + 1) - along(row)) * part } else { 0.0 }
    }

    /// The file, as NOAA writes ETOPO 2022 (TIFF 6.0 with its technical note 3, GeoTIFF 1.1).
    fn tiff(&self, side: usize) -> Vec<u8> {
        let (columns, rows) = (360 * self.per, 180 * self.per);
        let words = |numbers: &[u16]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let longs = |numbers: &[usize]| numbers.iter().flat_map(|n| (*n as u32).to_le_bytes()).collect::<Vec<u8>>();
        let floats = |numbers: &[f64]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let mut tiles = Vec::new();
        for top in (0..rows).step_by(side) {
            for left in (0..columns).step_by(side) {
                let mut bytes = Vec::new();
                for row in top..top + side {
                    // The highest bytes of a row, then the next ones, and of all that how much each is
                    // more than the one before. Beyond the picture is what no reader may take.
                    let there = |column: usize| if row < rows && column < columns { self.cells[row * columns + column] } else { f32::NAN };
                    let of_row: Vec<[u8; 4]> = (left..left + side).map(|column| there(column).to_be_bytes()).collect();
                    let planes = (0..4).flat_map(|i| of_row.iter().map(move |bytes| bytes[i]));
                    bytes.extend(planes.scan(0u8, |last, byte| Some(byte.wrapping_sub(std::mem::replace(last, byte)))));
                }
                // A zlib stream that says everything as it is.
                let mut tile = vec![0x78, 0x01];
                let parts = bytes.chunks(65_535);
                let last = parts.len() - 1;
                for (i, part) in parts.enumerate() {
                    tile.push(u8::from(i == last));
                    tile.extend(words(&[part.len() as u16, !(part.len() as u16)]));
                    tile.extend(part);
                }
                let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), byte| {
                    let a = (a + u32::from(*byte)) % 65_521;
                    (a, (b + a) % 65_521)
                });
                tile.extend((b << 16 | a).to_be_bytes());
                tiles.push(tile);
            }
        }
        let scale = 1.0 / self.per as f64;
        let sizes: Vec<usize> = tiles.iter().map(Vec::len).collect();
        let mut tags: Vec<(u16, u16, u32, Vec<u8>)> =
            [(256, columns), (257, rows), (258, 32), (259, 8), (277, 1), (284, 1), (317, 3), (322, side), (323, side)]
                .map(|(tag, number)| (tag, 3, 1, words(&[number as u16])))
                .to_vec();
        tags.push((324, 4, tiles.len() as u32, vec![0; 4 * tiles.len()]));
        tags.push((325, 4, tiles.len() as u32, longs(&sizes)));
        tags.push((339, 3, 1, words(&[3])));
        tags.push((33_550, 12, 3, floats(&[scale, scale, 1.0])));
        tags.push((33_922, 12, 6, floats(&[0.0, 0.0, 0.0, -180.0, 90.0, 0.0])));
        let keys = [1, 1, 1, 4, 1024, 0, 1, 2, 1025, 0, 1, 1, 2048, 0, 1, 4326, 4096, 0, 1, 3855];
        tags.push((34_735, 3, keys.len() as u32, words(&keys)));
        // What does not fit into a tag stands behind all of them, then come the tiles.
        let end = 8 + 2 + 12 * tags.len() + 4;
        let first = end + tags.iter().map(|tag| tag.3.len()).filter(|long| *long > 4).sum::<usize>();
        tags[9].3 = longs(&sizes.iter().scan(first, |at, size| Some(std::mem::replace(at, *at + size))).collect::<Vec<usize>>());
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        out.extend((tags.len() as u16).to_le_bytes());
        let mut behind: Vec<u8> = Vec::new();
        for (tag, kind, count, bytes) in &tags {
            out.extend(words(&[*tag, *kind]));
            out.extend(count.to_le_bytes());
            if bytes.len() > 4 {
                out.extend(longs(&[end + behind.len()]));
                behind.extend(bytes);
            } else {
                out.extend(bytes);
                out.resize(out.len() + 4 - bytes.len(), 0);
            }
        }
        out.extend([0; 4]);
        out.extend(behind);
        tiles.iter().for_each(|tile| out.extend(tile));
        out
    }
}

/// What the gate and the assembler make of a file: heights that are read out of another one.
struct Made {
    file: Vec<u8>,
    heights: Heights,
    levels: Vec<Level>,
}

fn made(tiff: &[u8], kept: usize, levels: u8, metres: f64) -> Result<Made, String> {
    let picture = tiff::Picture::new(tiff, tiff.len() as u64, 1 << 20).map_err(|refused| refused.to_string())?;
    let mut room = tiff::Room::default();
    let mut part = |i: usize| {
        let range = picture.range(i);
        let cells = picture.read(i, &tiff[range.start as usize..range.end as usize], &mut room);
        cells.map(|cells| cells.heights.to_vec()).map_err(|refused| refused.to_string())
    };
    let per_degree = picture.whole_earth().ok_or("not of the whole Earth")?;
    let (file, levels) = heights(Picture { per_degree, side: picture.side, kept, part: &mut part }, levels, metres)?;
    let heights = Heights::new(&file, file.len() as u64, 4 << 20).map_err(|refused| refused.to_string())?;
    Ok(Made { file, heights, levels })
}

/// All tiles of a level.
fn tiles(level: u8) -> impl Iterator<Item = Tile> {
    (0..FACES).flat_map(move |face| (0..1 << (2 * level)).map(move |i| Tile { level, face, x: i & ((1 << level) - 1), y: i >> level }))
}

/// Latitude and longitude in degrees of a direction from the centre, where the ellipsoid is a sphere.
fn degrees(s: DVec3) -> (f64, f64) {
    // What the sine of the reduced latitude is, by WGS84's flattening.
    let reduced = (s.z / s.length()).asin();
    let lat = (reduced.tan() / (1.0 - 1.0 / 298.257_223_563)).atan();
    (lat.to_degrees(), s.y.atan2(s.x).to_degrees())
}

/// The heights of a picture on the grids of the six faces, before any rounding.
struct Reference {
    /// Of the finest level.
    faces: Vec<Vec<f64>>,
    cells: usize,
}

impl Reference {
    fn new(earth: &Earth, finest: u8) -> Self {
        let cells = CELLS << finest;
        let at = |i: usize| 2.0 * i as f64 / cells as f64 - 1.0;
        let height = |face: u8, i: usize| {
            let (lat, lon) = degrees(from_face(face, DVec3::new(at(i % (cells + 1)), at(i / (cells + 1)), 1.0)));
            earth.height(lat, lon)
        };
        Self { faces: (0..FACES).map(|face| (0..(cells + 1) * (cells + 1)).map(|i| height(face, i)).collect()).collect(), cells }
    }

    /// The average at a place of a level that has so many cells along a face. Around it are four
    /// squares, or three where three faces meet, and each counts the same. In each the heights of the
    /// finest level count by how near they are, both ways, and those on its sides are in two squares.
    fn average(&self, face: u8, [column, row]: [usize; 2], cells: usize) -> f64 {
        let side = (self.cells / cells) as i64;
        let weight = |i: i64| if i == 0 { 0.5 * side as f64 } else { (side - i) as f64 };
        let whole: f64 = (0..side).map(weight).sum();
        let s = from_face(face, DVec3::new(2.0 * column as f64 / cells as f64 - 1.0, 2.0 * row as f64 / cells as f64 - 1.0, 1.0));
        let mut squares = Vec::new();
        for face in 0..FACES {
            // Whether it is on this face, and where.
            let q = to_face(face, s);
            let at = [q.x / q.z, q.y / q.z].map(|at| ((at + 1.0) * 0.5 * self.cells as f64).round() as i64);
            let last = self.cells as i64;
            if q.z <= 0.0 || at.iter().any(|at| !(0..=last).contains(at)) {
                continue;
            }
            for [x, y] in [[1, 1], [-1, 1], [1, -1], [-1, -1]] {
                if (0..=last).contains(&(at[0] + x)) && (0..=last).contains(&(at[1] + y)) {
                    let height = |i: i64, j: i64| self.faces[usize::from(face)][((at[1] + y * j) * (last + 1) + at[0] + x * i) as usize];
                    let of_row = |j: i64| (0..side).map(|i| weight(i) * height(i, j)).sum::<f64>();
                    squares.push((0..side).map(|j| weight(j) * of_row(j)).sum::<f64>() / (whole * whole));
                }
            }
        }
        assert!(squares.len() == 4 || squares.len() == 3 && [column, row].iter().all(|at| at % cells == 0));
        squares.iter().sum::<f64>() / squares.len() as f64
    }
}

/// Ground that is another one in every cell: there is nothing worse to read, to average or to pack.
fn noise(per: usize, seed: u64) -> Earth {
    let mut r = Random(seed);
    Earth::new(per, |_, _| r.between(-11_000.0, 8_800.0))
}

/// Cells to a degree of a picture, along a side of its parts, the finest level that it is good for,
/// levels, and metres in a step of the last one.
const PICTURES: [(usize, usize, u8, u8, f64); 6] =
    [(1, 64, 0, 1, 2.0), (2, 256, 1, 2, 1.5), (4, 160, 2, 3, 3.0), (4, 256, 2, 1, 1.0), (3, 112, 2, 2, 10.0), (5, 240, 3, 4, 8.0)];

#[test]
fn e2e_heights_are_the_averages_of_the_ground_on_every_level() {
    for (n, (per, side, finest, levels, metres)) in PICTURES.into_iter().enumerate() {
        let earth = noise(per, n as u64);
        let made = made(&earth.tiff(side), 1 << 20, levels, metres).unwrap();
        assert_eq!((made.heights.levels(), made.levels.len()), (levels, usize::from(levels)));
        let reference = Reference::new(&earth, finest);
        let mut way = made.heights.way(&made.file);
        for level in 0..levels {
            // Twice as long on every level before the last.
            let step = metres * f64::from(1 << (levels - 1 - level));
            assert_eq!(made.heights.error(level), Ok(0.5 * step));
            let (mut off, mut extent, mut shores) = (0f64, [f64::MAX, f64::MIN], 0);
            for tile in tiles(level) {
                let grid = way.to(tile).unwrap();
                for (y, row) in grid.rows().iter().enumerate() {
                    for (x, height) in row.iter().enumerate() {
                        let height = f64::from(*height) / 64.0;
                        let at = [tile.x as usize * CELLS + x, tile.y as usize * CELLS + y];
                        extent = [extent[0].min(height), extent[1].max(height)];
                        let average = reference.average(tile.face, at, CELLS << level);
                        if average.abs() > 0.5 * step + 0.001 {
                            off = off.max((height - average).abs());
                            continue;
                        }
                        // Here the nearest step can be on the other side of 0. Land stays land, and water stays water.
                        assert!((height - average).abs() < step + 0.001, "level {level}: {height} m instead of {average} m");
                        assert!((height > 0.0) == (average > 0.0) || average.abs() < 0.001, "level {level}: {height} m, not {average} m");
                        shores += 1;
                    }
                }
            }
            assert!(shores > 0, "nothing is close to 0 on level {level}");
            // A millimetre for the rounding to whole numbers in between.
            assert!(off <= 0.5 * step + 0.001 && off > 0.499 * step, "{per} to a degree, level {level}: {off} m, a step is {step} m");
            let of_level = made.levels[usize::from(level)];
            assert_eq!((of_level.step, of_level.tiles), (step, 6 << (2 * level)));
            assert_eq!([of_level.lowest, of_level.highest], extent);
        }
        let beginning = Heights::beginning(&made.file, 4 << 20).unwrap();
        assert_eq!(made.levels.iter().map(|level| level.bytes).sum::<usize>(), made.file.len() - beginning);
    }
}

/// However often heights are averaged, the ground neither rises nor sinks: over the whole Earth the
/// cells of every level have the same mean height, if each has that of its corners.
#[test]
fn e2e_every_level_is_as_high_as_the_ground() {
    let mut r = Random(13);
    let earth = Earth::new(4, |_, _| r.between(-100.0, 100.0));
    let made = made(&earth.tiff(256), 1 << 22, 3, 1.0 / 64.0).unwrap();
    let mut way = made.heights.way(&made.file);
    let means = [0, 1, 2].map(|level| {
        let mut sum = 0i64;
        for tile in tiles(level) {
            let rows = way.to(tile).unwrap().rows();
            let corners = |(below, above): (&[i32; SIDE], &[i32; SIDE])| -> i64 {
                (0..CELLS).map(|x| i64::from(below[x] + below[x + 1] + above[x] + above[x + 1])).sum()
            };
            sum += rows.iter().zip(&rows[1..]).map(corners).sum::<i64>();
        }
        sum as f64 / (4 * CELLS * CELLS * (6 << (2 * level))) as f64 / 64.0
    });
    // Heights are rounded to steps of 6, 3 and 1.5 cm. Of 100,000, 400,000 and 1,600,000 of them that is
    // hardly anything on average.
    let off = [means[0] - means[1], means[1] - means[2]];
    assert!(off[0].abs() < 2e-4 && off[1].abs() < 5e-5, "{off:?}");
}

/// A side of a tile, as the tile counts along it.
fn side(rows: &[[i32; SIDE]], side: u8) -> Vec<i32> {
    match side {
        RIGHT => rows.iter().map(|row| row[CELLS]).collect(),
        LEFT => rows.iter().map(|row| row[0]).collect(),
        ABOVE => rows[CELLS].to_vec(),
        _ => rows[0].to_vec(),
    }
}

/// Also where two faces of the cube meet, and where three do.
#[test]
fn e2e_there_are_no_cracks_between_tiles() {
    let earth = noise(4, 7);
    let made = made(&earth.tiff(256), 1 << 22, 3, 5.0).unwrap();
    let mut way = made.heights.way(&made.file);
    for level in 0..3 {
        for tile in tiles(level) {
            let own = way.to(tile).unwrap().clone();
            for i in [RIGHT, LEFT, ABOVE, BELOW] {
                let (other, back) = tile.beside(i);
                let there = way.to(other).unwrap();
                assert_eq!(side(own.rows(), i), side(there.rows(), back), "{tile:?} and {other:?}");
            }
        }
    }
}

/// Of a smooth ground everything is known everywhere, without any picture: where it is, and how
/// high.
#[test]
fn e2e_a_place_has_the_height_that_the_ground_has_there() {
    // By the direction in which up is.
    let ground = |lat: f64, lon: f64| {
        let ((up, out), (east, x)) = (lat.to_radians().sin_cos(), lon.to_radians().sin_cos());
        let [x, y, z] = [out * x, out * east, up];
        1500.0 * x * y + 1200.0 * z * x - 800.0 * y + 2000.0 * z * z + 300.0 * z - 1000.0
    };
    let earth = Earth::new(4, ground);
    let made = made(&earth.tiff(256), 1 << 22, 3, 0.125).unwrap();
    let mut way = made.heights.way(&made.file);
    // It bends by less than 10,200 metres per square radian any way. Between cells of a picture, a
    // quarter of a degree, that is 5 cm at most that a straight line misses, both ways together, and as
    // much again between the places of a tile. Then half a step.
    let bent = 10_200.0 / 8.0 * 2.0 * 2.0 * 0.25f64.to_radians().powi(2);
    let limit = bent + 0.0625 + 0.001;
    assert!(limit < 0.17, "{limit}");
    let mut r = Random(11);
    let mut most = 0f64;
    let mut judge = |lat: f64, lon: f64| {
        let s = to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0)));
        let (tile, [x, y]) = Tile::seen(s, 2);
        let height = way.to(tile).unwrap().height(x, y);
        let off = (height - ground(lat, lon)).abs();
        assert!(off < limit, "{height} m at {lat}, {lon} instead of {} m", ground(lat, lon));
        most = most.max(off);
    };
    for _ in 0..3000 {
        judge(r.between(-1.0, 1.0).asin().to_degrees(), r.between(-180.0, 180.0));
    }
    // The poles, around them, and where the map ends.
    for i in 0..100 {
        let lon = r.between(-180.0, 180.0);
        let near = 0.4 * f64::from(i) / 100.0;
        for (lat, lon) in [(90.0 - near, lon), (near - 90.0, lon), (0.5 * lon, 180.0 - near), (0.5 * lon, near - 180.0)] {
            judge(lat, lon);
        }
    }
    assert!(most > 0.06, "{most}");
}

/// What is in a tile, on its own grid, on the finer ones, and in the picture that all were made of.
#[test]
fn e2e_the_bounds_of_a_tile_hold_all_that_is_in_it() {
    // First ground that is flat but for a peak or a hole here and there, one cell wide. Steps of it are
    // so long that the grids are up to 64 m off. Then noise. The last two have one peak only: beside an
    // edge of the cube, where some of it is on the finest grid of the other face too, and just above a
    // border inside of a face, which belongs to the tile below as well.
    let mut r = Random(5);
    let mut flat = Earth::new(4, |_, _| 100.3);
    for _ in 0..200 {
        let at = (r.next() % flat.cells.len() as u64) as usize;
        flat.cells[at] = r.between(-9000.0, 8000.0) as f32;
    }
    let peak = |at: [f64; 2]| Earth::new(4, move |lat, lon| if [lat, lon] == at { 8000.0 } else { 0.0 });
    let (beside, above) = (peak([10.125, 45.125]), peak([0.125, 10.125]));
    for (earth, levels, metres) in
        [(&flat, 3, 100.0), (&flat, 1, 1.0), (&flat, 2, 64.0), (&noise(4, 5), 3, 5.0), (&beside, 1, 1.0), (&above, 2, 1.0)]
    {
        let made = made(&earth.tiff(256), 1 << 22, levels, metres).unwrap();
        let mut way = made.heights.way(&made.file);
        // No step is longer than 256 m, however many levels follow.
        let step = (metres * f64::from(1 << (levels - 1))).min(256.0);
        assert_eq!((made.heights.error(0), made.levels[0].step), (Ok(0.5 * step), step));
        let reference = Reference::new(earth, 2);
        // Of every tile on every level: first what is in the picture.
        let mut extents = vec![vec![[f64::MAX, f64::MIN]; 6 << 4]; 3];
        let place =
            |tile: Tile| (usize::from(tile.level), usize::from(tile.face) << (2 * tile.level) | (tile.y << tile.level | tile.x) as usize);
        let mut widen = |mut tile: Tile, height: f64| {
            loop {
                let (level, at) = place(tile);
                let extent = &mut extents[level][at];
                *extent = [extent[0].min(height), extent[1].max(height)];
                match tile.within() {
                    Some((coarser, _)) => tile = coarser,
                    None => return,
                }
            }
        };
        for (i, height) in earth.cells.iter().enumerate() {
            let centre = |i: usize| (i as f64 + 0.5) / 4.0;
            let place = Geodetic::from_degrees(90.0 - centre(i / 1440), centre(i % 1440) - 180.0, 0.0);
            widen(Tile::seen(to_unit(geodetic_to_ecef(place)), 2).0, f64::from(*height));
        }
        for tile in tiles(2) {
            for i in 0..SIDE * SIDE {
                let (column, row) = (tile.x as usize * CELLS + i % SIDE, tile.y as usize * CELLS + i / SIDE);
                widen(tile, reference.faces[usize::from(tile.face)][row * (reference.cells + 1) + column]);
            }
        }
        for tile in (0..levels).flat_map(tiles) {
            for height in way.to(tile).unwrap().rows().iter().flatten() {
                widen(tile, f64::from(*height) / 64.0);
            }
        }
        for tile in (0..levels).flat_map(tiles) {
            let (level, at) = place(tile);
            let [low, high] = extents[level][at];
            let Bounds { lowest, highest } = made.heights.bounds(tile).unwrap();
            // To the next whole metre, and no farther. (A millimetre for the rounding in between.)
            assert!((-0.001..1.001).contains(&(low - f64::from(lowest))), "{tile:?}: {lowest} m, {low} m");
            assert!((-0.001..1.001).contains(&(f64::from(highest) - high)), "{tile:?}: {highest} m, {high} m");
        }
    }
}

/// Whoever draws a tile wants to know how much is wrong with it, however its cells are cut into
/// triangles.
#[test]
fn e2e_a_tile_says_how_far_the_ground_is_from_it() {
    // With all levels that a picture is good for, without the last one, and with the first of four.
    for (per, side, finest, levels, metres) in [(4, 256, 2, 3, 5.0), (4, 256, 2, 2, 1.0), (5, 240, 3, 1, 20.0)] {
        let earth = noise(per, 20 + u64::from(levels));
        let made = made(&earth.tiff(side), 1 << 22, levels, metres).unwrap();
        let reference = Reference::new(&earth, finest);
        let mut way = made.heights.way(&made.file);
        for level in 0..levels {
            // Places of the finest level along a side of a cell, and along a side of a tile.
            let (side, mut farthest) = (1usize << (finest - level), 0f64);
            for tile in tiles(level) {
                let (grid, said) = (way.to(tile).unwrap(), made.heights.off(tile).unwrap());
                let mut off = 0f64;
                for i in 0..(CELLS * side + 1).pow(2) {
                    let at = [i % (CELLS * side + 1), i / (CELLS * side + 1)];
                    let [column, row] = [at[0] + tile.x as usize * CELLS * side, at[1] + tile.y as usize * CELLS * side];
                    let ground = reference.faces[usize::from(tile.face)][row * (reference.cells + 1) + column];
                    let [x, y] = at.map(|at| (at / side).min(CELLS - 1));
                    let [right, up] = [at[0] - x * side, at[1] - y * side].map(|at| at as f64 / side as f64);
                    let corner = |i: usize, j: usize| f64::from(grid.rows()[y + j][x + i]) / 64.0;
                    let [a, b, c, d] = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
                    // Cut from the lower left corner to the upper right one, and between the others.
                    let one = if right > up { a + (b - a) * right + (d - b) * up } else { a + (d - c) * right + (c - a) * up };
                    let lower = a + (b - a) * right + (c - a) * up;
                    let other = if right + up < 1.0 { lower } else { d + (c - d) * (1.0 - right) + (b - d) * (1.0 - up) };
                    off = off.max((ground - one).abs()).max((ground - other).abs());
                    let height = grid.height(at[0] as f64 / (CELLS * side) as f64, at[1] as f64 / (CELLS * side) as f64);
                    assert!((ground - height).abs() < said + 0.001, "{tile:?}: {height} m, {ground} m");
                }
                // To the next half of a metre, and no farther. (A millimetre for the rounding in between.)
                assert!((-0.001..0.501).contains(&(said - off)), "{tile:?}: {said} m, {off} m");
                farthest = farthest.max(said);
            }
            assert_eq!(made.levels[usize::from(level)].off, farthest);
        }
    }
}

/// What ships, against what others say about the whole Earth and about places that are as high for
/// many kilometres around.
#[test]
fn e2e_the_ground_that_ships_is_that_of_the_earth() {
    let file = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/ground.heights")).unwrap();
    assert!(file.len() < 3_000_000, "{} bytes", file.len());
    let heights = Heights::new(&file, file.len() as u64, 4 << 20).unwrap();
    let mut way = heights.way(&file);
    assert_eq!(heights.levels(), 4);
    for level in 0..4 {
        assert_eq!(heights.error(level), Ok([80.0, 40.0, 20.0, 10.0][usize::from(level)]));
        let sides: Vec<[Vec<i32>; 4]> = tiles(level)
            .map(|tile| {
                let bounds = heights.bounds(tile).unwrap();
                let grid = way.to(tile).unwrap();
                let [low, high] = grid.extent();
                assert!(low >= 64 * i32::from(bounds.lowest) && high <= 64 * i32::from(bounds.highest));
                [RIGHT, LEFT, ABOVE, BELOW].map(|i| side(grid.rows(), i))
            })
            .collect();
        let place = |tile: Tile| usize::from(tile.face) << (2 * level) | (tile.y << level | tile.x) as usize;
        for tile in tiles(level) {
            for i in [RIGHT, LEFT, ABOVE, BELOW] {
                let (other, back) = tile.beside(i);
                assert_eq!(sides[place(tile)][usize::from(i)], sides[place(other)][usize::from(back)], "{tile:?} and {other:?}");
            }
        }
    }

    // Of land and of sea: square metres, and cubic metres above sea level.
    let (mut land, mut sea) = ([0.0; 2], [0.0; 2]);
    for tile in tiles(3) {
        let rows = way.to(tile).unwrap().rows();
        let place = |x: usize, y: usize| {
            let s = tile.at(x as f64 / CELLS as f64, y as f64 / CELLS as f64);
            s.mul_elem(DVec3::new(6_378_137.0, 6_378_137.0, 6_356_752.314_245))
        };
        for y in 0..CELLS {
            for x in 0..CELLS {
                let across = place(x + 1, y + 1) - place(x, y);
                let area = 0.5 * across.cross(place(x, y + 1) - place(x + 1, y)).length();
                let height = f64::from(rows[y][x] + rows[y][x + 1] + rows[y + 1][x] + rows[y + 1][x + 1]) / 256.0;
                let sum = if height > 0.0 { &mut land } else { &mut sea };
                *sum = [sum[0] + area, sum[1] + area * height];
            }
        }
    }
    let near = |value: f64, published: f64, off: f64| (value - published).abs() < off;
    let share = land[0] / (land[0] + sea[0]);
    // Eakins and Sharman, 2012 (as cited in arXiv:1810.08658): 29.05 % are land, 797 m high.
    assert!(near(share, 0.2905, 0.002) && near(land[1] / land[0], 797.0, 10.0), "{share}, {} m", land[1] / land[0]);
    // https://oceanservice.noaa.gov/facts/oceandepth.html: 3,682 m.
    assert!(near(-sea[1] / sea[0], 3682.0, 20.0), "{} m", -sea[1] / sea[0]);

    // The middle of ice sheets, the largest salt flat and a large lake. (Peaks are not in cells of 12
    // km.) A height may be 10 m off, and those that it is made of were off by 7 m when NOAA compared
    // them with a satellite's.
    for (place, lat, lon, published) in [
        ("the South Pole", -90.0, 0.0, 2835.0),
        ("Vostok", -78.4642, 106.8375, 3488.0),
        ("Summit in Greenland", 72.5796, -38.4592, 3216.0),
        ("the Salar de Uyuni", -20.1338, -67.4891, 3656.0),
        ("Lake Victoria", -1.0, 33.0, 1135.0),
    ] {
        let (tile, [x, y]) = Tile::seen(to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))), 3);
        let height = way.to(tile).unwrap().height(x, y);
        assert!(near(height, published, 17.0), "{place}: {height} m instead of {published} m");
    }
}

/// Towns in deltas and on low coasts, some metres above the sea: with steps of 20 m such land is water if nobody takes care.
#[test]
fn e2e_low_land_that_ships_is_land() {
    let file = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/ground.heights")).unwrap();
    let heights = Heights::new(&file, file.len() as u64, 4 << 20).unwrap();
    let mut way = heights.way(&file);
    for (place, lat, lon) in [
        ("Dhaka", 23.8, 90.4),
        ("Khulna", 22.8, 89.5),
        ("Ho Chi Minh City", 10.6, 106.6),
        ("Shanghai", 31.2, 121.5),
        ("Tanta in the delta of the Nile", 30.8, 31.0),
        ("the plain behind Venice", 45.6, 12.4),
    ] {
        let (tile, [x, y]) = Tile::seen(to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))), 3);
        let height = way.to(tile).unwrap().height(x, y);
        assert!((0.0..30.0).contains(&height), "{place}: {height} m");
    }
}

/// What ships is made of NOAA's picture, which is not here, so this is all that is known of it here: it
/// is what the document says that it is.
#[test]
fn e2e_the_ground_that_ships_is_the_one_in_the_document() {
    let read = |name: &str| std::fs::read(format!("{}/../{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    // The first example of the standard, and one that needs a second block for its length.
    assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let two = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    assert_eq!(sha256(two), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    let file = read("assets/ground.heights");
    let document = String::from_utf8(read("docs/parts/heights.md")).unwrap();
    for number in [sha256(&file), format!("{},{:03},{:03} bytes", file.len() / 1_000_000, file.len() / 1000 % 1000, file.len() % 1000)] {
        assert!(document.contains(&number), "{number}");
    }
}

/// FIPS 180-4.
fn sha256(data: &[u8]) -> String {
    // The first 32 binary digits behind the point of roots of the first primes.
    let digits = |root: f64| (root.fract() * f64::from(2u32.pow(16)).powi(2)) as u32;
    let primes: Vec<f64> = (2u32..312).filter(|n| (2..*n).all(|by| n % by != 0)).map(f64::from).collect();
    let mut sums: [u32; 8] = std::array::from_fn(|i| digits(primes[i].sqrt()));
    let mut message = data.to_vec();
    message.push(0x80);
    message.resize((message.len() + 8).next_multiple_of(64) - 8, 0);
    message.extend((8 * data.len() as u64).to_be_bytes());
    for block in message.chunks(64) {
        let mut words: Vec<u32> = block.chunks(4).map(|word| word.iter().fold(0, |word, byte| word << 8 | u32::from(*byte))).collect();
        let turned = |x: u32, by: [u32; 3]| x.rotate_right(by[0]) ^ x.rotate_right(by[1]) ^ x.rotate_right(by[2]);
        for i in 16..64 {
            let one = words[i - 15].rotate_right(7) ^ words[i - 15].rotate_right(18) ^ words[i - 15] >> 3;
            let two = words[i - 2].rotate_right(17) ^ words[i - 2].rotate_right(19) ^ words[i - 2] >> 10;
            words.push(words[i - 16].wrapping_add(one).wrapping_add(words[i - 7]).wrapping_add(two));
        }
        let mut now = sums;
        for (word, prime) in words.iter().zip(&primes) {
            let [a, b, c, d, e, f, g, last] = now;
            let one = [last, turned(e, [6, 11, 25]), e & f ^ !e & g, digits(prime.cbrt()), *word].into_iter().fold(0, u32::wrapping_add);
            let two = turned(a, [2, 13, 22]).wrapping_add(a & b ^ a & c ^ b & c);
            now = [one.wrapping_add(two), a, b, c, d.wrapping_add(one), e, f, g];
        }
        sums = std::array::from_fn(|i| sums[i].wrapping_add(now[i]));
    }
    sums.iter().map(|sum| format!("{sum:08x}")).collect()
}

/// The land that ships comes from Natural Earth, who know nothing of NOAA's heights. On a coast the ground
/// is as high whichever way the sea is, if both are at the same place. If the heights were too far east,
/// coasts with the sea in the east would be on land, and those with the sea in the west in the water.
#[test]
fn e2e_the_ground_that_ships_is_where_the_coasts_are() {
    let read = |name: &str| std::fs::read(format!("{}/../assets/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let (file, land) = (read("ground.heights"), atlas_gate::mosaic(&read("land.mosaic"), 64 << 20).unwrap());
    let heights = Heights::new(&file, file.len() as u64, 4 << 20).unwrap();
    // Every piece of a coast that is 13 km long on average, but for the floating ice in the south: its
    // middle, how long it is, and which way it is to the sea, which is on the right.
    let mut coasts = Vec::new();
    for (i, piece) in land.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == 2) {
        for two in land.chains(i).flat_map(|chain| chain.windows(2)) {
            let on_border = |axis: usize| two[0][axis] == two[1][axis] && [0, STEPS].contains(&two[0][axis]);
            let [a, b] = [0, 1].map(|i| piece.tile.at(f64::from(two[i][0]) / f64::from(STEPS), f64::from(two[i][1]) / f64::from(STEPS)));
            let middle = (a + b).normalize();
            if !on_border(0) && !on_border(1) && middle.z > -(60f64.to_radians().sin()) {
                coasts.push((middle, (b - a).length(), (b - a).cross(middle).normalize()));
            }
        }
    }
    // How many kilometres the ground is east and north of where it should be, if it is looked for so
    // many kilometres beside.
    let mut way = heights.way(&file);
    let mut beside = |by: [f64; 2]| {
        let km = |km: f64| km / 6371.0;
        // Sums over all pieces: of what is higher the more the sea is in the east or north, of how much
        // they lie that way, and of how much the ground falls towards the sea.
        let (mut higher, mut lie, mut falls, mut all) = ([0.0; 2], [[0.0; 2]; 2], 0.0, 0.0);
        for (middle, long, sea) in &coasts {
            let east = DVec3::new(-middle.y, middle.x, 0.0).normalize();
            let north = middle.cross(east);
            let mut height = |far: f64| {
                let (tile, [x, y]) = Tile::seen(*middle + *sea * km(far) + east * km(by[0]) + north * km(by[1]), 3);
                way.to(tile).unwrap().height(x, y)
            };
            let lies = [sea.dot(east), sea.dot(north)];
            let here = height(0.0);
            falls += long * (height(-10.0) - height(10.0)) / 20.0;
            all += long;
            for i in 0..2 {
                higher[i] += long * here * lies[i];
                lie[i][0] += long * lies[i] * lies[0];
                lie[i][1] += long * lies[i] * lies[1];
            }
        }
        // Two equations. (All round a land its coasts lie as much one way as the other, so that a height
        // that all of them have adds nothing.)
        let [[a, b], [_, d]] = lie;
        let off = [higher[0] * d - higher[1] * b, higher[1] * a - higher[0] * b].map(|off| off / (a * d - b * b) / (falls / all));
        (off, falls / all)
    };
    let (off, falls) = beside([0.0, 0.0]);
    assert!(coasts.len() > 60_000 && falls > 5.0, "{} pieces, {falls} m to a kilometre", coasts.len());
    assert!(off[0].hypot(off[1]) < 1.0, "{off:?} km");
    for by in [[5.0, 0.0], [-5.0, 0.0], [0.0, 5.0], [0.0, -5.0]] {
        let (off, _) = beside(by);
        assert!(off[0].hypot(off[1]) > 4.0, "{off:?} km if it is looked for {by:?} km beside");
    }
}

/// Parts of a picture as an application may bring them, right or wrong.
fn of_parts(per_degree: u32, side: u32, levels: u8, metres: f64, mut part: impl FnMut(usize) -> Vec<f32>) -> Result<Vec<Level>, String> {
    let mut part = |i: usize| Ok(part(i));
    heights(Picture { per_degree, side, kept: 1 << 20, part: &mut part }, levels, metres).map(|(_, levels)| levels)
}

#[test]
fn e2e_what_cannot_be_made_is_refused() {
    // Three parts beside each other and two rows of them, the lower ones less high.
    let size = |i: usize| [128, 128, 104][i % 3] * [128, 52][i / 3];
    let plain = |i: usize| vec![5.0f32; size(i)];
    assert_eq!(of_parts(1, 128, 1, 1.0, plain).unwrap()[0].highest, 5.0);
    for metres in [0.0, 0.007, -1.0, f64::NAN, f64::INFINITY, 256.01] {
        assert_eq!(of_parts(1, 128, 1, metres, plain).err(), Some(format!("steps of {metres} m")));
    }
    assert_eq!(of_parts(1, 128, 1, 1.0 / 64.0, plain).unwrap()[0].step, 1.0 / 64.0);
    assert_eq!(of_parts(1, 128, 1, 256.0, plain).unwrap()[0].step, 256.0);
    for levels in [0, 2, 255] {
        let why = format!("{levels} levels, and the cells of the picture are for 1 to 1");
        assert_eq!(of_parts(1, 128, levels, 1.0, plain).err(), Some(why));
    }
    for (per_degree, side) in [(0, 128), (1, 0)] {
        assert_eq!(of_parts(per_degree, side, 1, 1.0, plain).err(), Some("a picture without cells".into()));
    }
    for i in 0..6 {
        for other in [size(i) - 1, size(i) + 1, 0] {
            let refused = of_parts(1, 128, 1, 1.0, |part| if part == i { vec![5.0; other] } else { plain(part) });
            assert_eq!(refused.err(), Some(format!("part {i} of the picture has {other} cells instead of {}", size(i))));
        }
        for height in [f32::NAN, f32::INFINITY, -99_999.0, -12_001.0, 9_001.0] {
            let refused = of_parts(1, 128, 1, 1.0, |part| {
                let mut heights = plain(part);
                heights[size(i) - 1] = if part == i { height } else { 5.0 };
                heights
            });
            assert_eq!(refused.err(), Some(format!("a height of {height} m in part {i} of the picture")));
        }
    }
    // What the reader of the picture says is passed on.
    let mut broken = |i: usize| if i == 4 { Err("no such part".into()) } else { Ok(plain(i)) };
    let refused = heights(Picture { per_degree: 1, side: 128, kept: 1 << 20, part: &mut broken }, 1, 1.0);
    assert_eq!(refused.err(), Some("no such part".into()));
    // Between a hole and a peak are 19,000 m. A number of steps has 15 binary digits.
    let mut r = Random(8);
    let mut wild = |step: f64| of_parts(1, 128, 1, step, |i| (0..size(i)).map(|_| [-11_000.0, 8_000.0][(r.next() % 2) as usize]).collect());
    let too_many = "has a height that is too many steps away from the others";
    assert!(wild(1.0).is_ok());
    assert!(wild(0.25).unwrap_err().ends_with(too_many));
    // One step too many is enough: what is promised is half a step.
    let high = |steps: f32| of_parts(1, 128, 1, 1.0 / 64.0, |i| vec![steps / 64.0; size(i)]);
    assert!(high(32_767.0).is_ok() && high(-32_767.0).is_ok());
    assert!(high(32_768.0).unwrap_err().ends_with(too_many) && high(-32_768.0).unwrap_err().ends_with(too_many));
}

/// Near the poles there are so many cells side by side that no place of a grid is beside most of them.
#[test]
fn e2e_a_peak_that_no_grid_has_is_in_the_bounds() {
    let mut on_no_grid = 0;
    for column in [0, 7, 100, 201, 359] {
        for (row, face) in [(3, 4), (176, 5)] {
            // Parts of two by two cells. Every one in the first row and in the last one is needed for a
            // pole. The peak is in the next one, of which some are needed for nothing.
            let mut part = |i: usize| {
                Ok((0..4).map(|n| if [i % 180 * 2 + n % 2, i / 180 * 2 + n / 2] == [column, row] { 8000.0 } else { 0.0 }).collect())
            };
            let (file, _) = heights(Picture { per_degree: 1, side: 2, kept: usize::MAX, part: &mut part }, 1, 1.0).unwrap();
            let heights = Heights::new(&file, file.len() as u64, 1 << 20).unwrap();
            for other in 0..FACES {
                let highest = heights.bounds(Tile::whole(other)).unwrap().highest;
                assert_eq!(highest, if other == face { 8000 } else { 0 }, "column {column}, row {row}, face {other}");
            }
            on_no_grid += u32::from(heights.way(&file).to(Tile::whole(face)).unwrap().extent() == [0, 0]);
        }
    }
    assert!(on_no_grid > 3, "{on_no_grid} of 10");
}

/// Bits are for what nobody can know.
#[test]
fn e2e_heights_take_as_many_bytes_as_there_is_to_say() {
    // A plain, of which the level before knows everything: four states of 4 bytes, and hardly more.
    let bytes = of_parts(2, 360, 2, 1.0, |_| vec![437.0; 360 * 360]).unwrap()[1].bytes;
    assert!(bytes <= 24 * 24, "{bytes} bytes for 24 tiles");
    // Heights from -500 m to 500 m that have nothing to do with each other. Any number from -500 to
    // 500 would be 9.97 bits. (A grid has more places than the picture has cells, so it is less.)
    let mut r = Random(12);
    let mut any = |_| (0..360 * 180).map(|_| r.between(-500.0, 500.0) as f32).collect();
    let bytes = of_parts(1, 360, 1, 1.0, &mut any).unwrap()[0].bytes;
    let bits = 8.0 * bytes as f64 / (6 * SIDE * SIDE) as f64;
    assert!(bits < 9.5, "{bits}");
}

/// A picture may be far larger than the memory of whoever makes tiles of it.
#[test]
fn e2e_a_picture_is_read_in_parts() {
    let earth = noise(4, 9);
    let (side, across) = (128, 12);
    let count = across * 6;
    let run = |kept: usize| {
        let mut reads = vec![0usize; count];
        let mut part = |i: usize| {
            reads[i] += 1;
            let rows = (i / across * side..).take(side).filter(|row| *row < 720);
            Ok(rows
                .flat_map(|row| (i % across * side..).take(side).filter(|column| *column < 1440).map(move |column| (row, column)))
                .map(|(row, column)| earth.cells[row * 1440 + column])
                .collect())
        };
        let held = HeldScope::begin();
        let made = heights(Picture { per_degree: 4, side: side as u32, kept, part: &mut part }, 3, 20.0).unwrap().0;
        (made, held.peak(), reads)
    };
    let (made, all, reads) = run(usize::MAX);
    assert!(reads.iter().all(|reads| *reads == 1), "once: {reads:?}");
    // For all there is just room enough, or for one of them there is none.
    assert!(run(count * 4 * side * side).2 == reads);
    assert!(run((count - 1) * 4 * side * side).2 != reads);
    for parts in [16, 24] {
        let (same, some, reads) = run(parts * 4 * side * side);
        assert!(same == made, "whatever is kept");
        // The others are not in memory at the same time.
        assert!(all - some > ((count - parts - 1) * 4 * side * side) as i64 * 9 / 10, "{some} bytes instead of {all}");
        // Neighbours come one after the other, so a part is not read again and again.
        assert!(reads.iter().sum::<usize>() < 7 * count, "{reads:?}");
    }
}
