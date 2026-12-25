//! Pictures of heights, out of TIFF files that are written here after the book (TIFF 6.0, its
//! technical note 3, and OGC GeoTIFF 1.1), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::tiff::{Classes, Picture, Room};
use atlas_gate::{Refused, Why};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};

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
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// Any height that is let in, with all the bits that a float has.
    fn height(&mut self) -> f32 {
        (self.below(21_000 << 20) as f64 / f64::from(1 << 20) - 12_000.0) as f32
    }
}

// Kinds of numbers in a TIFF file.
const TEXT: u16 = 2;
const U16: u16 = 3;
const U32: u16 = 4;
const F64: u16 = 12;

// Tags that this test speaks about.
const COLUMNS: u16 = 256;
const ROWS: u16 = 257;
const TILE_COLUMNS: u16 = 322;
const TILE_ROWS: u16 = 323;
const TILES_AT: u16 = 324;
const TILE_BYTES: u16 = 325;
const SCALE: u16 = 33_550;
const TIE: u16 = 33_922;
const KEYS: u16 = 34_735;
const NOTES: u16 = 42_112;
const NOTHING: u16 = 42_113;

/// Which picture it is, and where.
#[derive(Clone, Copy, Debug)]
struct Shape {
    columns: u32,
    rows: u32,
    side: u32,
    per_degree: [u32; 2],
    /// The corner in the north-west of the first cell, or its centre.
    corner: [i32; 2],
    /// As NOAA writes ETOPO 2022, where a height is that of an area. Else as the Copernicus DEM is
    /// written, where it is that of the cell's centre.
    noaa: bool,
}

const SMALL: Shape = Shape { columns: 20, rows: 18, side: 16, per_degree: [60, 60], corner: [7, 44], noaa: true };

/// A tag, the kind of its numbers, and their bytes.
type Tag = (u16, u16, Vec<u8>);

/// A file before it is written.
#[derive(Clone)]
struct File {
    tags: Vec<Tag>,
    tiles: Vec<Vec<u8>>,
}

fn words(numbers: &[u16]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn longs(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn floats(numbers: &[f64]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// A zlib stream (RFC 1950) that says everything as it is.
fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let parts = bytes.len().div_ceil(65_535).max(1);
    for (i, part) in bytes.chunks(65_535).enumerate() {
        out.push(u8::from(i + 1 == parts));
        out.extend((part.len() as u16).to_le_bytes());
        out.extend((!(part.len() as u16)).to_le_bytes());
        out.extend(part);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in bytes {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend((b << 16 | a).to_be_bytes());
    out
}

/// The predictor for floats (technical note 3), row by row: the highest bytes of all of its
/// numbers, then the next ones, and of all that how much each is more than the one before.
fn predicted(side: usize, heights: &[f32]) -> Vec<u8> {
    let mut out = Vec::new();
    for row in heights.chunks(side) {
        let planes: Vec<u8> = (0..4).flat_map(|plane| row.iter().map(move |height| height.to_bits().to_be_bytes()[plane])).collect();
        out.push(planes[0]);
        out.extend(planes.windows(2).map(|two| two[1].wrapping_sub(two[0])));
    }
    out
}

/// The heights of a tile, out of those of the picture. Beyond the picture stands what no reader may
/// take for a height.
fn tile(shape: &Shape, heights: &[f32], at: usize) -> Vec<f32> {
    let across = shape.columns.div_ceil(shape.side) as usize;
    let (columns, rows, side) = (shape.columns as usize, shape.rows as usize, shape.side as usize);
    let (x, y) = (at % across * side, at / across * side);
    let there = |i: usize, j: usize| x + i < columns && y + j < rows;
    (0..side * side)
        .map(|n| (n % side, n / side))
        .map(|(i, j)| if there(i, j) { heights[(y + j) * columns + x + i] } else { f32::NAN })
        .collect()
}

impl File {
    fn new(shape: &Shape, heights: &[f32]) -> Self {
        let Shape { columns, rows, side, per_degree, corner, noaa } = *shape;
        assert_eq!(heights.len() as u32, columns * rows);
        let count = columns.div_ceil(side) * rows.div_ceil(side);
        let tiles: Vec<Vec<u8>> = (0..count as usize).map(|at| zlib(&predicted(side as usize, &tile(shape, heights, at)))).collect();
        let sizes: Vec<u32> = tiles.iter().map(|tile| tile.len() as u32).collect();
        let scale = |z| floats(&[1.0 / f64::from(per_degree[0]), 1.0 / f64::from(per_degree[1]), z]);
        let tie = floats(&[0.0, 0.0, 0.0, f64::from(corner[0]), f64::from(corner[1]), 0.0]);
        let mut tags: Vec<Tag> = vec![
            (COLUMNS, U16, words(&[columns as u16])),
            (ROWS, U16, words(&[rows as u16])),
            (258, U16, words(&[32])),
            (259, U16, words(&[8])),
            (262, U16, words(&[1])),
            (277, U16, words(&[1])),
            (284, U16, words(&[1])),
            (317, U16, words(&[3])),
            (TILE_COLUMNS, U16, words(&[side as u16])),
            (TILE_ROWS, U16, words(&[side as u16])),
            (TILES_AT, U32, vec![0; 4 * count as usize]),
            (TILE_BYTES, U32, longs(&sizes)),
            (339, U16, words(&[3])),
            (TIE, F64, tie),
        ];
        tags.extend(if noaa {
            vec![
                (270, TEXT, b"Topography-Bathymetry; EGM2008 height\0".to_vec()),
                (306, TEXT, b"20220929123913\0".to_vec()),
                (33_432, TEXT, b"U.S. Department of Commerce\0".to_vec()),
                (SCALE, F64, scale(1.0)),
                (KEYS, U16, words(&[1, 1, 1, 5, 1024, 0, 1, 2, 1025, 0, 1, 1, 1026, 34_737, 24, 0, 2048, 0, 1, 4326, 4096, 0, 1, 3855])),
                (34_737, TEXT, b"WGS 84 + EGM2008 height|\0".to_vec()),
                (NOTES, TEXT, b"<GDALMetadata>\n  <Item name=\"tos#node_offset\">1</Item>\n</GDALMetadata>\n\0".to_vec()),
                (NOTHING, TEXT, b"-99999\0".to_vec()),
            ]
        } else {
            vec![
                (SCALE, F64, scale(0.0)),
                (
                    KEYS,
                    U16,
                    words(
                        &[
                            [1, 1, 0, 7].as_slice(),
                            &[1024, 0, 1, 2, 1025, 0, 1, 2, 2048, 0, 1, 4326, 2049, 34_737, 7, 0],
                            &[2054, 0, 1, 9102, 2057, 34_736, 1, 1, 2059, 34_736, 1, 0],
                        ]
                        .concat(),
                    ),
                ),
                (34_736, F64, floats(&[298.257_223_563, 6_378_137.0])),
                (34_737, TEXT, b"WGS 84|\0".to_vec()),
            ]
        });
        tags.sort_by_key(|tag| tag.0);
        Self { tags, tiles }
    }

    /// With another tag, or one that says something else.
    fn with(&self, tag: u16, kind: u16, bytes: Vec<u8>) -> Self {
        let mut other = self.without(tag);
        let at = other.tags.partition_point(|one| one.0 < tag);
        other.tags.insert(at, (tag, kind, bytes));
        other
    }

    fn without(&self, tag: u16) -> Self {
        let mut other = self.clone();
        other.tags.retain(|one| one.0 != tag);
        other
    }

    fn index(&self, tag: u16) -> usize {
        self.tags.iter().position(|one| one.0 == tag).unwrap()
    }

    /// Where in the file a tag stands.
    fn at(&self, tag: u16) -> usize {
        8 + 2 + 12 * self.index(tag)
    }

    /// Where its tags end.
    fn end(&self) -> usize {
        8 + 2 + 12 * self.tags.len() + 4
    }

    /// Where the numbers of a tag are: with it if they have four bytes at most, else behind all
    /// tags.
    fn numbers(&self, tag: u16) -> usize {
        let index = self.index(tag);
        let elsewhere = |tag: &&Tag| tag.2.len() > 4;
        if elsewhere(&&self.tags[index]) {
            self.end() + self.tags[..index].iter().filter(elsewhere).map(|tag| tag.2.len()).sum::<usize>()
        } else {
            self.at(tag) + 8
        }
    }

    /// Where a tile is.
    fn tile(&self, tile: usize) -> usize {
        let numbers: usize = self.tags.iter().map(|tag| tag.2.len()).filter(|long| *long > 4).sum();
        self.end() + numbers + self.tiles[..tile].iter().map(Vec::len).sum::<usize>()
    }

    fn write(&self) -> Vec<u8> {
        let mut file = self.clone();
        let places: Vec<u32> = (0..self.tiles.len()).map(|tile| self.tile(tile) as u32).collect();
        for tag in &mut file.tags {
            if tag.0 == TILES_AT && tag.2.len() == 4 * places.len() {
                tag.2 = longs(&places);
            }
        }
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        out.extend((self.tags.len() as u16).to_le_bytes());
        for (tag, kind, bytes) in &file.tags {
            let long = match *kind {
                TEXT => 1,
                U16 => 2,
                U32 => 4,
                _ => 8,
            };
            out.extend(words(&[*tag, *kind]));
            out.extend(((bytes.len() / long) as u32).to_le_bytes());
            if bytes.len() > 4 {
                out.extend((self.numbers(*tag) as u32).to_le_bytes());
            } else {
                out.extend(bytes);
                out.extend(vec![0; 4 - bytes.len()]);
            }
        }
        // No other picture behind it.
        out.extend([0; 4]);
        for bytes in file.tags.iter().map(|tag| &tag.2).filter(|bytes| bytes.len() > 4).chain(&self.tiles) {
            out.extend(bytes);
        }
        out
    }
}

/// A file with more pictures behind the first. Of each only the tags are there, none of which has more
/// than four bytes.
fn followed(file: &File, others: &[&[Tag]]) -> Vec<u8> {
    let mut out = file.write();
    let mut link = file.end() - 4;
    for tags in others {
        let at = out.len();
        out[link..link + 4].copy_from_slice(&longs(&[at as u32]));
        out.extend((tags.len() as u16).to_le_bytes());
        for (tag, kind, bytes) in *tags {
            out.extend(words(&[*tag, *kind, 1, 0]));
            out.extend(bytes);
            out.resize(out.len() + 4 - bytes.len(), 0);
        }
        link = out.len();
        out.extend([0; 4]);
    }
    out
}

/// All heights of a picture, row by row, or why they are not let in.
fn all(file: &[u8], limit: usize) -> Result<(Picture, Vec<f32>), Refused> {
    let picture = Picture::new(file, file.len() as u64, limit)?;
    let mut heights = vec![None; picture.columns as usize * picture.rows as usize];
    let mut room = Room::default();
    for tile in 0..picture.tiles() {
        let range = picture.range(tile);
        let cells = picture.read(tile, &file[range.start as usize..range.end as usize], &mut room)?;
        for (row, line) in cells.heights.chunks_exact(cells.columns as usize).enumerate() {
            let at = (cells.row as usize + row) * picture.columns as usize + cells.column as usize;
            for (there, height) in heights[at..at + line.len()].iter_mut().zip(line) {
                assert_eq!(there.replace(*height), None, "tile {tile} brings a cell again");
            }
        }
    }
    Ok((picture, heights.into_iter().map(|height| height.expect("a cell that no tile has")).collect()))
}

#[test]
fn e2e_heights_come_out_as_they_went_in() {
    let mut r = Random(2026);
    let mut tiles = 0;
    for n in 0..300 {
        let (columns, rows, side) = (1 + r.below(70) as u32, 1 + r.below(70) as u32, 16 * (1 + r.below(3) as u32));
        // From one cell in a degree, of which the whole Earth has 360 x 180, to 36,000.
        let per_degree = [0; 2].map(|_| [1, 2, 60, 240, 1200, 3600, 36_000][r.below(7) as usize]);
        let corner = [r.below(290) as i32 - 180, 90 - r.below(110) as i32];
        let shape = Shape { columns, rows, side, per_degree, corner, noaa: n % 2 == 0 };
        let heights: Vec<f32> = (0..columns * rows).map(|_| r.height()).collect();
        let file = File::new(&shape, &heights).write();
        let (picture, read) = all(&file, 1 << 20).unwrap_or_else(|refused| panic!("{shape:?}: {refused}"));
        assert_eq!((picture.columns, picture.rows, picture.side, picture.per_degree), (columns, rows, side, per_degree));
        assert_eq!(picture.tiles() as u32, columns.div_ceil(side) * rows.div_ceil(side));
        assert!(read.iter().zip(&heights).all(|(a, b)| a.to_bits() == b.to_bits()), "{shape:?}");
        // The centre of the first cell is half a cell away from its corner, or it is what the file
        // says.
        let half = if shape.noaa { 0.5 } else { 0.0 };
        for (column, row) in [(0, 0), (columns - 1, 0), (0, rows - 1), (columns / 2, rows / 3)] {
            let east = f64::from(corner[0]) + (f64::from(column) + half) / f64::from(per_degree[0]);
            let north = f64::from(corner[1]) - (f64::from(row) + half) / f64::from(per_degree[1]);
            let centre = picture.centre(column, row);
            assert!((centre[0] - east).abs() < 1e-12 && (centre[1] - north).abs() < 1e-12, "{shape:?}: {centre:?}");
        }
        tiles += picture.tiles();
    }
    assert!(tiles > 1000, "{tiles} tiles");
}

/// The whole Earth, and as large tiles as there are in practice.
#[test]
fn e2e_the_whole_earth_is_in_a_picture() {
    let mut r = Random(90);
    for (noaa, side) in [(true, 256), (false, 128)] {
        // With a cell's centre on the pole its row is there as well.
        let (columns, rows) = (360, if noaa { 180 } else { 181 });
        let shape = Shape { columns, rows, side, per_degree: [1, 1], corner: [-180, 90], noaa };
        let heights: Vec<f32> = (0..columns * rows).map(|_| r.height()).collect();
        let (picture, read) = all(&File::new(&shape, &heights).write(), 2 << 20).unwrap();
        assert_eq!(read, heights);
        assert_eq!(picture.centre(0, 0), if noaa { [-179.5, 89.5] } else { [-180.0, 90.0] });
        assert_eq!(picture.centre(359, rows - 1), if noaa { [179.5, -89.5] } else { [179.0, -90.0] });
        // One row or column more, and it would be larger than the Earth.
        let larger = Refused { at: 0, why: Why::Malformed("a picture that is larger than the Earth") };
        for (columns, rows) in [(columns + 1 + u32::from(!noaa), rows), (columns, rows + 1)] {
            let file = File::new(&Shape { columns, rows, ..shape }, &vec![0.0; (columns * rows) as usize]);
            assert_eq!(all(&file.write(), 2 << 20), Err(Refused { at: file.numbers(TIE), ..larger }), "{columns} x {rows}");
        }
        for corner in [[-181, 90], [-180, 91]] {
            let file = File::new(&Shape { corner, ..shape }, &heights);
            assert_eq!(all(&file.write(), 2 << 20), Err(Refused { at: file.numbers(TIE), ..larger }), "{corner:?}");
        }
    }
}

/// Nothing is missing, nothing is there twice, and every cell is as many degrees wide as high.
#[test]
fn e2e_it_is_known_whether_a_picture_is_of_the_whole_earth() {
    let earth = Shape { columns: 360, rows: 180, side: 256, per_degree: [1, 1], corner: [-180, 90], noaa: true };
    let whole = |shape: Shape| {
        let file = File::new(&shape, &vec![5.0; (shape.columns * shape.rows) as usize]).write();
        Picture::new(&file, file.len() as u64, 2 << 20).unwrap().whole_earth()
    };
    assert_eq!(whole(earth), Some(1));
    assert_eq!(whole(Shape { columns: 720, rows: 360, per_degree: [2, 2], ..earth }), Some(2));
    for other in [
        Shape { columns: 359, ..earth },
        Shape { rows: 179, ..earth },
        Shape { rows: 179, corner: [-180, 89], ..earth },
        Shape { columns: 359, corner: [-179, 90], ..earth },
        Shape { columns: 720, per_degree: [2, 1], ..earth },
        Shape { rows: 360, per_degree: [1, 2], ..earth },
        Shape { per_degree: [1, 2], ..earth },
        // Bands round the Earth, whose cells are less high than wide.
        Shape { per_degree: [1, 2], corner: [-180, 45], ..earth },
        Shape { per_degree: [1, 3], corner: [-180, 30], ..earth },
        // With the centre of its first cell on the pole, and half a cell farther west.
        Shape { rows: 181, noaa: false, ..earth },
        Shape { noaa: false, ..earth },
    ] {
        assert_eq!(whole(other), None, "{other:?}");
    }
}

#[test]
fn e2e_every_broken_rule_of_a_picture_is_named() {
    let mut r = Random(1);
    let heights: Vec<f32> = (0..SMALL.columns * SMALL.rows).map(|_| r.height()).collect();
    let (bad, not) = (Why::Malformed, Why::Unsupported);
    let refused = |file: &[u8]| all(file, 1 << 16).map(|(picture, _)| picture).unwrap_err();
    for noaa in [true, false] {
        let good = File::new(&Shape { noaa, ..SMALL }, &heights);
        assert_eq!(all(&good.write(), 1 << 16).unwrap().1, heights);

        // The first bytes.
        let start = |bytes: &[u8]| {
            let mut file = good.write();
            file[..bytes.len()].copy_from_slice(bytes);
            refused(&file)
        };
        assert_eq!(start(b"MM\0*"), Refused { at: 0, why: not("numbers whose highest byte is first") });
        assert_eq!(start(b"II+\0"), Refused { at: 0, why: not("a file for more than 4 GB") });
        assert_eq!(start(b"PK\x03\x04"), Refused { at: 0, why: bad("something else than a TIFF file") });
        assert_eq!(start(b"II*\0\xf0\xff\xff\xff"), Refused { at: good.write().len(), why: Why::Truncated });

        // The tags. All that are needed are missed, and what nobody knows is not passed over.
        for tag in [256, 257, 258, 259, 277, 284, 317, 322, 323, 324, 325, 339, 33_550, 33_922, 34_735] {
            let file = good.without(tag);
            assert_eq!(refused(&file.write()), Refused { at: file.end(), why: Why::Missing }, "without {tag}");
        }
        // A smaller copy, an orientation, more pictures, a mask, another tie to the Earth, and what others
        // write who say how large it is on paper.
        for tag in [254, 274, 282, 283, 296, 305, 330, 338, 347, 34_264, 65_000] {
            let file = good.with(tag, U16, words(&[1]));
            assert_eq!(refused(&file.write()), Refused { at: file.at(tag), why: not("a tag that is not known here") }, "{tag}");
        }
        // What is known and says nothing about heights is passed over.
        let more = good.with(262, U16, words(&[0])).with(270, TEXT, b"any\0".to_vec());
        assert_eq!(all(&more.write(), 1 << 16).unwrap().1, heights);
        let mut twice = good.clone();
        twice.tags.insert(1, twice.tags[0].clone());
        assert_eq!(refused(&twice.write()), Refused { at: 8 + 2 + 12, why: bad("tags that are not in order") });
        let mut swapped = good.clone();
        swapped.tags.swap(4, 5);
        assert_eq!(refused(&swapped.write()), Refused { at: 8 + 2 + 12 * 5, why: bad("tags that are not in order") });
        let many = (1000..1041).fold(good.clone(), |file, tag| file.with(tag, U16, words(&[1])));
        assert_eq!(refused(&many.write()), Refused { at: 8, why: not("more tags than are known here") });
        for kind in [0, 1, 5, 13, 16, 0xffff] {
            let file = good.with(COLUMNS, kind, vec![20, 0, 0, 0]);
            assert_eq!(refused(&file.write()), Refused { at: file.at(COLUMNS) + 2, why: not("another kind of number") }, "{kind}");
        }
        for (tag, kind, bytes) in [
            (COLUMNS, F64, floats(&[20.0])),
            (TILES_AT, U16, words(&[1, 1, 1, 1])),
            (TILE_BYTES, U16, words(&[1, 1, 1, 1])),
            (SCALE, U32, longs(&[1, 1, 1])),
            (KEYS, TEXT, vec![1; 24]),
            (NOTHING, U16, words(&[1])),
        ] {
            let file = good.with(tag, kind, bytes);
            assert_eq!(refused(&file.write()), Refused { at: file.at(tag) + 2, why: not("another kind of number") }, "{tag}");
        }
        for (tag, kind, bytes) in [
            (COLUMNS, U16, words(&[20, 20])),
            (COLUMNS, U16, vec![]),
            (259, U16, words(&[8, 8])),
            (TILES_AT, U32, longs(&[2000; 3])),
            (TILES_AT, U32, longs(&[2000; 5])),
            (TILE_BYTES, U32, longs(&[1000; 3])),
            (SCALE, F64, floats(&[1.0; 2])),
            (TIE, F64, floats(&[0.0; 12])),
        ] {
            let file = good.with(tag, kind, bytes);
            let why = bad("another count of numbers than there should be");
            assert_eq!(refused(&file.write()), Refused { at: file.at(tag) + 4, why }, "{tag}");
        }

        // What they say.
        let no_floats = not("heights that are not 32-bit floats");
        for (tag, value, why) in [
            (258, 16, no_floats),
            (258, 64, no_floats),
            (259, 1, not("another compression than DEFLATE")),
            (259, 32_946, not("another compression than DEFLATE")),
            (277, 2, not("more than one number in a cell")),
            (284, 2, not("more than one number in a cell")),
            (317, 1, not("another predictor than the one for floats")),
            (317, 2, not("another predictor than the one for floats")),
            (339, 1, no_floats),
            (COLUMNS, 0, bad("a picture without cells")),
            (TILE_COLUMNS, 0, not("tiles that are not square")),
            (TILE_COLUMNS, 8, not("tiles that are not square")),
            (TILE_COLUMNS, 32, not("tiles that are not square")),
        ] {
            let file = good.with(tag, U16, words(&[value]));
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(tag), why }, "{tag}: {value}");
        }
        let file = good.with(ROWS, U16, words(&[0]));
        assert_eq!(refused(&file.write()), Refused { at: file.numbers(COLUMNS), why: bad("a picture without cells") });
        // Square, but of no size that TIFF has.
        let file = good.with(TILE_COLUMNS, U16, words(&[17])).with(TILE_ROWS, U16, words(&[17]));
        assert_eq!(refused(&file.write()), Refused { at: file.numbers(TILE_COLUMNS), why: not("tiles that are not square") });
        // The same in 32 bits is the same.
        let file = [COLUMNS, ROWS, TILE_COLUMNS, 259].into_iter().zip([20, 18, 16, 8]);
        let file = file.fold(good.clone(), |file, (tag, value)| file.with(tag, U32, longs(&[value])));
        assert_eq!(all(&file.write(), 1 << 16).unwrap().1, heights);

        // Further pictures. Copies of the first are nobody's business, a mask of its cells is.
        let copy: Tag = (254, U32, longs(&[1]));
        let [one, other] = [vec![copy.clone()], vec![copy.clone(), (COLUMNS, U16, words(&[10])), (65_000, U16, words(&[1]))]];
        for copies in [&[&one[..]][..], &[&one, &other, &one]] {
            assert_eq!(all(&followed(&good, copies), 1 << 16).unwrap().1, heights);
        }
        let end = good.write().len();
        for what in [0, 2, 3, 4, 5, u32::MAX] {
            let mask = [(254, U32, longs(&[what]))];
            let why = not("a further picture that is no smaller copy");
            assert_eq!(refused(&followed(&good, &[&mask])), Refused { at: end + 2 + 8, why }, "{what}");
            assert_eq!(refused(&followed(&good, &[&one, &mask])), Refused { at: end + 18 + 2 + 8, why }, "{what}");
        }
        let plain = [(COLUMNS, U16, words(&[10]))];
        assert_eq!(refused(&followed(&good, &[&plain])), Refused { at: end + 18, why: Why::Missing });
        let file = followed(&good, &[&one]);
        assert_eq!(refused(&file[..file.len() - 1]), Refused { at: file.len() - 1, why: Why::Truncated });
        // The next one is described within this one, by itself again, or by the first.
        for next in [end + 17, end, 8] {
            let mut file = followed(&good, &[&one]);
            file[end + 14..].copy_from_slice(&longs(&[next as u32]));
            let why = not("pictures that are not described one after the other");
            assert_eq!(refused(&file), Refused { at: end + 14, why }, "{next}");
        }

        // Tiles. One has 1,024 bytes unpacked, and may have 1,134 as it is in the file.
        let sizes: Vec<u32> = good.tiles.iter().map(|tile| tile.len() as u32).collect();
        let why = not("a tile of a size that it should not have");
        for size in [0, 1135, u32::MAX] {
            let file = good.with(TILE_BYTES, U32, longs(&[sizes[0], sizes[1], size, sizes[3]]));
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(TILE_BYTES) + 8, why }, "{size} bytes");
        }
        let file = good.with(TILE_BYTES, U32, longs(&[sizes[0], sizes[1], sizes[2], sizes[3] + 1])).write();
        assert_eq!(refused(&file), Refused { at: file.len(), why: Why::Truncated });
        let file = good.with(TILES_AT, U32, longs(&[2000, 2000, 2000, u32::MAX]));
        let mut written = file.write();
        let at = file.numbers(TILES_AT);
        written[at..at + 16].copy_from_slice(&longs(&[2000, 2000, 2000, u32::MAX]));
        assert_eq!(refused(&written), Refused { at: written.len(), why: Why::Truncated });

        // Places on the Earth.
        let second = 1.0 / 3600.0;
        let why = not("cells of which a degree has no whole number");
        for scale in
            [[second * (1.0 + 2e-11), second], [second, 1.0 / 59.5], [-second, second], [second, 0.0], [f64::NAN, second], [2.0; 2]]
        {
            let file = good.with(SCALE, F64, floats(&[scale[0], scale[1], 0.0]));
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(SCALE), why }, "{scale:?}");
        }
        let file = good.with(SCALE, F64, floats(&[1.0 / 36_001.0, second, 0.0]));
        assert_eq!(refused(&file.write()), Refused { at: file.numbers(SCALE), why });
        // By what the numbers in the cells have to be multiplied: a hundredth, feet, depths instead of
        // heights. 0 is what somebody writes who has no heights in mind.
        let sixtieth = 1.0 / 60.0;
        let why = not("numbers that are not the heights themselves");
        for times in [0.01, 0.3048, -1.0, 2.0, f64::NAN, f64::INFINITY] {
            let file = good.with(SCALE, F64, floats(&[sixtieth, sixtieth, times]));
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(SCALE) + 16, why }, "{times}");
        }
        for times in [0.0, 1.0] {
            assert_eq!(all(&good.with(SCALE, F64, floats(&[sixtieth, sixtieth, times])).write(), 1 << 16).unwrap().1, heights);
        }
        // Numbers in a file are rounded. A cell may be off by 5 parts in 10^12, and the corner by nearly
        // a 2000th of a cell. The picture is where it was.
        let (picture, _) = all(&good.write(), 1 << 16).unwrap();
        for (cell, beside) in [(5e-12, 0.0), (-5e-12, 0.0), (0.0, 0.0009), (0.0, -0.0009)] {
            let size = sixtieth * (1.0 + cell);
            let file = good.with(SCALE, F64, floats(&[size, size, 1.0]));
            let file = file.with(TIE, F64, floats(&[0.0, 0.0, 0.0, 7.0 + beside / 120.0, 44.0 + beside / 120.0, 0.0]));
            assert_eq!(all(&file.write(), 1 << 16).unwrap().0, picture, "{cell} {beside}");
        }
        for i in [0, 1, 2, 5] {
            let mut tie = [0.0, 0.0, 0.0, 7.0, 44.0, 0.0];
            for value in [0.5, f64::NAN] {
                tie[i] = value;
                let file = good.with(TIE, F64, floats(&tie));
                let why = not("a picture that is not tied to the Earth at its first corner");
                assert_eq!(refused(&file.write()), Refused { at: file.numbers(TIE), why }, "{tie:?}");
            }
        }
        let beside = 0.0011 / 120.0;
        for (i, degrees) in [
            (3, 7.001),
            (3, 7.0 + beside),
            (3, 7.0 - beside),
            (3, f64::NAN),
            (3, f64::INFINITY),
            (4, 44.001),
            (4, 44.0 + beside),
            (4, 44.0 - beside),
            (4, f64::NAN),
            (4, f64::NEG_INFINITY),
        ] {
            let mut tie = [0.0, 0.0, 0.0, 7.0, 44.0, 0.0];
            tie[i] = degrees;
            let file = good.with(TIE, F64, floats(&tie));
            let why = not("cells that do not begin with a degree");
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(TIE) + 8 * i, why }, "{tie:?}");
        }
        for (i, degrees) in [(3, 1e300), (3, 181.0), (3, -181.0), (4, 1e300), (4, 91.0), (4, -90.0)] {
            let mut tie = [0.0, 0.0, 0.0, 7.0, 44.0, 0.0];
            tie[i] = degrees;
            let file = good.with(TIE, F64, floats(&tie));
            let why = bad("a picture that is larger than the Earth");
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(TIE), why }, "{tie:?}");
        }

        // What degrees they are, and heights above what.
        let with = |numbers: &[u16]| good.with(KEYS, U16, words(numbers));
        let at = with(&[0; 24]).numbers(KEYS);
        let keys = |numbers: &[u16]| refused(&with(&[numbers, &vec![0; 24 - numbers.len()]].concat()).write());
        let none = Refused { at, why: bad("keys that are none") };
        assert_eq!(keys(&[2, 1, 0, 5]), none);
        assert_eq!(keys(&[1, 0, 0, 5]), none);
        assert_eq!(keys(&[1, 1, 0, 4]), none);
        assert_eq!(keys(&[1, 1, 0, 6]), none);
        assert_eq!(refused(&with(&[]).write()), Refused { at: good.at(KEYS) + 8, ..none });
        assert_eq!(refused(&with(&[1, 1]).write()), Refused { at: good.at(KEYS) + 8, ..none });
        let model = [1, 1, 0, 5, 1024, 0, 1, 2];
        let order = bad("keys that are not in order");
        assert_eq!(keys(&[&model[..], &[1024, 0, 1, 2]].concat()), Refused { at: at + 16, why: order });
        assert_eq!(keys(&[&model[..], &[1023, 0, 1, 2]].concat()), Refused { at: at + 16, why: order });
        let unknown = not("a key that is not known here");
        assert_eq!(keys(&[&model[..], &[2050, 0, 1, 6326]].concat()), Refused { at: at + 16, why: unknown });
        assert_eq!(keys(&[&model[..], &[3072, 0, 1, 32_632]].concat()), Refused { at: at + 16, why: unknown });
        // What heights are over, by a name only, and what they are measured in.
        assert_eq!(keys(&[&model[..], &[4097, 34_737, 7, 0]].concat()), Refused { at: at + 16, why: unknown });
        assert_eq!(keys(&[&model[..], &[4099, 0, 1, 9001]].concat()), Refused { at: at + 16, why: unknown });
        let other = not("places that are not degrees on WGS84, or heights that are not metres over EGM2008");
        for key in [[1025, 0, 1, 0], [1025, 0, 1, 3], [1025, 34_737, 1, 1], [2048, 0, 1, 4258], [2054, 0, 1, 9101], [4096, 0, 1, 5773]] {
            assert_eq!(keys(&[&model[..], &key].concat()), Refused { at: at + 16, why: other }, "{key:?}");
        }
        assert_eq!(keys(&[1, 1, 0, 5, 1024, 0, 1, 1]), Refused { at: at + 8, why: other });
        let needed = [[1024, 0, 1, 2], [1025, 0, 1, 1], [2048, 0, 1, 4326]];
        for missing in 0..3 {
            let two: Vec<u16> = needed.iter().enumerate().filter(|(i, _)| *i != missing).flat_map(|(_, key)| *key).collect();
            assert_eq!(refused(&with(&[&[1, 1, 0, 2], &two[..]].concat()).write()), Refused { at, why: Why::Missing }, "{missing}");
        }
        let three = [&[1, 1, 0, 3], needed.concat().as_slice()].concat();
        assert_eq!(all(&with(&three).write(), 1 << 16).unwrap().1, heights);

        // Heights that would have to be made out of the numbers, and marks for nothing.
        for (role, before) in [("scale", 0), ("offset", 1), ("unittype", 2), ("scale", 100), ("any", 0)] {
            let before = "  <Item name=\"tos#node_offset\">1</Item>\n".repeat(before);
            let notes = format!("<GDALMetadata>\n{before}  <Item name=\"any\" sample=\"0\" role=\"{role}\">2</Item>\n</GDALMetadata>\n\0");
            let file = good.with(NOTES, TEXT, notes.into_bytes());
            let why = not("numbers that are not the heights themselves");
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(NOTES), why });
        }
        for mark in ["nan\0", "-99999", "\0", "1e9\0", "-99-99\0", "-99999 \0", "\u{e9}\0", "inf\0"] {
            let file = good.with(NOTHING, TEXT, mark.as_bytes().to_vec());
            let why = not("a mark for nothing that is no number");
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(NOTHING), why }, "{mark:?}");
        }
    }
}

/// Of a tile either all heights are let in or none, and what is in the way is named.
#[test]
fn e2e_a_tile_without_a_height_is_refused() {
    let shape = Shape { columns: 40, rows: 40, ..SMALL };
    let mut r = Random(3);
    let heights: Vec<f32> = (0..shape.columns * shape.rows).map(|_| r.height()).collect();
    let good = File::new(&shape, &heights);
    let number = Why::Malformed("a height that is no number");
    let impossible = Why::Malformed("a height that no ground has");
    for (height, why) in [
        (-99_999.0, Why::Unsupported("a cell without a height")),
        (-32_768.0, impossible),
        (-12_000.001, impossible),
        (9_000.001, impossible),
        (f32::NAN, number),
        (f32::INFINITY, number),
        (f32::NEG_INFINITY, number),
    ] {
        for (at, tile) in [(0, 0), (15 * 40 + 15, 0), (15 * 40 + 39, 2), (39 * 40, 6), (39 * 40 + 39, 8)] {
            let mut heights = heights.clone();
            heights[at] = height;
            let file = File::new(&shape, &heights);
            let written = file.write();
            assert_eq!(all(&written, 1 << 16).map(|_| ()), Err(Refused { at: file.tile(tile), why }), "{height} in cell {at}");
            // The other tiles are as good as they were.
            let picture = Picture::new(&written, written.len() as u64, 1 << 16).unwrap();
            let read = (0..picture.tiles()).filter(|tile| {
                let range = picture.range(*tile);
                picture.read(*tile, &written[range.start as usize..range.end as usize], &mut Room::default()).is_ok()
            });
            assert_eq!(read.count(), 8);
        }
    }
    // The ends of what is possible are.
    let mut ends = heights.clone();
    ends[0] = -12_000.0;
    ends[1] = 9_000.0;
    ends[2] = -0.0;
    assert_eq!(all(&File::new(&shape, &ends).write(), 1 << 16).unwrap().1, ends);
    // A mark that could be a height is a mark all the same, and without a mark all are heights.
    ends[7] = 5.25;
    let marked = File::new(&shape, &ends).with(NOTHING, TEXT, b"5.25\0".to_vec());
    let refused = Refused { at: marked.tile(0), why: Why::Unsupported("a cell without a height") };
    assert_eq!(all(&marked.write(), 1 << 16).map(|_| ()), Err(refused));
    assert_eq!(all(&marked.without(NOTHING).write(), 1 << 16).unwrap().1, ends);

    // More or fewer numbers than a tile has.
    let unpacked = predicted(16, &tile(&shape, &heights, 4));
    for (bytes, why, inside) in [
        (unpacked[..1020].to_vec(), Why::Malformed("a tile of another size than it says"), false),
        ([&unpacked[..], &[0; 4]].concat(), Why::TooLarge, true),
    ] {
        let mut file = good.clone();
        file.tiles[4] = zlib(&bytes);
        let sizes: Vec<u32> = file.tiles.iter().map(|tile| tile.len() as u32).collect();
        let file = file.with(TILE_BYTES, U32, longs(&sizes));
        let refused = all(&file.write(), 1 << 16).map(|_| ()).unwrap_err();
        assert_eq!(refused.why, why);
        assert!(if inside { refused.at > file.tile(4) && refused.at < file.tile(5) } else { refused.at == file.tile(4) }, "{refused}");
    }
    // Other bytes than those that were asked for.
    let written = good.write();
    let picture = Picture::new(&written, written.len() as u64, 1 << 16).unwrap();
    let range = picture.range(4);
    let bytes = &written[range.start as usize..range.end as usize];
    let short = Refused { at: range.end as usize - 1, why: Why::Truncated };
    assert_eq!(picture.read(4, &bytes[..bytes.len() - 1], &mut Room::default()).map(|_| ()), Err(short));
    let long = [bytes, &[0]].concat();
    assert!(picture.read(4, &long, &mut Room::default()).is_err());
}

/// A wrong bit in a tile changes no height in silence. One in what is said about the picture gives
/// another picture, or none.
#[test]
fn e2e_a_damaged_picture_gives_heights_or_nothing() {
    let mut r = Random(7);
    let heights: Vec<f32> = (0..SMALL.columns * SMALL.rows).map(|_| r.height()).collect();
    let mut others = 0;
    for noaa in [true, false] {
        let good = File::new(&Shape { noaa, ..SMALL }, &heights);
        let tiles = good.tile(0);
        let mut file = good.write();
        let (picture, _) = all(&file, 1 << 16).unwrap();
        for bit in 0..8 * file.len() {
            file[bit / 8] ^= 1 << (bit % 8);
            match all(&file, 1 << 16) {
                Ok((other, read)) => {
                    // (A stored block begins with five bits that mean nothing.)
                    assert!(bit / 8 < tiles || read == heights, "a wrong bit in byte {}, which is in a tile", bit / 8);
                    assert!(read.iter().all(|height| (-12_000.0..=9_000.0).contains(height)));
                    others += u32::from(other != picture || read != heights);
                }
                Err(refused) => assert!(refused.at <= file.len(), "{refused}"),
            }
            file[bit / 8] ^= 1 << (bit % 8);
        }
        // Whatever is cut off, it is missed. (Behind the keys of the second file is what these point to, and
        // what nobody reads is not needed.)
        let needed = if noaa { tiles } else { good.numbers(34_736) };
        for end in 0..file.len() {
            assert_eq!(all(&file[..end], 1 << 16).map(|_| ()), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
            // If only the beginning was read, all has to be in it but the tiles. Nothing is wrong with the file.
            let elsewhere = Refused { at: end, why: Why::Unsupported("a picture that is not described at the beginning of its file") };
            let read = Picture::new(&file[..end], file.len() as u64, 1 << 16).map(|read| read == picture);
            assert_eq!(read, if end < needed { Err(elsewhere) } else { Ok(true) }, "{end} bytes of it");
        }
        // Everything at random.
        for _ in 0..20_000 {
            let mut file = file.clone();
            for _ in 0..1 + r.below(4) {
                let at = r.below(tiles as u64) as usize;
                file[at] = [r.next() as u8, 0, 1, 0xff][r.below(4) as usize];
            }
            let _ = all(&file, 1 << 16);
        }
    }
    assert!(others > 10, "one bit moves a picture: {others}");
}

/// Of the memory that the caller allows as much is taken as a tile needs, and it is used again.
#[test]
fn e2e_memory_for_a_picture_is_bounded_by_the_caller() {
    let mut r = Random(11);
    let shape = Shape { columns: 200, rows: 100, side: 32, ..SMALL };
    let heights: Vec<f32> = (0..shape.columns * shape.rows).map(|_| r.height()).collect();
    let good = File::new(&shape, &heights);
    let file = good.write();
    let measure = |file: &[u8], limit: usize| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        let picture = Picture::new(file, file.len() as u64, limit);
        (picture, all.allocs(), held.peak() as usize)
    };
    // Where 28 tiles are; one of them twice, as bytes and as heights, and as it is in the file.
    let (list, unpacked) = (28 * 8, 4 * 32 * 32);
    let limit = list + 2 * unpacked + (unpacked + 40 + 100);
    let (picture, times, peak) = measure(&file, limit);
    let picture = picture.unwrap();
    assert_eq!((times, peak), (1, list));
    let too_large = Refused { at: good.numbers(TILE_COLUMNS), why: Why::TooLarge };
    assert_eq!(measure(&file, limit - 1), (Err(too_large), 0, 0));
    let mut room = Room::default();
    let bytes = |tile: usize| &file[picture.range(tile).start as usize..picture.range(tile).end as usize];
    let (all, held) = (AllocScope::begin(), HeldScope::begin());
    picture.read(0, bytes(0), &mut room).unwrap();
    assert_eq!((all.allocs(), held.peak() as usize), (2, 2 * unpacked));
    let all = AllocScope::begin();
    for tile in 0..picture.tiles() {
        picture.read(tile, bytes(tile), &mut room).unwrap();
    }
    assert_eq!(all.allocs(), 0, "for tiles that follow");
    // Room for tiles that are a little larger is no more than these take.
    for (side, before) in [(48, 32), (64, 48)] {
        let larger = File::new(&Shape { side, ..shape }, &heights).write();
        let picture = Picture::new(&larger, larger.len() as u64, 1 << 16).unwrap();
        let held = HeldScope::begin();
        picture.read(0, &larger[picture.range(0).start as usize..picture.range(0).end as usize], &mut room).unwrap();
        assert_eq!(held.bytes(), 2 * 4 * i64::from(side * side - before * before));
    }
    // DEFLATE makes 1,032 bytes out of one at most. So 9,216 are in no fewer than 9.
    let few = |size: u32| {
        let file = File::new(&Shape { columns: 20, rows: 18, side: 48, ..shape }, &heights[..360]);
        let file = file.with(TILE_BYTES, U32, longs(&[size]));
        (Picture::new(&file.write(), file.write().len() as u64, 1 << 16).err(), file.at(TILE_BYTES) + 8)
    };
    let (refused, at) = few(8);
    assert_eq!(refused, Some(Refused { at, why: Why::Unsupported("a tile of a size that it should not have") }));
    assert_eq!(few(9).0, None);
    // Nothing because a number asks for it.
    let huge = |tag: u16, number: u32| good.with(tag, U32, longs(&[number]));
    for (name, file) in [
        ("columns", huge(COLUMNS, u32::MAX)),
        ("rows", huge(ROWS, u32::MAX)),
        ("both", huge(COLUMNS, u32::MAX).with(ROWS, U32, longs(&[u32::MAX]))),
        ("tiles", huge(TILE_COLUMNS, u32::MAX - 15).with(TILE_ROWS, U32, longs(&[u32::MAX - 15]))),
    ] {
        let refused = Refused { at: file.numbers(TILE_COLUMNS), why: Why::TooLarge };
        assert_eq!(measure(&file.write(), 1 << 20), (Err(refused), 0, 0), "{name}");
        let (picture, times, _) = measure(&file.write(), usize::MAX);
        assert!(picture.is_err() && times == 0, "{name}");
    }
    for tag in [TILES_AT, TILE_BYTES, KEYS, NOTES, NOTHING] {
        let mut file = file.clone();
        file[good.at(tag) + 4..good.at(tag) + 8].fill(0xff);
        let (picture, times, _) = measure(&file, usize::MAX);
        assert!(picture.is_err() && times <= 1, "{tag}");
    }
}

/// What WorldCover's files have in a cell, and which class that is here.
const NUMBERS: [(u8, u8); 12] =
    [(0, 0), (10, 1), (20, 2), (30, 3), (40, 4), (50, 5), (60, 6), (70, 7), (80, 8), (90, 9), (95, 10), (100, 11)];

/// A file as ESA writes WorldCover, with these numbers in its cells.
fn world_cover(shape: &Shape, numbers: &[u8]) -> File {
    let file = File::new(&Shape { noaa: false, ..*shape }, &vec![0.0; numbers.len()]);
    let (columns, rows, side) = (shape.columns as usize, shape.rows as usize, shape.side as usize);
    let across = columns.div_ceil(side);
    let tiles: Vec<Vec<u8>> = (0..across * rows.div_ceil(side))
        .map(|tile| {
            let (x, y) = (tile % across * side, tile / across * side);
            // Beyond the picture stands what is no class.
            let at = |i: usize| {
                if x + i % side < columns && y + i / side < rows { numbers[(y + i / side) * columns + x + i % side] } else { 255 }
            };
            zlib(&(0..side * side).map(at).collect::<Vec<u8>>())
        })
        .collect();
    let sizes: Vec<u32> = tiles.iter().map(|tile| tile.len() as u32).collect();
    let colours: Vec<u16> = (0..768).map(|i| i * 77).collect();
    let notes = b"<GDALMetadata>\n  <Item name=\"legend\">10  Tree cover\n</Item>\n</GDALMetadata>\n\0";
    let keys = [
        1, 1, 0, 7, 1024, 0, 1, 2, 1025, 0, 1, 1, 2048, 0, 1, 4326, 2049, 34_737, 7, 0, 2054, 0, 1, 9102, 2057, 34_736, 1, 1, 2059, 34_736,
        1, 0,
    ];
    let file = File { tiles, ..file };
    let file = file.with(TILE_BYTES, U32, longs(&sizes)).with(258, U16, words(&[8])).with(262, U16, words(&[3]));
    let file = file.with(317, U16, words(&[1])).with(339, U16, words(&[1])).with(320, U16, words(&colours));
    file.with(KEYS, U16, words(&keys)).with(NOTES, TEXT, notes.to_vec()).with(NOTHING, TEXT, b"0\0".to_vec())
}

/// All classes of a picture, row by row, or why they are not let in.
fn classes(file: &[u8], limit: usize) -> Result<(Classes, Vec<u8>), Refused> {
    let classes = Classes::new(file, file.len() as u64, limit)?;
    let picture = classes.picture();
    let mut all = vec![255; picture.columns as usize * picture.rows as usize];
    let across = picture.columns.div_ceil(picture.side) as usize;
    let mut room = Vec::new();
    for tile in 0..picture.tiles() {
        let range = picture.range(tile);
        let cells = classes.read(tile, &file[range.start as usize..range.end as usize], &mut room)?;
        let (left, top) = (tile % across * picture.side as usize, tile / across * picture.side as usize);
        let columns = (picture.columns as usize - left).min(picture.side as usize);
        for (row, line) in cells.chunks_exact(columns).enumerate() {
            all[(top + row) * picture.columns as usize + left..][..columns].copy_from_slice(line);
        }
    }
    Ok((classes, all))
}

#[test]
fn e2e_classes_come_out_as_they_went_in() {
    let mut r = Random(10);
    for _ in 0..200 {
        let (columns, rows, side) = (1 + r.below(70) as u32, 1 + r.below(70) as u32, 16 * (1 + r.below(3) as u32));
        let per_degree = [[1, 60, 1200, 12_000][r.below(4) as usize]; 2];
        let corner = [r.below(290) as i32 - 180, 90 - r.below(110) as i32];
        let shape = Shape { columns, rows, side, per_degree, corner, noaa: false };
        let cells: Vec<(u8, u8)> = (0..columns * rows).map(|_| NUMBERS[r.below(12) as usize]).collect();
        let file = world_cover(&shape, &cells.iter().map(|cell| cell.0).collect::<Vec<u8>>()).write();
        let (read, all) = classes(&file, 1 << 20).unwrap_or_else(|refused| panic!("{shape:?}: {refused}"));
        assert!(all.iter().eq(cells.iter().map(|cell| &cell.1)), "{shape:?}");
        // What is tied to a place is the corner of the first cell.
        assert_eq!(read.picture().first, [0, 1].map(|axis| 2 * corner[axis] * per_degree[axis] as i32 + [1, -1][axis]));
        // A reader of heights does not take them for heights, nor this one heights for classes.
        assert_eq!(Picture::new(&file, file.len() as u64, 1 << 20).unwrap_err().why, Why::Unsupported("a tag that is not known here"));
    }
}

#[test]
fn e2e_what_is_no_class_is_named() {
    let mut r = Random(11);
    let numbers: Vec<u8> = (0..SMALL.columns * SMALL.rows).map(|_| NUMBERS[r.below(12) as usize].0).collect();
    let good = world_cover(&SMALL, &numbers);
    let refused = |file: &[u8]| classes(file, 1 << 16).map(|(classes, _)| classes).unwrap_err();
    assert!(classes(&good.write(), 1 << 16).is_ok());
    // Without a table of colours, or without a number for nothing, all is there.
    assert!(classes(&good.without(320).without(NOTHING).write(), 1 << 16).is_ok());
    let no_bytes = Why::Unsupported("classes that are not one byte each");
    for (tag, value, why) in [
        (258, 16, no_bytes),
        (339, 2, no_bytes),
        (317, 2, Why::Unsupported("classes that are told by the one before")),
        (259, 5, Why::Unsupported("another compression than DEFLATE")),
        (277, 3, Why::Unsupported("more than one number in a cell")),
    ] {
        let file = good.with(tag, U16, words(&[value]));
        assert_eq!(refused(&file.write()), Refused { at: file.numbers(tag), why }, "{tag}");
    }
    let heights = File::new(&SMALL, &vec![1.0; numbers.len()]);
    assert_eq!(refused(&heights.write()), Refused { at: heights.numbers(258), why: no_bytes });

    // Every number that is no class, wherever it is. (The last tile has only a part of its cells in the picture.)
    for number in (0..=255).filter(|number| NUMBERS.iter().all(|known| known.0 != *number)) {
        let (mut other, at) = (numbers.clone(), r.below(numbers.len() as u64) as usize);
        other[at] = number;
        let file = world_cover(&SMALL, &other);
        let tile = at / 20 / 16 * 2 + at % 20 / 16;
        assert_eq!(refused(&file.write()), Refused { at: file.tile(tile), why: Why::Unsupported("a class that is not known here") });
    }
    // Another size than a tile has, and damage.
    let mut file = good.clone();
    file.tiles[1] = zlib(&[10; 255]);
    let file = file.with(TILE_BYTES, U32, longs(&file.tiles.iter().map(|tile| tile.len() as u32).collect::<Vec<u32>>()));
    assert_eq!(refused(&file.write()), Refused { at: file.tile(1), why: Why::Malformed("a tile of another size than it says") });
    let mut damaged = good.write();
    let last = damaged.len() - 100;
    damaged[last] ^= 1;
    assert!(classes(&damaged, 1 << 16).is_err());
    // A tile and the list of tiles have to fit in what may be taken.
    let needed = 4 * 8 + 2 * 256 + 256 + 2 + 100;
    assert!(classes(&good.write(), needed).is_ok());
    assert_eq!(refused_with(&good.write(), needed - 1), Why::TooLarge);
}

fn refused_with(file: &[u8], limit: usize) -> Why {
    classes(file, limit).unwrap_err().why
}
