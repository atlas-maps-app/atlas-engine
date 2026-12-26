//! Surveys of the ground in metres, and the geoid, out of TIFF files that are written here after the book (TIFF 6.0, its technical note
//! 3, OGC GeoTIFF 1.1, and for BigTIFF the notes of libtiff), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::tiff::{Geoid, Picture, Plane, Room, Survey};
use atlas_gate::{Refused, Why};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use std::collections::HashMap;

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
    /// Any height that is let in, with all the bits that a float has, or that there is none.
    fn height(&mut self) -> f32 {
        if self.below(9) == 0 { NONE } else { (self.below(21_000 << 20) as f64 / f64::from(1 << 20) - 12_000.0) as f32 }
    }
}

/// What stands where there is no height.
const NONE: f32 = -9999.0;

// Kinds of numbers in a TIFF file.
const TEXT: u16 = 2;
const U16: u16 = 3;
const U32: u16 = 4;
const F64: u16 = 12;
const U64: u16 = 16;

// Tags that this test speaks about.
const COLUMNS: u16 = 256;
const ROWS: u16 = 257;
const PREDICTOR: u16 = 317;
const TILE_COLUMNS: u16 = 322;
const TILE_ROWS: u16 = 323;
const TILES_AT: u16 = 324;
const TILE_BYTES: u16 = 325;
const SCALE: u16 = 33_550;
const TIE: u16 = 33_922;
const KEYS: u16 = 34_735;
const NOTES: u16 = 42_112;
const NOTHING: u16 = 42_113;

/// Which survey it is, and where.
#[derive(Clone, Copy, Debug)]
struct Shape {
    columns: u32,
    rows: u32,
    side: u32,
    cell: f64,
    corner: [f64; 2],
    /// As the Polar Geospatial Center writes ArcticDEM. Else as swisstopo writes swissALTI3D.
    arctic: bool,
}

const SMALL: [Shape; 2] = [
    Shape { columns: 20, rows: 18, side: 16, cell: 2.0, corner: [2_615_000.0, 1_091_000.0], arctic: false },
    Shape { columns: 20, rows: 18, side: 16, cell: 2.0, corner: [2_049_900.0, -1_249_900.0], arctic: true },
];

/// A tag, the kind of its numbers, and their bytes.
type Tag = (u16, u16, Vec<u8>);

/// A file before it is written.
#[derive(Clone)]
struct File {
    /// For more than 4 GB: places and counts have eight bytes.
    large: bool,
    tags: Vec<Tag>,
    tiles: Vec<Vec<u8>>,
}

fn words(numbers: &[u16]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn longs(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn places(numbers: &[u64]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn floats(numbers: &[f64]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// Numbers of 9 to 12 bits, the highest bit first.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: u64,
    bits: u32,
}

impl Bits {
    fn put(&mut self, number: usize, width: u32) {
        self.held = (self.held << width) | number as u64;
        self.bits += width;
        while self.bits >= 8 {
            self.bits -= 8;
            self.out.push((self.held >> self.bits) as u8);
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.put(0, 8 - self.bits);
        }
        self.out
    }
}

const CLEAR: usize = 256;
const END: usize = 257;

/// How many bits a number has that comes after so many others behind a CLEAR: with the 254th of them the reader knows the text 510, and
/// so on.
fn width(others: usize) -> u32 {
    match others {
        0..254 => 9,
        254..766 => 10,
        766..1790 => 11,
        _ => 12,
    }
}

/// LZW after the book (TIFF 6.0, section 13), but that the list of texts is cleared after so many numbers. The book does it after 3,837.
fn lzw(bytes: &[u8], cleared: usize) -> Vec<u8> {
    let mut out = Bits::default();
    out.put(CLEAR, 9);
    let mut texts: HashMap<(usize, u8), usize> = HashMap::new();
    let (mut told, mut own) = (0, None::<usize>);
    for byte in bytes {
        let Some(text) = own else {
            own = Some(usize::from(*byte));
            continue;
        };
        if let Some(longer) = texts.get(&(text, *byte)) {
            own = Some(*longer);
            continue;
        }
        out.put(text, width(told));
        texts.insert((text, *byte), 258 + told);
        told += 1;
        if told == cleared {
            out.put(CLEAR, width(told));
            texts.clear();
            told = 0;
        }
        own = Some(usize::from(*byte));
    }
    if let Some(text) = own {
        out.put(text, width(told));
        told += 1;
    }
    out.put(END, width(told));
    out.finish()
}

const AS_THE_BOOK_SAYS: usize = 3837;

/// The bytes of a tile's heights: each with its lowest first, or predicted (technical note 3), row by row: the highest bytes of all of
/// its numbers, then the next ones, and of all that how much each is more than the one before.
fn bytes_of(arctic: bool, side: usize, heights: &[f32]) -> Vec<u8> {
    if !arctic {
        return heights.iter().flat_map(|height| height.to_le_bytes()).collect();
    }
    let mut out = Vec::new();
    for row in heights.chunks(side) {
        let planes: Vec<u8> = (0..4).flat_map(|plane| row.iter().map(move |height| height.to_bits().to_be_bytes()[plane])).collect();
        out.push(planes[0]);
        out.extend(planes.windows(2).map(|two| two[1].wrapping_sub(two[0])));
    }
    out
}

/// The heights of a tile, out of those of the survey. Beyond that stands what no reader may take for a height.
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
        let Shape { columns, rows, side, cell, corner, arctic } = *shape;
        assert_eq!(heights.len() as u32, columns * rows);
        let count = columns.div_ceil(side) * rows.div_ceil(side);
        let of_tile = |at| lzw(&bytes_of(arctic, side as usize, &tile(shape, heights, at)), AS_THE_BOOK_SAYS);
        let tiles: Vec<Vec<u8>> = (0..count as usize).map(of_tile).collect();
        let sizes: Vec<u32> = tiles.iter().map(|tile| tile.len() as u32).collect();
        let (named, plane) = if arctic { ([49, 7, 49], 3413) } else { ([15, 8, 15], 2056) };
        let name: &[u8] = if arctic { b"WGS 84 / NSIDC Sea Ice Polar Stereographic North|WGS 84|\0" } else { b"CH1903+ / LV95|CH1903+|\0" };
        let keys = [
            [1, 1, u16::from(!arctic), 7, 1024, 0, 1, 1, 1025, 0, 1, 1, 1026, 34_737, named[0], 0],
            [2049, 34_737, named[1], named[2], 2054, 0, 1, 9102, 3072, 0, 1, plane, 3076, 0, 1, 9001],
        ];
        let mut tags: Vec<Tag> = vec![
            (COLUMNS, U16, words(&[columns as u16])),
            (ROWS, U16, words(&[rows as u16])),
            (258, U16, words(&[32])),
            (259, U16, words(&[5])),
            (262, U16, words(&[1])),
            (277, U16, words(&[1])),
            (284, U16, words(&[1])),
            (PREDICTOR, U16, words(&[if arctic { 3 } else { 1 }])),
            (TILE_COLUMNS, U16, words(&[side as u16])),
            (TILE_ROWS, U16, words(&[side as u16])),
            if arctic { (TILES_AT, U64, vec![0; 8 * count as usize]) } else { (TILES_AT, U32, vec![0; 4 * count as usize]) },
            (TILE_BYTES, U32, longs(&sizes)),
            (339, U16, words(&[3])),
            (SCALE, F64, floats(&[cell, cell, 0.0])),
            (TIE, F64, floats(&[0.0, 0.0, 0.0, corner[0], corner[1], 0.0])),
            (KEYS, U16, words(&keys.concat())),
            (34_737, TEXT, name.to_vec()),
        ];
        if !arctic {
            let notes = "<GDALMetadata>\n  <Item name=\"STATISTICS_EXCLUDEDVALUES\" sample=\"0\">-9999</Item>\n  \
                         <Item name=\"UNITTYPE\" sample=\"0\" role=\"unittype\">metre</Item>\n</GDALMetadata>\n\0";
            tags.push((NOTES, TEXT, notes.as_bytes().to_vec()));
        }
        tags.push((NOTHING, TEXT, b"-9999\0".to_vec()));
        Self { large: arctic, tags, tiles }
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

    /// With another tile, and what is said about its size.
    fn with_tile(&self, tile: usize, bytes: Vec<u8>) -> Self {
        let mut other = self.clone();
        other.tiles[tile] = bytes;
        let sizes: Vec<u32> = other.tiles.iter().map(|tile| tile.len() as u32).collect();
        other.with(TILE_BYTES, U32, longs(&sizes))
    }

    fn index(&self, tag: u16) -> usize {
        self.tags.iter().position(|one| one.0 == tag).unwrap()
    }

    /// Bytes before the tags, those of a tag, and how many a tag has room for.
    fn head(&self) -> usize {
        if self.large { 16 + 8 } else { 8 + 2 }
    }
    fn entry(&self) -> usize {
        if self.large { 20 } else { 12 }
    }
    fn room(&self) -> usize {
        if self.large { 8 } else { 4 }
    }

    /// Where in the file a tag stands.
    fn at(&self, tag: u16) -> usize {
        self.head() + self.entry() * self.index(tag)
    }

    /// Where its tags end.
    fn end(&self) -> usize {
        self.head() + self.entry() * self.tags.len() + self.room()
    }

    /// Where the numbers of a tag are: with it if there is room for them, else behind all tags.
    fn numbers(&self, tag: u16) -> usize {
        let index = self.index(tag);
        let elsewhere = |tag: &&Tag| tag.2.len() > self.room();
        if elsewhere(&&self.tags[index]) {
            self.end() + self.tags[..index].iter().filter(elsewhere).map(|tag| tag.2.len()).sum::<usize>()
        } else {
            self.at(tag) + self.entry() - self.room()
        }
    }

    /// Where a tile is.
    fn tile(&self, tile: usize) -> usize {
        let numbers: usize = self.tags.iter().map(|tag| tag.2.len()).filter(|long| *long > self.room()).sum();
        self.end() + numbers + self.tiles[..tile].iter().map(Vec::len).sum::<usize>()
    }

    fn number(&self, number: usize) -> Vec<u8> {
        if self.large { (number as u64).to_le_bytes().to_vec() } else { (number as u32).to_le_bytes().to_vec() }
    }

    fn write(&self) -> Vec<u8> {
        let mut file = self.clone();
        let at: Vec<u64> = (0..self.tiles.len()).map(|tile| self.tile(tile) as u64).collect();
        for (tag, kind, bytes) in &mut file.tags {
            // (Whoever has said something about them has said it.)
            if *tag == TILES_AT && bytes.iter().all(|byte| *byte == 0) {
                *bytes = if *kind == U64 { places(&at) } else { longs(&at.iter().map(|at| *at as u32).collect::<Vec<u32>>()) };
            }
        }
        let mut out = if self.large { b"II+\0\x08\0\0\0\x10\0\0\0\0\0\0\0".to_vec() } else { b"II*\0\x08\0\0\0".to_vec() };
        out.extend(if self.large { places(&[self.tags.len() as u64]) } else { words(&[self.tags.len() as u16]) });
        for (tag, kind, bytes) in &file.tags {
            let long = match *kind {
                TEXT => 1,
                U16 => 2,
                U32 => 4,
                _ => 8,
            };
            out.extend(words(&[*tag, *kind]));
            out.extend(self.number(bytes.len() / long));
            if bytes.len() > self.room() {
                out.extend(self.number(self.numbers(*tag)));
            } else {
                out.extend(bytes);
                out.extend(vec![0; self.room() - bytes.len()]);
            }
        }
        // No other picture behind it.
        out.extend(self.number(0));
        for bytes in file.tags.iter().map(|tag| &tag.2).filter(|bytes| bytes.len() > self.room()).chain(&self.tiles) {
            out.extend(bytes);
        }
        out
    }
}

/// A file with more pictures behind the first. Of each only the tags are there, none of which has more than four bytes.
fn followed(file: &File, others: &[&[Tag]]) -> Vec<u8> {
    let mut out = file.write();
    let room = file.room();
    let mut link = file.end() - room;
    for tags in others {
        let at = out.len();
        out[link..link + room].copy_from_slice(&file.number(at));
        out.extend(if file.large { places(&[tags.len() as u64]) } else { words(&[tags.len() as u16]) });
        for (tag, kind, bytes) in *tags {
            out.extend(words(&[*tag, *kind]));
            out.extend(file.number(1));
            out.extend(bytes);
            out.resize(out.len() + room - bytes.len(), 0);
        }
        link = out.len();
        out.extend(file.number(0));
    }
    out
}

/// All cells of a survey, row by row, or why they are not let in.
fn all(file: &[u8], limit: usize) -> Result<(Survey, Vec<Option<f32>>), Refused> {
    let survey = Survey::new(file, file.len() as u64, limit)?;
    let mut heights = vec![None; survey.columns as usize * survey.rows as usize];
    let mut room = Room::default();
    for tile in 0..survey.tiles() {
        let range = survey.range(tile);
        let cells = survey.read(tile, &file[range.start as usize..range.end as usize], &mut room)?;
        let of_tile: Vec<Option<f32>> = cells.heights().collect();
        for (row, line) in of_tile.chunks_exact(cells.columns as usize).enumerate() {
            let at = (cells.row as usize + row) * survey.columns as usize + cells.column as usize;
            for (there, height) in heights[at..at + line.len()].iter_mut().zip(line) {
                assert_eq!(there.replace(*height), None, "tile {tile} brings a cell again");
            }
        }
    }
    Ok((survey, heights.into_iter().map(|height| height.expect("a cell that no tile has")).collect()))
}

/// What has to come out of these numbers.
fn meant(heights: &[f32]) -> Vec<Option<f32>> {
    heights.iter().map(|height| if *height == NONE { None } else { Some(*height) }).collect()
}

#[test]
fn e2e_a_survey_comes_out_as_it_went_in() {
    let mut r = Random(2026);
    let (mut tiles, mut without) = (0, 0);
    for n in 0..300 {
        let (columns, rows, side) = (1 + r.below(70) as u32, 1 + r.below(70) as u32, 16 * (1 + r.below(3) as u32));
        let (arctic, cell) = (n % 2 == 0, [0.5, 1.0, 2.0, 10.0, 32.0, 100.0][r.below(6) as usize]);
        let whole = |r: &mut Random, from: f64, to: f64| (from / cell).ceil() * cell + cell * r.below(((to - from) / cell) as u64) as f64;
        let corner = if arctic {
            [whole(&mut r, -4_000_000.0, 3_992_000.0), whole(&mut r, -3_992_000.0, 4_000_000.0)]
        } else {
            [whole(&mut r, 2_480_000.0, 2_832_000.0), whole(&mut r, 1_078_000.0, 1_300_000.0)]
        };
        let shape = Shape { columns, rows, side, cell, corner, arctic };
        let heights: Vec<f32> = (0..columns * rows).map(|_| r.height()).collect();
        let file = File::new(&shape, &heights).write();
        let (survey, read) = all(&file, 1 << 20).unwrap_or_else(|refused| panic!("{shape:?}: {refused}"));
        assert_eq!((survey.columns, survey.rows, survey.side, survey.cell, survey.corner), (columns, rows, side, cell, corner));
        assert_eq!(survey.plane, if arctic { Plane::Arctic } else { Plane::Swiss });
        assert_eq!(survey.tiles() as u32, columns.div_ceil(side) * rows.div_ceil(side));
        assert_eq!(read, meant(&heights), "{shape:?}");
        // Neither is a picture in degrees, and says so.
        let why = Why::Unsupported(if arctic { "a file for more than 4 GB" } else { "another compression than DEFLATE" });
        assert_eq!(Picture::new(&file, file.len() as u64, 1 << 20).map(|_| ()).unwrap_err().why, why);
        tiles += survey.tiles();
        without += read.iter().filter(|height| height.is_none()).count();
    }
    assert!(tiles > 1000 && without > 10_000, "{tiles} tiles, {without} cells without a height");
}

/// A file may have its places in 32 or in 64 bits, whoever wrote it, and its bytes may be predicted or not.
#[test]
fn e2e_a_survey_can_be_written_in_other_ways() {
    let mut r = Random(4);
    for shape in SMALL {
        let heights: Vec<f32> = (0..shape.columns * shape.rows).map(|_| r.height()).collect();
        let good = File::new(&shape, &heights);
        // The other predictor, with the tiles that go with it.
        let other = File::new(&Shape { arctic: !shape.arctic, ..shape }, &heights);
        let file = File { tiles: other.tiles.clone(), ..good.clone() };
        let sizes: Vec<u32> = file.tiles.iter().map(|tile| tile.len() as u32).collect();
        let file = file.with(TILE_BYTES, U32, longs(&sizes)).with(PREDICTOR, U16, words(&[if shape.arctic { 1 } else { 3 }]));
        assert_eq!(all(&file.write(), 1 << 16).unwrap().1, meant(&heights));
        // In a file for more than 4 GB each of both lists is of one kind or the other. In no other one.
        let sizes: Vec<u64> = good.tiles.iter().map(|tile| tile.len() as u64).collect();
        let [long, short] = [good.with(TILE_BYTES, U64, places(&sizes)), good.with(TILES_AT, U32, vec![0; 16])];
        if shape.arctic {
            assert_eq!(all(&long.write(), 1 << 16).unwrap().1, meant(&heights));
            assert_eq!(all(&short.write(), 1 << 16).unwrap().1, meant(&heights));
        } else {
            let refused = Refused { at: long.at(TILE_BYTES) + 2, why: Why::Unsupported("another kind of number") };
            assert_eq!(all(&long.write(), 1 << 16).map(|_| ()), Err(refused));
        }
        // The list of texts may be cleared at any time, and as late as it can be.
        for cleared in [1, 2, 100, 253, 254, 255, 766, 767, 1790, 1791, 3836, 3838] {
            let file = (0..4).fold(good.clone(), |file, at| {
                let of_tile = bytes_of(shape.arctic, 16, &tile(&shape, &heights, at));
                file.with_tile(at, lzw(&of_tile, cleared))
            });
            // (No byte takes more than 12 bits if whoever packs is not careless. Here it would be 18, and 13.5.)
            let read = all(&file.write(), 1 << 16);
            if cleared > 2 {
                assert_eq!(read.unwrap().1, meant(&heights), "{cleared}");
            } else {
                assert_eq!(read.unwrap_err().why, Why::Unsupported("a tile of a size that it should not have"));
            }
        }
    }
}

/// Places beyond 4 GB are what they are, without a file of that size.
#[test]
fn e2e_a_survey_may_have_more_than_4_gb() {
    let heights = vec![5.0; 360];
    let good = File::new(&SMALL[1], &heights);
    let sizes: Vec<u64> = good.tiles.iter().map(|tile| tile.len() as u64).collect();
    let at = [5 << 32, 1000, 7 << 40, (5 << 32) + 1000];
    let file = good.with(TILES_AT, U64, places(&at));
    let head = file.write();
    let size = (7 << 40) + sizes[2];
    let survey = Survey::new(&head, size, 1 << 16).unwrap();
    for (tile, (at, long)) in at.into_iter().zip(sizes).enumerate() {
        assert_eq!(survey.range(tile), at..at + long);
    }
    let refused = Survey::new(&head, size - 1, 1 << 16).map(|_| ()).unwrap_err();
    assert_eq!((refused.why, refused.at), (Why::Truncated, size as usize - 1));
    // A tile beyond all numbers does not come back at the beginning.
    let file = good.with(TILES_AT, U64, places(&[u64::MAX - 5, 1000, 1000, 1000]));
    assert_eq!(Survey::new(&file.write(), size, 1 << 16).map(|_| ()).unwrap_err().why, Why::Truncated);
}

#[test]
fn e2e_every_broken_rule_of_a_survey_is_named() {
    let mut r = Random(1);
    let heights: Vec<f32> = (0..360).map(|_| r.height()).collect();
    let (bad, not) = (Why::Malformed, Why::Unsupported);
    let refused = |file: &[u8]| all(file, 1 << 16).map(|(survey, _)| survey).unwrap_err();
    for shape in SMALL {
        let good = File::new(&shape, &heights);
        assert_eq!(all(&good.write(), 1 << 16).unwrap().1, meant(&heights));

        // The first bytes.
        let start = |bytes: &[u8]| {
            let mut file = good.write();
            file[..bytes.len()].copy_from_slice(bytes);
            refused(&file)
        };
        assert_eq!(start(b"MM\0*"), Refused { at: 0, why: not("numbers whose highest byte is first") });
        assert_eq!(start(b"PK\x03\x04"), Refused { at: 0, why: bad("something else than a TIFF file") });
        let other = Refused { at: 4, why: bad("places in the file of another size than 8 bytes") };
        for size in [b"II+\0\x04\0\0\0", b"II+\0\x08\0\x01\0", b"II+\0\x10\0\0\0"] {
            assert_eq!(start(size), other);
        }

        // The tags. All that are needed are missed, and what nobody knows is not passed over.
        for tag in [256, 257, 258, 259, 277, 284, 317, 322, 323, 324, 325, 339, SCALE, TIE, KEYS, NOTHING] {
            let file = good.without(tag);
            assert_eq!(refused(&file.write()), Refused { at: file.end(), why: Why::Missing }, "without {tag}");
        }
        for tag in [254, 273, 274, 282, 283, 296, 305, 320, 330, 338, 347, 34_264, 65_000] {
            let file = good.with(tag, U16, words(&[1]));
            assert_eq!(refused(&file.write()), Refused { at: file.at(tag), why: not("a tag that is not known here") }, "{tag}");
        }
        let mut twice = good.clone();
        twice.tags.insert(1, twice.tags[0].clone());
        assert_eq!(refused(&twice.write()), Refused { at: good.head() + good.entry(), why: bad("tags that are not in order") });
        let many = (1000..1041).fold(good.clone(), |file, tag| file.with(tag, U16, words(&[1])));
        assert_eq!(
            refused(&many.write()),
            Refused { at: good.head() - if good.large { 8 } else { 2 }, why: not("more tags than are known here") }
        );
        for kind in [0, 1, 5, 13, 17, 18, 0xffff] {
            let file = good.with(COLUMNS, kind, vec![20, 0, 0, 0]);
            assert_eq!(refused(&file.write()), Refused { at: file.at(COLUMNS) + 2, why: not("another kind of number") }, "{kind}");
        }
        for (tag, count) in [(TILES_AT, 3), (TILES_AT, 5), (TILE_BYTES, 3), (TILE_BYTES, 5)] {
            let file = good.with(tag, U32, longs(&vec![1000; count]));
            let why = bad("another count of numbers than there should be");
            assert_eq!(refused(&file.write()), Refused { at: file.at(tag) + 4, why }, "{tag}");
        }

        // What they say.
        let no_floats = not("heights that are not 32-bit floats");
        for (tag, value, why) in [
            (258, 16, no_floats),
            (258, 64, no_floats),
            (259, 1, not("another compression than LZW")),
            (259, 8, not("another compression than LZW")),
            (277, 2, not("more than one number in a cell")),
            (284, 2, not("more than one number in a cell")),
            (PREDICTOR, 0, not("another predictor than none and the one for floats")),
            (PREDICTOR, 2, not("another predictor than none and the one for floats")),
            (PREDICTOR, 4, not("another predictor than none and the one for floats")),
            (339, 1, no_floats),
            (COLUMNS, 0, bad("a picture without cells")),
            (TILE_COLUMNS, 8, not("tiles that are not square")),
            (TILE_COLUMNS, 32, not("tiles that are not square")),
        ] {
            let file = good.with(tag, U16, words(&[value]));
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(tag), why }, "{tag}: {value}");
        }

        // Further pictures.
        let [copy, mask]: [[Tag; 1]; 2] = [[(254, U32, longs(&[1]))], [(254, U32, longs(&[4]))]];
        assert_eq!(all(&followed(&good, &[&copy, &copy]), 1 << 16).unwrap().1, meant(&heights));
        let (end, head) = (good.write().len(), if good.large { 8 } else { 2 });
        let there = end + head + good.entry() - good.room();
        let why = not("a further picture that is no smaller copy");
        assert_eq!(refused(&followed(&good, &[&mask])), Refused { at: there, why });
        let one = head + good.entry() + good.room();
        assert_eq!(refused(&followed(&good, &[&copy, &mask])), Refused { at: there + one, why });
        let mut file = followed(&good, &[&copy]);
        let link = file.len() - good.room();
        file[link..].copy_from_slice(&good.number(end));
        assert_eq!(refused(&file), Refused { at: link, why: not("pictures that are not described one after the other") });

        // Tiles. One has 1,024 bytes unpacked, and may have 1,636 as it is in the file.
        let sizes: Vec<u32> = good.tiles.iter().map(|tile| tile.len() as u32).collect();
        for size in [0, 1637, u32::MAX] {
            let file = good.with(TILE_BYTES, U32, longs(&[sizes[0], sizes[1], size, sizes[3]]));
            let why = not("a tile of a size that it should not have");
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(TILE_BYTES) + 8, why }, "{size} bytes");
        }
        let file = good.with(TILE_BYTES, U32, longs(&[sizes[0], sizes[1], sizes[2], sizes[3] + 1])).write();
        assert_eq!(refused(&file), Refused { at: file.len(), why: Why::Truncated });

        // Cells, which are as long as wide, and so many halves of a metre.
        let why = not("cells that are not square, or not so many halves of a metre wide");
        for [across, up] in
            [[2.0, 2.5], [2.0, -2.0], [-2.0; 2], [0.0; 2], [0.25; 2], [2.0001; 2], [100.5; 2], [f64::NAN; 2], [f64::INFINITY; 2]]
        {
            let file = good.with(SCALE, F64, floats(&[across, up, 0.0]));
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(SCALE), why }, "{across} {up}");
        }
        for times in [0.01, 0.3048, -1.0, f64::NAN] {
            let file = good.with(SCALE, F64, floats(&[2.0, 2.0, times]));
            let why = not("numbers that are not the heights themselves");
            assert_eq!(refused(&file.write()), Refused { at: file.numbers(SCALE) + 16, why }, "{times}");
        }

        // Where it is: on the plane, all of it, and beginning with a whole cell.
        let [[left, right], [below, above]] = if shape.arctic { [[-4e6, 4e6], [-4e6, 4e6]] } else { [[2.48e6, 2.84e6], [1.07e6, 1.3e6]] };
        let tied = |tie: [f64; 6]| {
            let file = good.with(TIE, F64, floats(&tie));
            (all(&file.write(), 1 << 16).map(|(survey, _)| survey.corner), file.numbers(TIE))
        };
        // (It is 40 m wide and 36 m high.)
        for corner in [[left, above], [right - 40.0, above], [left, below + 36.0]] {
            assert_eq!(tied([0.0, 0.0, 0.0, corner[0], corner[1], 0.0]).0, Ok(corner));
        }
        for corner in [
            [left - 2.0, above],
            [right - 38.0, above],
            [left, above + 2.0],
            [left, below + 34.0],
            [f64::NAN, above],
            [left, f64::NAN],
            [f64::INFINITY, above],
            [left, f64::NEG_INFINITY],
        ] {
            let (read, at) = tied([0.0, 0.0, 0.0, corner[0], corner[1], 0.0]);
            assert_eq!(read, Err(Refused { at, why: bad("a survey that is not where its plane is") }), "{corner:?}");
        }
        for corner in [[left + 1.0, above], [left, above - 1.5], [left + 1e-6, above]] {
            let (read, at) = tied([0.0, 0.0, 0.0, corner[0], corner[1], 0.0]);
            assert_eq!(read, Err(Refused { at, why: not("cells that do not begin with a whole one") }), "{corner:?}");
        }
        for i in [0, 1, 2, 5] {
            let mut tie = [0.0, 0.0, 0.0, left, above, 0.0];
            tie[i] = 0.5;
            let (read, at) = tied(tie);
            let why = not("a picture that is not tied to the Earth at its first corner");
            assert_eq!(read, Err(Refused { at, why }), "{tie:?}");
        }

        // In which plane it is.
        let with = |numbers: &[u16]| good.with(KEYS, U16, words(numbers));
        let needed = [[1024, 0, 1, 1], [1025, 0, 1, 1], [3072, 0, 1, if shape.arctic { 3413 } else { 2056 }], [3076, 0, 1, 9001]];
        let at = with(&[&[1, 1, 0, 4], needed.concat().as_slice()].concat()).numbers(KEYS);
        let keys =
            |numbers: &[[u16; 4]]| all(&with(&[&[1, 1, 0, numbers.len() as u16], numbers.concat().as_slice()].concat()).write(), 1 << 16);
        assert_eq!(keys(&needed).unwrap().1, meant(&heights));
        for missing in 0..4 {
            let three: Vec<[u16; 4]> = needed.iter().enumerate().filter(|(i, _)| *i != missing).map(|(_, key)| *key).collect();
            assert_eq!(keys(&three).map(|_| ()), Err(Refused { at, why: Why::Missing }), "{missing}");
        }
        let other = not("places that are not metres in a plane that is known here, or heights that are not those of whole cells");
        for (i, key) in [
            (0, [1024, 0, 1, 2]),
            (0, [1024, 0, 1, 3]),
            // A height of the cell's centre.
            (1, [1025, 0, 1, 2]),
            // The old Swiss plane, Germany's, the Antarctic's, and one that is described by other keys.
            (2, [3072, 0, 1, 21_781]),
            (2, [3072, 0, 1, 25_832]),
            (2, [3072, 0, 1, 3031]),
            (2, [3072, 0, 1, 32_767]),
            (2, [3072, 34_737, 1, needed[2][3]]),
            (3, [3076, 0, 1, 9002]),
        ] {
            let mut keys_of_one = needed;
            keys_of_one[i] = key;
            assert_eq!(keys(&keys_of_one).map(|_| ()), Err(Refused { at: at + 8 * (i + 1), why: other }), "{key:?}");
        }
        // What nobody has seen in such a file: degrees, another projection's numbers, and what heights are over.
        for (i, key) in
            [(2, [2048, 0, 1, 4326]), (3, [3075, 0, 1, 15]), (4, [3080, 0, 1, 1]), (4, [4096, 0, 1, 3855]), (4, [4099, 0, 1, 9001])]
        {
            let mut five = needed.to_vec();
            five.insert(i, key);
            let why = not("a key that is not known here");
            assert_eq!(keys(&five).map(|_| ()), Err(Refused { at: at + 8 * (i + 1), why }), "{key:?}");
        }

        // Notes that say what the numbers are: only that they are metres.
        for (item, right) in [
            ("role=\"unittype\">metre<", true),
            ("role=\"unittype\">foot<", false),
            ("role=\"scale\">0.1<", false),
            ("role=\"offset\">100<", false),
            ("role=\"unittype\">metre< role=\"scale\">1<", false),
            ("role=\"unittype\">metre< role=\"unittype\">metre<", false),
        ] {
            let file = good.with(NOTES, TEXT, format!("<GDALMetadata>\n<Item sample=\"0\" {item}/Item>\n</GDALMetadata>\n\0").into_bytes());
            let why = not("numbers that are not the heights themselves");
            let read = all(&file.write(), 1 << 16).map(|(_, read)| read);
            assert_eq!(read, if right { Ok(meant(&heights)) } else { Err(Refused { at: file.numbers(NOTES), why }) }, "{item}");
        }
    }
}

/// A cell has a height, or it says that it has none. Everything else is refused, with all of its tile.
#[test]
fn e2e_a_cell_of_a_survey_has_a_height_or_says_that_it_has_none() {
    let mut r = Random(3);
    for shape in SMALL {
        let heights: Vec<f32> = (0..360).map(|_| r.height()).collect();
        for (height, why) in [
            (-9999.001, None),
            (-32_768.0, Some("a height that no ground has")),
            (-12_000.001, Some("a height that no ground has")),
            (9_000.001, Some("a height that no ground has")),
            (f32::NAN, Some("a height that is no number")),
            (f32::INFINITY, Some("a height that is no number")),
        ] {
            for (at, tile) in [(0, 0), (15 * 20 + 15, 0), (15 * 20 + 16, 1), (17 * 20, 2), (17 * 20 + 19, 3)] {
                let mut heights = heights.clone();
                heights[at] = height;
                let file = File::new(&shape, &heights);
                let read = all(&file.write(), 1 << 16).map(|(_, read)| read);
                let right = why.map_or(Ok(meant(&heights)), |why| Err(Refused { at: file.tile(tile), why: Why::Malformed(why) }));
                assert_eq!(read, right, "{height} in cell {at}");
            }
        }
        // Another mark, also one that could be a height, and one that could be none.
        for mark in ["-32767", "5.25", "0", "-3.4028234663852886e+38"] {
            let Ok(number) = mark.parse::<f32>() else { panic!("{mark}") };
            let mut other = heights.clone();
            other[7] = number;
            let file = File::new(&shape, &other).with(NOTHING, TEXT, [mark.as_bytes(), b"\0"].concat());
            let read = all(&file.write(), 1 << 16);
            if mark.contains('e') {
                let why = Why::Unsupported("a mark for nothing that is no number");
                assert_eq!(read.map(|_| ()), Err(Refused { at: file.numbers(NOTHING), why }));
            } else {
                let (_, read) = read.unwrap();
                assert!(read.iter().zip(&other).all(|(read, own)| *read == (*own != number).then_some(*own)), "{mark}");
            }
        }
    }
}

/// What macOS's own tiffutil has packed (`tests/data/ask_lzw.py`) comes out as it was.
#[test]
fn e2e_what_another_program_packed_as_lzw_comes_back() {
    let text = include_str!("data/lzw.txt");
    let packed = text.lines().nth(1).unwrap();
    let packed: Vec<u8> = (0..packed.len() / 2).map(|i| u8::from_str_radix(&packed[2 * i..2 * i + 2], 16).unwrap()).collect();
    // The formula of that script.
    let mut x = 1u64;
    let heights: Vec<f32> = (0..4096u64)
        .map(|i| {
            x = (x * 1_103_515_245 + 12_345) & 0x7fff_ffff;
            if i < 2560 { ((i * i) >> 9) as f32 / 8.0 + ((x >> 16) & 1023) as f32 / 64.0 } else { 100.0 * (i >> 8) as f32 }
        })
        .collect();
    let shape = Shape { columns: 64, rows: 64, side: 64, ..SMALL[0] };
    // (Once in it the list of texts was full.)
    assert!(packed.len() > 6000, "{} bytes", packed.len());
    let file = File::new(&shape, &[0.0; 4096]).with_tile(0, packed);
    assert_eq!(all(&file.write(), 1 << 18).unwrap().1, meant(&heights));
}

/// Tiles of 16 x 16 heights that are packed in a way that the book does not allow.
#[test]
fn e2e_every_broken_rule_of_lzw_is_named() {
    let (good, bad) = (File::new(&SMALL[0], &[7.0; 360]), Why::Malformed);
    // What the reader says to a tile of these numbers, each with so many bits, and how far behind its begin.
    let read = |numbers: &[(usize, u32)]| {
        let mut bits = Bits::default();
        numbers.iter().for_each(|(number, width)| bits.put(*number, *width));
        let file = good.with_tile(0, bits.finish());
        let (file, at) = (file.write(), file.tile(0));
        match all(&file, 1 << 16) {
            Ok(_) => Ok(()),
            Err(refused) => Err((refused.at - at, refused.why)),
        }
    };
    // 1,024 bytes, one by one: 0 at first, and with that every height is one.
    let bytes = |many: usize| (0..many).map(|i| (0, width(i))).collect::<Vec<(usize, u32)>>();
    let whole = |numbers: &[&[(usize, u32)]]| read(&numbers.concat());
    let (clear, end) = ((CLEAR, 9), (END, width(1024)));
    assert_eq!(whole(&[&[clear], &bytes(1024), &[end]]), Ok(()));
    // (So many numbers have so many bytes, and the one that is refused ends in the last of these.)
    let far = |many: usize| (9 + (0..many).map(|i| width(i) as usize).sum::<usize>()).div_ceil(8);

    assert_eq!(whole(&[&bytes(1024), &[end]]), Err((2, bad("numbers before a list of texts is cleared"))));
    assert_eq!(whole(&[&[(END, 9), clear], &bytes(1024)]), Err((2, bad("numbers before a list of texts is cleared"))));
    assert_eq!(whole(&[&[clear, clear], &bytes(1024), &[end]]), Err((3, bad("a list of texts that is cleared twice"))));
    // A text that is not there yet: right after a CLEAR, and later the one after the next.
    assert_eq!(whole(&[&[clear, (258, 9)], &bytes(1024), &[end]]), Err((3, bad("a number that is no text yet"))));
    assert_eq!(whole(&[&[clear, (0, 9), (259, 9)], &bytes(1024), &[end]]), Err((4, bad("a number that is no text yet"))));
    // The next one is the text before and its own first byte.
    let rest: Vec<(usize, u32)> = (0..1021).map(|i| (0, width(i + 2))).collect();
    assert_eq!(whole(&[&[clear, (0, 9), (258, 9)], &rest, &[(END, width(1023))]]), Ok(()));
    // One byte less than a tile has, and one more.
    assert_eq!(whole(&[&[clear], &bytes(1023), &[(END, width(1023))]]), Err((0, bad("a tile of another size than it says"))));
    assert_eq!(whole(&[&[clear], &bytes(1025), &[(END, width(1025))]]), Err((far(1025), Why::TooLarge)));
    let rest: Vec<(usize, u32)> = (0..1022).map(|i| (0, width(i + 2))).collect();
    assert_eq!(whole(&[&[clear, (0, 9), (258, 9)], &rest, &[(END, width(1024))]]).unwrap_err().1, Why::TooLarge);
    // A text of two bytes where there is room for one.
    assert_eq!(whole(&[&[clear], &bytes(1023), &[(258, width(1023)), (END, width(1024))]]), Err((far(1024), Why::TooLarge)));
    // Behind the end: a bit that is not 0, and a byte.
    let shorter = [&[clear, (0, 9), (258, 9)], &rest[..1021], &[(END, width(1023))]].concat();
    let bits: usize = shorter.iter().map(|(_, width)| *width as usize).sum();
    assert_eq!((bits, 8 * bits.div_ceil(8) - bits), (10_253, 3), "three bits are left of the last byte");
    let more = Err((bits.div_ceil(8), bad("more after the end")));
    assert_eq!(whole(&[&shorter, &[(0, 3)]]), Ok(()));
    assert_eq!(whole(&[&shorter, &[(1, 3)]]), more);
    assert_eq!(whole(&[&shorter, &[(0, 11)]]), more);
    // Without an end, and cut off.
    assert_eq!(whole(&[&[clear], &bytes(1024)]).unwrap_err().1, Why::Truncated);

    // The list has room for texts up to 4094. In 64 x 64 heights are enough bytes for one more.
    let shape = Shape { columns: 64, rows: 64, side: 64, ..SMALL[0] };
    for (cleared, right) in [(3837, true), (3838, true), (3839, false)] {
        let mut r = Random(5);
        // (Bytes without any order, but that all heights are between 2 and 4 m.)
        let heights: Vec<f32> = (0..4096).map(|_| f32::from_bits(0x4000_0000 | r.next() as u32 & 0x7f_ffff)).collect();
        let bytes = heights.iter().flat_map(|height| height.to_le_bytes()).collect::<Vec<u8>>();
        let file = File::new(&shape, &heights).with_tile(0, lzw(&bytes, cleared));
        let read = all(&file.write(), 1 << 18).map(|(_, read)| read);
        match read {
            Ok(read) => assert!(right && read == meant(&heights), "{cleared}"),
            Err(refused) => assert_eq!((refused.why, right), (bad("more texts than there are numbers"), false), "{cleared}"),
        }
    }
}

/// A wrong bit in a survey never gives a height that no ground has, and one in what is said about it gives another survey, or none.
#[test]
fn e2e_a_damaged_survey_gives_heights_or_nothing() {
    let mut r = Random(7);
    for shape in SMALL {
        let heights: Vec<f32> = (0..360).map(|_| r.height()).collect();
        let good = File::new(&shape, &heights);
        let tiles = good.tile(0);
        let mut file = good.write();
        let (survey, _) = all(&file, 1 << 16).unwrap();
        let (mut others, mut changed) = (0, 0);
        for bit in 0..8 * file.len() {
            file[bit / 8] ^= 1 << (bit % 8);
            match all(&file, 1 << 16) {
                Ok((other, read)) => {
                    assert!(read.iter().flatten().all(|height| (-12_000.0..=9_000.0).contains(height)));
                    others += u32::from(other != survey);
                    changed += u32::from(bit / 8 >= tiles && read != meant(&heights));
                }
                Err(refused) => assert!(refused.at <= file.len(), "{refused}"),
            }
            file[bit / 8] ^= 1 << (bit % 8);
        }
        // (LZW has no checksum, so a wrong bit can go unnoticed. That is a known flaw.)
        assert!(others > 10 && changed > 100, "{others} other surveys, {changed} with other heights");
        // Whatever is cut off is missed. (Of the second file the names that keys point to come last, and nobody reads them.)
        let needed = if shape.arctic { good.numbers(34_737) } else { tiles };
        for end in 0..file.len() {
            assert_eq!(all(&file[..end], 1 << 16).map(|_| ()), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
            let elsewhere = Refused { at: end, why: Why::Unsupported("a picture that is not described at the beginning of its file") };
            let read = Survey::new(&file[..end], file.len() as u64, 1 << 16).map(|read| read == survey);
            assert_eq!(read, if end < needed { Err(elsewhere) } else { Ok(true) }, "{end} bytes of it");
        }
        for _ in 0..20_000 {
            let mut file = file.clone();
            for _ in 0..1 + r.below(4) {
                let within = if r.below(2) == 0 { tiles } else { file.len() };
                let at = r.below(within as u64) as usize;
                file[at] = [r.next() as u8, 0, 1, 0xff][r.below(4) as usize];
            }
            let _ = all(&file, 1 << 16);
        }
    }
}

/// Of the memory that the caller allows as much is taken as a tile needs, and it is used again.
#[test]
fn e2e_memory_for_a_survey_is_bounded_by_the_caller() {
    let mut r = Random(11);
    for shape in SMALL {
        let shape = Shape { columns: 200, rows: 100, side: 32, ..shape };
        let heights: Vec<f32> = (0..shape.columns * shape.rows).map(|_| r.height()).collect();
        let good = File::new(&shape, &heights);
        let file = good.write();
        let measure = |file: &[u8], limit: usize| {
            let (all, held) = (AllocScope::begin(), HeldScope::begin());
            let survey = Survey::new(file, file.len() as u64, limit);
            (survey, all.allocs(), held.peak() as usize)
        };
        // Where 28 tiles are; one of them twice, as bytes and as heights, and as it is in the file.
        let (list, unpacked) = (28 * 16, 4 * 32 * 32);
        let limit = list + 2 * unpacked + (unpacked + unpacked / 2 + 100);
        let (survey, times, peak) = measure(&file, limit);
        let survey = survey.unwrap();
        assert_eq!((times, peak), (1, list));
        let too_large = Refused { at: good.numbers(TILE_COLUMNS), why: Why::TooLarge };
        assert_eq!(measure(&file, limit - 1), (Err(too_large), 0, 0));
        let mut room = Room::default();
        let bytes = |tile: usize| &file[survey.range(tile).start as usize..survey.range(tile).end as usize];
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        survey.read(0, bytes(0), &mut room).unwrap();
        assert_eq!((all.allocs(), held.peak() as usize), (2, 2 * unpacked));
        let all = AllocScope::begin();
        for tile in 0..survey.tiles() {
            survey.read(tile, bytes(tile), &mut room).unwrap();
        }
        assert_eq!(all.allocs(), 0, "for tiles that follow");
        // Nothing because a number asks for it.
        let huge = |tag: u16, number: u32| good.with(tag, U32, longs(&[number]));
        for file in [
            huge(COLUMNS, u32::MAX),
            huge(COLUMNS, u32::MAX).with(ROWS, U32, longs(&[u32::MAX])),
            huge(TILE_COLUMNS, u32::MAX - 15).with(TILE_ROWS, U32, longs(&[u32::MAX - 15])),
        ] {
            let refused = Refused { at: file.numbers(TILE_COLUMNS), why: Why::TooLarge };
            assert_eq!(measure(&file.write(), 1 << 20), (Err(refused), 0, 0));
            let (survey, times, _) = measure(&file.write(), usize::MAX);
            assert!(survey.is_err() && times == 0);
        }
        for tag in [TILES_AT, TILE_BYTES, KEYS, NOTHING] {
            let mut file = file.clone();
            file[good.at(tag) + 4..good.at(tag) + 4 + good.room()].fill(0xff);
            let (survey, times, _) = measure(&file, usize::MAX);
            assert!(survey.is_err() && times <= 1, "{tag}");
        }
    }
}

/// The flattest ground there is: a tile as large as the texts of one list can tell is let in, and one that would have to be told by fewer
/// bytes than there can be is not.
#[test]
fn e2e_a_flat_tile_has_as_few_bytes_as_it_can() {
    let shape = Shape { columns: 1344, rows: 1344, side: 1344, ..SMALL[0] };
    let cells = 1344 * 1344;
    let file = File::new(&shape, &vec![0.0; cells]).with_tile(0, lzw(&vec![0; 4 * cells], 3838));
    let long = file.tiles[0].len();
    assert!(4 * cells / long > 1340, "{long} bytes for {}", 4 * cells);
    let (_, read) = all(&file.write(), 32 << 20).unwrap();
    assert!(read.len() == cells && read.iter().all(|height| *height == Some(0.0)));
    // 1,363 bytes out of one at most, so 7,225,344 are in no fewer than 5,302.
    for (size, right) in [(5301, false), (5302, true)] {
        let file = file.with(TILE_BYTES, U32, longs(&[size]));
        let refused = Refused { at: file.numbers(TILE_BYTES), why: Why::Unsupported("a tile of a size that it should not have") };
        assert_eq!(Survey::new(&file.write(), file.write().len() as u64, 32 << 20).map(|_| ()), if right { Ok(()) } else { Err(refused) });
    }
}

/// The geoid as PROJ gives it away: degrees, DEFLATE that packs nothing here, and a height over the ellipsoid in each cell.
fn geoid(columns: u32, rows: u32, heights: &[f32]) -> File {
    let shape = Shape { columns, rows, side: 16, cell: 2.0, corner: [0.0; 2], arctic: true };
    let stored = |bytes: &[u8]| {
        let mut out = vec![0x78, 0x01, 1];
        out.extend(words(&[bytes.len() as u16, !(bytes.len() as u16)]));
        out.extend(bytes);
        let sums = bytes.iter().fold([1u32, 0], |[a, b], byte| {
            let a = (a + u32::from(*byte)) % 65_521;
            [a, (b + a) % 65_521]
        });
        out.extend((sums[1] << 16 | sums[0]).to_be_bytes());
        out
    };
    let tiles: Vec<Vec<u8>> = (0..(columns.div_ceil(16) * rows.div_ceil(16)) as usize)
        .map(|at| stored(&bytes_of(true, 16, &tile(&shape, heights, at))))
        .collect();
    let sizes: Vec<u32> = tiles.iter().map(|tile| tile.len() as u32).collect();
    let notes = "<GDALMetadata>\n  <Item name=\"area_of_use\">World</Item>\n  <Item name=\"UNITTYPE\" sample=\"0\" role=\"unittype\">metre</Item>\n  \
                 <Item name=\"DESCRIPTION\" sample=\"0\" role=\"description\">geoid_undulation</Item>\n</GDALMetadata>\n\0";
    let of_all = [1.0 / 24.0, 1.0 / 24.0, 0.0];
    let tags: Vec<Tag> = vec![
        (COLUMNS, U16, words(&[columns as u16])),
        (ROWS, U16, words(&[rows as u16])),
        (258, U16, words(&[32])),
        (259, U16, words(&[8])),
        (262, U16, words(&[1])),
        (270, TEXT, b"WGS 84 (EPSG:4979) to EGM2008 height (EPSG:3855)\0".to_vec()),
        (277, U16, words(&[1])),
        (284, U16, words(&[2])),
        (PREDICTOR, U16, words(&[3])),
        (TILE_COLUMNS, U16, words(&[16])),
        (TILE_ROWS, U16, words(&[16])),
        (TILES_AT, U32, vec![0; 4 * tiles.len()]),
        (TILE_BYTES, U32, longs(&sizes)),
        (339, U16, words(&[3])),
        (SCALE, F64, floats(&of_all)),
        (TIE, F64, floats(&[0.0, 0.0, 0.0, 13.0, 68.0, 0.0])),
        (KEYS, U16, words(&[1, 1, 1, 4, 1024, 0, 1, 2, 1025, 0, 1, 2, 2048, 0, 1, 4326, 4096, 0, 1, 4979])),
        (NOTES, TEXT, notes.as_bytes().to_vec()),
    ];
    File { large: false, tags, tiles }
}

fn all_of_the_geoid(file: &[u8]) -> Result<(Geoid, Vec<f32>), Refused> {
    let geoid = Geoid::new(file, file.len() as u64, 1 << 16)?;
    let (picture, mut room) = (geoid.picture(), Room::default());
    let mut heights = vec![f32::NAN; picture.columns as usize * picture.rows as usize];
    for tile in 0..picture.tiles() {
        let range = picture.range(tile);
        let cells = geoid.read(tile, &file[range.start as usize..range.end as usize], &mut room)?;
        for (row, line) in cells.heights.chunks_exact(cells.columns as usize).enumerate() {
            let at = (cells.row as usize + row) * picture.columns as usize + cells.column as usize;
            heights[at..at + line.len()].copy_from_slice(line);
        }
    }
    Ok((geoid, heights))
}

#[test]
fn e2e_the_geoid_is_read_and_nothing_else_for_it() {
    let mut r = Random(8);
    let mut heights: Vec<f32> = (0..20 * 18).map(|_| r.below(196_000) as f32 / 1000.0 - 108.0).collect();
    (heights[0], heights[1]) = (-110.0, 90.0);
    let good = geoid(20, 18, &heights);
    let (read, out) = all_of_the_geoid(&good.write()).unwrap();
    assert_eq!(out, heights);
    assert_eq!((read.picture().per_degree, read.picture().centre(0, 0)), ([24, 24], [13.0, 68.0]));
    let refused = |file: &File| all_of_the_geoid(&file.write()).map(|_| ()).unwrap_err();

    // The ground is not over the ellipsoid by that much, and the geoid is not the ground.
    let not = Why::Unsupported;
    let ground = Picture::new(&good.write(), good.write().len() as u64, 1 << 16).map(|_| ()).unwrap_err();
    assert_eq!(ground, Refused { at: good.numbers(284), why: not("more than one number in a cell") });
    let as_ground = good.with(284, U16, words(&[1])).without(NOTES);
    let ground = Picture::new(&as_ground.write(), as_ground.write().len() as u64, 1 << 16).map(|_| ()).unwrap_err();
    let other = not("places that are not degrees on WGS84, or heights that are not metres over EGM2008");
    assert_eq!(ground, Refused { at: as_ground.numbers(KEYS) + 32, why: other });
    assert_eq!(refused(&as_ground), Refused { at: as_ground.numbers(284), why: not("more than one number in a cell") });
    // Heights over something else.
    let file = good.with(KEYS, U16, words(&[1, 1, 1, 4, 1024, 0, 1, 2, 1025, 0, 1, 2, 2048, 0, 1, 4326, 4096, 0, 1, 3855]));
    assert_eq!(refused(&file), Refused { at: file.numbers(KEYS) + 32, why: other });
    // In feet, or something else than the geoid.
    for (word, instead) in
        [("metre<", "foot<"), ("geoid_undulation<", "geoid_error<"), ("sample=\"0\" role=\"unittype\"", "role=\"scale\"")]
    {
        let (_, _, notes) = &good.tags[good.index(NOTES)];
        let notes = String::from_utf8(notes.clone()).unwrap().replace(word, instead);
        let file = good.with(NOTES, TEXT, notes.into_bytes());
        assert_eq!(
            refused(&file),
            Refused { at: file.numbers(NOTES), why: not("numbers that are not the heights themselves") },
            "{instead}"
        );
    }
    // The geoid is nowhere so low or so high.
    for (height, what) in
        [(-110.01, "a height that no ground has"), (90.01, "a height that no ground has"), (f32::NAN, "a height that is no number")]
    {
        let mut heights = heights.clone();
        heights[17 * 20 + 19] = height;
        let file = geoid(20, 18, &heights);
        assert_eq!(refused(&file), Refused { at: file.tile(3), why: Why::Malformed(what) }, "{height}");
    }
}
