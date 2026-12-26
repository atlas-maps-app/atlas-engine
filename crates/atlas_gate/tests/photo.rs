//! Photos of the ground out of TIFF files that are written here after the books (TIFF 6.0 and its technical note 2, OGC GeoTIFF 1.1, and
//! ITU-T T.81 for JPEG), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::tiff::{Photo, Plane, Room, Survey};
use atlas_gate::{Refused, Why};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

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
    /// From -n to n.
    fn around(&mut self, n: i32) -> i32 {
        self.below(2 * n as u64 + 1) as i32 - n
    }
}

/// In which order the waves of a block stand (figure 5 of T.81): along one diagonal to the left and down, back along the next.
fn order() -> [usize; 64] {
    let (mut x, mut y, mut up) = (0i32, 0i32, true);
    std::array::from_fn(|_| {
        let here = (8 * y + x) as usize;
        let (dx, dy) = if up { (1, -1) } else { (-1, 1) };
        if (0..8).contains(&(x + dx)) && (0..8).contains(&(y + dy)) {
            (x, y) = (x + dx, y + dy);
        } else {
            // Along the border, then back.
            let right = if up { x < 7 } else { y == 7 };
            (x, y) = if right { (x + 1, y) } else { (x, y + 1) };
            up = !up;
        }
        here
    })
}

/// Codes for some values, after annex C of T.81.
#[derive(Clone, Debug)]
struct Codes {
    counts: [u8; 16],
    values: Vec<u8>,
}

impl Codes {
    /// Of lengths by chance, all that there can be from 1 to 16 bits.
    fn random(r: &mut Random, mut values: Vec<u8>) -> Self {
        for i in (1..values.len()).rev() {
            values.swap(i, r.below(i as u64 + 1) as usize);
        }
        let mut long = vec![8u32; values.len()];
        let taken = |long: &[u32]| long.iter().map(|long| 1u32 << (16 - long)).sum::<u32>();
        for _ in 0..2000 {
            let (at, other) = (r.below(long.len() as u64) as usize, 1 + r.below(16) as u32);
            let before = std::mem::replace(&mut long[at], other);
            // One code is left, which is nothing but ones.
            if taken(&long) + (1 << (16 - long.iter().max().unwrap())) > 1 << 16 {
                long[at] = before;
            }
        }
        long.sort_unstable();
        Self { counts: std::array::from_fn(|i| long.iter().filter(|long| **long == i as u32 + 1).count() as u8), values }
    }

    /// The code of a value, and how long it is.
    fn of(&self, value: u8) -> (u32, u32) {
        let (mut code, mut at) = (0, 0);
        for (long, count) in (1..).zip(self.counts) {
            code <<= 1;
            for _ in 0..count {
                if self.values[at] == value {
                    return (code, long);
                }
                (code, at) = (code + 1, at + 1);
            }
        }
        panic!("no code for {value}");
    }

    fn part(&self, kind: u8, number: u8) -> Vec<u8> {
        part(0xc4, &[&[kind << 4 | number], self.counts.as_slice(), &self.values].concat())
    }
}

/// All values that a first wave can have with 8 bits, and any other.
fn firsts() -> Vec<u8> {
    (0..=11).collect()
}
fn others() -> Vec<u8> {
    (0..=0xff).filter(|value| matches!(value & 15, 1..=10) || matches!(value, 0 | 0xf0)).collect()
}

/// A part of a stream: what it is, how long, and what is in it.
fn part(what: u8, bytes: &[u8]) -> Vec<u8> {
    [&[0xff, what], (bytes.len() as u16 + 2).to_be_bytes().as_slice(), bytes].concat()
}

/// Bits, the highest first. Behind every byte 255 stands a 0.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: u64,
    bits: u32,
}

impl Bits {
    fn put(&mut self, number: u32, bits: u32) {
        self.held = self.held << bits | u64::from(number);
        self.bits += bits;
        while self.bits >= 8 {
            self.bits -= 8;
            let byte = (self.held >> self.bits) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
    }
    /// Ones fill up the last byte.
    fn finish(mut self) -> Vec<u8> {
        let left = (8 - self.bits % 8) % 8;
        self.put((1 << left) - 1, left);
        self.out
    }
}

/// How many bits a number has, and these.
fn number(n: i32) -> (u32, u32) {
    let bits = 32 - n.unsigned_abs().leading_zeros();
    (bits, if n < 0 { (n - 1) as u32 & ((1 << bits) - 1) } else { n as u32 })
}

/// A tile before it is written: how much of each wave is in its blocks, in steps, in the order of the stream.
#[derive(Clone)]
struct Tile {
    side: usize,
    shared: bool,
    blocks: Vec<[i32; 64]>,
}

/// What a file has for all of its tiles, or a tile for itself: steps for brightness and for colour, and codes for the first wave and for
/// the others, for both, too.
#[derive(Clone)]
struct Tables {
    steps: [[u8; 64]; 2],
    firsts: [Codes; 2],
    others: [Codes; 2],
}

impl Tables {
    fn random(r: &mut Random, most: u64) -> Self {
        let mut codes = |values: fn() -> Vec<u8>| [Codes::random(r, values()), Codes::random(r, values())];
        let (firsts, others) = (codes(firsts), codes(others));
        Self { steps: std::array::from_fn(|_| std::array::from_fn(|_| 1 + r.below(most) as u8)), firsts, others }
    }

    fn steps(&self) -> Vec<u8> {
        [0u8, 1].iter().flat_map(|i| part(0xdb, &[&[*i], self.steps[usize::from(*i)].as_slice()].concat())).collect()
    }

    fn codes(&self) -> Vec<u8> {
        [0u8, 1]
            .iter()
            .flat_map(|i| [self.firsts[usize::from(*i)].part(0, *i), self.others[usize::from(*i)].part(1, *i)].concat())
            .collect()
    }
}

/// So many blocks of brightness come before one of each difference.
fn of_light(shared: bool) -> usize {
    if shared { 4 } else { 1 }
}

impl Tile {
    fn random(r: &mut Random, side: usize, shared: bool, tables: &Tables) -> Self {
        let at_once = if shared { 16 } else { 8 };
        let count = (side / at_once) * (side / at_once) * (of_light(shared) + 2);
        // Slopes and a little of everything, or now and then what goes far beyond black and white.
        let wild = r.below(8) == 0;
        let blocks = (0..count).map(|n| {
            let steps = &tables.steps[usize::from(n % (of_light(shared) + 2) >= of_light(shared))];
            let mut block = [0; 64];
            block[0] = r.around(if wild { 1023 } else { 700 / i32::from(steps[0]) });
            for _ in 0..r.below(12) {
                let at = 1 + r.below(63) as usize;
                block[at] = r.around(if wild { 1023 } else { 60 / i32::from(steps[at]) + 1 });
            }
            block
        });
        Self { side, shared, blocks: blocks.collect() }
    }

    /// The cells, as numbers that say which codes they have.
    fn cells(&self, tables: &Tables) -> Vec<u8> {
        let mut bits = Bits::default();
        let mut before = [0; 3];
        for (n, block) in self.blocks.iter().enumerate() {
            let which = (n % (of_light(self.shared) + 2) + 1).saturating_sub(of_light(self.shared));
            let (firsts, others) = (&tables.firsts[which.min(1)], &tables.others[which.min(1)]);
            let mut put = |codes: &Codes, value: u8, (long, own): (u32, u32)| {
                let (code, bits_of_it) = codes.of(value);
                bits.put(code, bits_of_it);
                bits.put(own, long);
            };
            let more = number(block[0] - before[which]);
            before[which] = block[0];
            put(firsts, more.0 as u8, more);
            let mut nothing = 0;
            for wave in &block[1..] {
                if *wave == 0 {
                    nothing += 1;
                    continue;
                }
                while nothing > 15 {
                    put(others, 0xf0, (0, 0));
                    nothing -= 16;
                }
                let own = number(*wave);
                put(others, (nothing << 4) as u8 | own.0 as u8, own);
                nothing = 0;
            }
            if nothing > 0 {
                put(others, 0, (0, 0));
            }
        }
        bits.finish()
    }

    /// What is said of the picture, and what before the cells.
    fn plan(&self) -> Vec<u8> {
        let [high, low] = (self.side as u16).to_be_bytes();
        part(0xc0, &[8, high, low, high, low, 3, 1, if self.shared { 0x22 } else { 0x11 }, 0, 2, 0x11, 1, 3, 0x11, 1])
    }
    fn scan() -> Vec<u8> {
        part(0xda, &[3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0])
    }

    /// Its stream. The codes are its own.
    fn write(&self, tables: &Tables) -> Vec<u8> {
        [&[0xff, 0xd8], self.plan().as_slice(), &tables.codes(), &Self::scan(), &self.cells(tables), &[0xff, 0xd9]].concat()
    }

    /// The colours, by the definitions and with 64 bits: every wave of every block, differences of colour in straight lines from one to the
    /// next, and JFIF's formulas.
    fn colours(&self, tables: &Tables) -> Vec<[f64; 3]> {
        let side = self.side;
        let small = if self.shared { side / 2 } else { side };
        let mut planes = [vec![0.0; side * side], vec![0.0; small * small], vec![0.0; small * small]];
        let order = order();
        let part = |wave: usize, cell: usize| {
            (if wave == 0 { FRAC_1_SQRT_2 } else { 1.0 }) * ((2 * cell + 1) as f64 * wave as f64 * PI / 16.0).cos() / 2.0
        };
        let parts: Vec<f64> = (0..64).map(|i| part(i / 8, i % 8)).collect();
        for (n, block) in self.blocks.iter().enumerate() {
            let (unit, own) = (n / (of_light(self.shared) + 2), n % (of_light(self.shared) + 2));
            let which = (own + 1).saturating_sub(of_light(self.shared));
            let (across, wide) = (small / 8, if which == 0 { side } else { small });
            let (mut x, mut y) = (unit % across, unit / across);
            if which == 0 && self.shared {
                (x, y) = (2 * x + own % 2, 2 * y + own / 2);
            }
            for cell in 0..64 {
                let mut sum = 0.0;
                for (wave, many) in block.iter().enumerate().filter(|(_, many)| **many != 0) {
                    let much = f64::from(many * i32::from(tables.steps[which.min(1)][wave]));
                    sum += much * parts[order[wave] / 8 * 8 + cell / 8] * parts[order[wave] % 8 * 8 + cell % 8];
                }
                // A cell of a plane has 8 bits.
                planes[which][(8 * y + cell / 8) * wide + 8 * x + cell % 8] = (sum + 128.0).round().clamp(0.0, 255.0);
            }
        }
        let difference = |plane: &[f64], x: usize, y: usize| {
            if !self.shared {
                return plane[y * side + x] - 128.0;
            }
            // The middle of the first is between the first two cells.
            let near = |at: usize| ((at as f64 - 0.5) / 2.0).clamp(0.0, (small - 1) as f64);
            let (x, y) = (near(x), near(y));
            let at = |i: f64, j: f64| plane[(j as usize).min(small - 1) * small + (i as usize).min(small - 1)];
            let line = |j: f64| at(x.floor(), j) * (1.0 - x.fract()) + at(x.floor() + 1.0, j) * x.fract();
            line(y.floor()) * (1.0 - y.fract()) + line(y.floor() + 1.0) * y.fract() - 128.0
        };
        (0..side * side)
            .map(|n| {
                let (light, blue, red) =
                    (planes[0][n], difference(&planes[1], n % side, n / side), difference(&planes[2], n % side, n / side));
                [light + 1.402 * red, light - 0.344_136_286 * blue - 0.714_136_286 * red, light + 1.772 * blue]
                    .map(|one| one.clamp(0.0, 255.0))
            })
            .collect()
    }
}

// Kinds of numbers in a TIFF file.
const TEXT: u16 = 2;
const U16: u16 = 3;
const U32: u16 = 4;
const PARTS: u16 = 5;
const BYTES: u16 = 7;
const F64: u16 = 12;

// Tags that this test speaks about.
const COLUMNS: u16 = 256;
const TILE_COLUMNS: u16 = 322;
const TILES_AT: u16 = 324;
const TILE_BYTES: u16 = 325;
const TABLES: u16 = 347;
const SHARED: u16 = 530;
const RANGE: u16 = 532;
const SCALE: u16 = 33_550;
const TIE: u16 = 33_922;
const KEYS: u16 = 34_735;

#[derive(Clone, Copy, Debug)]
struct Shape {
    columns: u32,
    rows: u32,
    side: u32,
    cell: f64,
    corner: [f64; 2],
    shared: bool,
}

const SMALL: Shape = Shape { columns: 20, rows: 18, side: 16, cell: 0.1, corner: [2_615_000.0, 1_091_000.0], shared: true };

/// A file before it is written.
#[derive(Clone)]
struct File {
    tags: Vec<(u16, u16, Vec<u8>)>,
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

/// The numbers in a tag's room, or where they are.
const ROOM: usize = 4;

impl File {
    /// As swisstopo writes SWISSIMAGE. `tables` are the stream that all tiles have in common.
    fn new(shape: &Shape, tables: Vec<u8>, tiles: Vec<Vec<u8>>) -> Self {
        let Shape { columns, rows, side, cell, corner, shared } = *shape;
        let both = if shared { 2 } else { 1 };
        let keys = [
            [1, 1, 0, 7, 1024, 0, 1, 1, 1025, 0, 1, 1, 1026, 34_737, 15, 0],
            [2049, 34_737, 8, 15, 2054, 0, 1, 9102, 3072, 0, 1, 2056, 3076, 0, 1, 9001],
        ];
        let range = [0, 1, 255, 1, 128, 1, 255, 1, 128, 1, 255, 1];
        let sizes: Vec<u32> = tiles.iter().map(|tile| tile.len() as u32).collect();
        let tags = vec![
            (COLUMNS, U16, words(&[columns as u16])),
            (257, U16, words(&[rows as u16])),
            (258, U16, words(&[8, 8, 8])),
            (259, U16, words(&[7])),
            (262, U16, words(&[6])),
            (277, U16, words(&[3])),
            (282, PARTS, longs(&[0, 1])),
            (283, PARTS, longs(&[0, 1])),
            (284, U16, words(&[1])),
            (296, U16, words(&[2])),
            (TILE_COLUMNS, U16, words(&[side as u16])),
            (323, U16, words(&[side as u16])),
            (TILES_AT, U32, vec![0; 4 * tiles.len()]),
            (TILE_BYTES, U32, longs(&sizes)),
            (339, U16, words(&[1, 1, 1])),
            (TABLES, BYTES, tables),
            (SHARED, U16, words(&[both, both])),
            (RANGE, PARTS, longs(&range)),
            (SCALE, F64, floats(&[cell, cell, 0.0])),
            (TIE, F64, floats(&[0.0, 0.0, 0.0, corner[0], corner[1], 0.0])),
            (KEYS, U16, words(&keys.concat())),
            (34_737, TEXT, b"CH1903+ / LV95|CH1903+|\0".to_vec()),
        ];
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

    /// With another tile, and what is said about its size.
    fn with_tile(&self, tile: usize, bytes: Vec<u8>) -> Self {
        let mut other = self.clone();
        other.tiles[tile] = bytes;
        let sizes: Vec<u32> = other.tiles.iter().map(|tile| tile.len() as u32).collect();
        other.with(TILE_BYTES, U32, longs(&sizes))
    }

    /// Where in the file a tag stands.
    fn at(&self, tag: u16) -> usize {
        10 + 12 * self.tags.iter().position(|one| one.0 == tag).unwrap()
    }

    /// Where its tags end.
    fn end(&self) -> usize {
        10 + 12 * self.tags.len() + 4
    }

    /// Where the numbers of a tag are: with it if there is room for them, else behind all tags.
    fn numbers(&self, tag: u16) -> usize {
        let index = self.tags.iter().position(|one| one.0 == tag).unwrap();
        let long = |tag: &(u16, u16, Vec<u8>)| if tag.2.len() > ROOM { tag.2.len() } else { 0 };
        if long(&self.tags[index]) == 0 { self.at(tag) + 8 } else { self.end() + self.tags[..index].iter().map(long).sum::<usize>() }
    }

    /// Where a tile is.
    fn tile(&self, tile: usize) -> usize {
        let numbers: usize = self.tags.iter().map(|tag| tag.2.len()).filter(|long| *long > ROOM).sum();
        self.end() + numbers + self.tiles[..tile].iter().map(Vec::len).sum::<usize>()
    }

    fn write(&self) -> Vec<u8> {
        let mut file = self.clone();
        let at: Vec<u32> = (0..self.tiles.len()).map(|tile| self.tile(tile) as u32).collect();
        // (Whoever has said something about them has said it.)
        if let Some(tag) = file.tags.iter_mut().find(|tag| tag.0 == TILES_AT && tag.2.iter().all(|byte| *byte == 0)) {
            tag.2 = longs(&at);
        }
        let mut out = [b"II*\0\x08\0\0\0".as_slice(), &words(&[self.tags.len() as u16])].concat();
        for (tag, kind, bytes) in &file.tags {
            let long = match *kind {
                TEXT | BYTES => 1,
                U16 => 2,
                U32 => 4,
                _ => 8,
            };
            out.extend(words(&[*tag, *kind]));
            out.extend(longs(&[(bytes.len() / long) as u32]));
            if bytes.len() > ROOM {
                out.extend(longs(&[self.numbers(*tag) as u32]));
            } else {
                out.extend(bytes);
                out.resize(out.len() + ROOM - bytes.len(), 0);
            }
        }
        // No other picture behind it.
        out.extend([0; 4]);
        file.tags.iter().map(|tag| &tag.2).filter(|bytes| bytes.len() > ROOM).chain(&self.tiles).for_each(|bytes| out.extend(bytes));
        out
    }
}

/// The stream of the tables that all tiles have in common.
fn shared(parts: &[Vec<u8>]) -> Vec<u8> {
    [&[0xff, 0xd8], parts.concat().as_slice(), &[0xff, 0xd9]].concat()
}

/// All cells of a photo, row by row, or why they are not let in.
fn all(file: &[u8], limit: usize) -> Result<(Photo, Vec<[u8; 3]>), Refused> {
    let photo = Photo::new(file, file.len() as u64, limit)?;
    let mut colours = vec![None; photo.columns as usize * photo.rows as usize];
    let mut room = Room::default();
    for tile in 0..photo.tiles() {
        let range = photo.range(tile);
        let cells = photo.read(tile, &file[range.start as usize..range.end as usize], &mut room)?;
        for (row, line) in cells.colours.chunks_exact(cells.columns as usize).enumerate() {
            let at = (cells.row as usize + row) * photo.columns as usize + cells.column as usize;
            for (there, colour) in colours[at..at + line.len()].iter_mut().zip(line) {
                assert_eq!(there.replace(*colour), None, "tile {tile} brings a cell again");
            }
        }
    }
    Ok((photo, colours.into_iter().map(|colour| colour.expect("a cell that no tile has")).collect()))
}

/// A photo by chance: its file, and which colours have to come out.
fn photo(r: &mut Random, shape: &Shape, most: u64) -> (File, Tables, Vec<Tile>, Vec<[f64; 3]>) {
    let tables = Tables::random(r, most);
    let (columns, rows, side) = (shape.columns as usize, shape.rows as usize, shape.side as usize);
    let across = columns.div_ceil(side);
    let tiles: Vec<Tile> = (0..across * rows.div_ceil(side)).map(|_| Tile::random(r, side, shape.shared, &tables)).collect();
    let colours: Vec<Vec<[f64; 3]>> = tiles.iter().map(|tile| tile.colours(&tables)).collect();
    let meant = (0..columns * rows)
        .map(|n| (n % columns, n / columns))
        .map(|(x, y)| colours[y / side * across + x / side][y % side * side + x % side])
        .collect();
    // (Which part of the tables all have is up to who writes the file.)
    let file = if r.below(2) == 0 {
        File::new(shape, shared(&[tables.steps()]), tiles.iter().map(|tile| tile.write(&tables)).collect())
    } else {
        let whole = |tile: &Tile| [&[0xff, 0xd8], tile.plan().as_slice(), &Tile::scan(), &tile.cells(&tables), &[0xff, 0xd9]].concat();
        File::new(shape, shared(&[tables.codes(), tables.steps()]), tiles.iter().map(whole).collect())
    };
    (file, tables, tiles, meant)
}

/// How many of these numbers are not the nearest whole ones. None is off by more than one and a bit.
fn off(read: &[[u8; 3]], meant: &[[f64; 3]], what: &str) -> usize {
    assert_eq!(read.len(), meant.len());
    let pairs = read.as_flattened().iter().zip(meant.as_flattened());
    pairs
        .filter(|(read, meant)| {
            let off = (f64::from(**read) - **meant).abs();
            // (One step of brightness, or two of the most that a difference counts.)
            assert!(off < 2.3, "{what}: {read} and not {meant}");
            off > 0.501
        })
        .count()
}

#[test]
fn e2e_a_photo_comes_out_as_it_went_in() {
    let mut r = Random(2026);
    let (mut cells, mut wrong, mut tiles) = (0, 0, 0);
    for n in 0..120 {
        let (columns, rows, side) = (1 + r.below(70) as u32, 1 + r.below(70) as u32, 16 * (1 + r.below(3) as u32));
        let cell = [0.01, 0.1, 0.25, 2.0, 10.0][r.below(5) as usize];
        let corner = [2_480_000 + r.below(359_000), 1_071_000 + r.below(229_000)].map(|metres| metres as f64);
        let shape = Shape { columns, rows, side, cell, corner, shared: n % 2 == 0 };
        let (file, _, _, meant) = photo(&mut r, &shape, [1, 20, 255][n % 3]);
        let file = file.write();
        let (photo, read) = all(&file, 1 << 20).unwrap_or_else(|refused| panic!("{shape:?}: {refused}"));
        assert_eq!((photo.columns, photo.rows, photo.side), (columns, rows, side));
        assert_eq!((photo.plane, photo.cell, photo.corner), (Plane::Swiss, cell, corner));
        assert_eq!(photo.tiles() as u32, columns.div_ceil(side) * rows.div_ceil(side));
        wrong += off(&read, &meant, &format!("{shape:?}"));
        cells += read.len();
        tiles += photo.tiles();
        // It is no survey, and says so.
        assert_eq!(
            Survey::new(&file, file.len() as u64, 1 << 20).map(|_| ()).unwrap_err().why,
            Why::Unsupported("a tag that is not known here")
        );
    }
    // What is exactly between two numbers can go either way, and with that all that is made of it.
    assert!(tiles > 500 && 1000 * wrong < 3 * 3 * cells, "{wrong} of 3 x {cells} numbers in {tiles} tiles are not the nearest ones");
}

/// A tile can say itself how fine its waves are told and which codes it has, all of that or a part. What it says counts for it alone, and what it
/// does not say is as all have it.
#[test]
fn e2e_what_a_tile_says_itself_goes_before_what_all_have() {
    let mut r = Random(4);
    let common = Tables::random(&mut r, 20);
    let own = Tables::random(&mut r, 20);
    assert!((0..2).all(|i| own.steps[i] != common.steps[i]));
    let shape = Shape { columns: 64, rows: 16, ..SMALL };
    // Which steps and which codes each of the four tiles brings along, and whose it has then.
    let brings: [(bool, bool); 4] = [(true, false), (false, true), (true, true), (false, false)];
    let (mut streams, mut meant) = (Vec::new(), Vec::new());
    for (steps, codes) in brings {
        let its = Tables { steps: if steps { own.steps } else { common.steps }, ..if codes { own.clone() } else { common.clone() } };
        let tile = Tile::random(&mut r, 16, true, &its);
        let said = [if steps { own.steps() } else { vec![] }, if codes { own.codes() } else { vec![] }].concat();
        streams.push([&[0xff, 0xd8], said.as_slice(), &tile.plan(), &Tile::scan(), &tile.cells(&its), &[0xff, 0xd9]].concat());
        meant.push(tile.colours(&its));
    }
    let (_, read) = all(&File::new(&shape, shared(&[common.steps(), common.codes()]), streams).write(), 1 << 20).unwrap();
    for (tile, (meant, brings)) in meant.iter().zip(brings).enumerate() {
        let read: Vec<[u8; 3]> = (0..256).map(|n| read[n / 16 * 64 + tile * 16 + n % 16]).collect();
        off(&read, meant, &format!("a tile that brings {brings:?}"));
    }
}

/// What macOS's own sips has packed (`tests/data/ask_jpeg.py`) comes out as it was, but for what is lost on the way.
#[test]
fn e2e_what_another_program_packed_as_jpeg_comes_back() {
    let line = |line: &str| -> Vec<u8> { (0..line.len() / 2).map(|i| u8::from_str_radix(&line[2 * i..2 * i + 2], 16).unwrap()).collect() };
    let mut lines = include_str!("data/jpeg.txt").lines().skip(1).map(line);
    let tables = lines.next().unwrap();
    let shape = Shape { columns: 64, rows: 48, ..SMALL };
    let (_, read) = all(&File::new(&shape, tables, lines.collect()).write(), 1 << 20).unwrap();
    let mut worst = 0;
    let mut sum = 0.0;
    for (n, colour) in read.iter().enumerate() {
        // The formula of that script.
        let (x, y) = (n as i32 % 64, n as i32 / 64);
        let step = if x + y > 70 { 60 } else { 0 };
        for (read, own) in colour.iter().zip([40 + 2 * x + step, 200 - 3 * y, 90 + x + y - step / 2]) {
            let off = i32::from(*read) - own;
            // (On the edge four cells have one colour.)
            worst = worst.max(if (69..=72).contains(&(x + y)) { 0 } else { off.abs() });
            sum += f64::from(off * off);
        }
    }
    let off = (sum / (3.0 * read.len() as f64)).sqrt();
    assert!(worst < 12 && off < 4.0, "by {worst} at worst, by {off:.2} on average");
}

/// What the reader says to a small photo whose first tile is this stream, and how far behind its beginning.
fn first_tile(good: &File, stream: Vec<u8>) -> Result<(), (i64, Why)> {
    let file = good.with_tile(0, stream);
    all(&file.write(), 1 << 16).map(|_| ()).map_err(|refused| (refused.at as i64 - file.tile(0) as i64, refused.why))
}

#[test]
fn e2e_every_broken_rule_of_a_photo_is_named() {
    let mut r = Random(1);
    let (bad, not) = (Why::Malformed, Why::Unsupported);
    let refused = |file: &[u8]| all(file, 1 << 16).map(|(photo, _)| photo).unwrap_err();
    let (good, tables, ..) = photo(&mut r, &SMALL, 20);
    all(&good.write(), 1 << 16).unwrap();

    // The tags. All that are needed are missed, and what nobody knows is not passed over.
    for tag in
        [COLUMNS, 257, 258, 259, 262, 277, 284, TILE_COLUMNS, 323, TILES_AT, TILE_BYTES, 339, TABLES, SHARED, RANGE, SCALE, TIE, KEYS]
    {
        let file = good.without(tag);
        assert_eq!(refused(&file.write()), Refused { at: file.end(), why: Why::Missing }, "without {tag}");
    }
    for tag in [254, 273, 317, 338, 529, 531, 34_264, 65_000] {
        let file = good.with(tag, U16, words(&[1]));
        assert_eq!(refused(&file.write()), Refused { at: file.at(tag), why: not("a tag that is not known here") }, "{tag}");
    }
    let file = good.with(42_113, TEXT, b"0\0".to_vec());
    assert_eq!(refused(&file.write()), Refused { at: file.end(), why: not("a photo with a mark for nothing") });
    let colours = not("colours that are not brightness and two differences");
    for (tag, numbers, why) in [
        (258, vec![8, 8, 16], not("colours that have not 8 bits")),
        (258, vec![264, 8, 8], not("colours that have not 8 bits")),
        (259, vec![5], not("another compression than JPEG")),
        (259, vec![6], not("another compression than JPEG")),
        (262, vec![2], colours),
        (277, vec![1], colours),
        (284, vec![2], not("more than one number in a cell")),
        (339, vec![1, 1, 3], not("colours that are not whole numbers")),
        (SHARED, vec![2, 1], not("differences for other cells than one or four")),
        (SHARED, vec![4, 4], not("differences for other cells than one or four")),
        (TILE_COLUMNS, vec![32], not("tiles that are not square")),
    ] {
        let file = good.with(tag, U16, words(&numbers));
        assert_eq!(refused(&file.write()), Refused { at: file.numbers(tag), why }, "{tag}: {numbers:?}");
    }
    for i in 0..12 {
        let mut range = [0, 1, 255, 1, 128, 1, 255, 1, 128, 1, 255, 1];
        range[i] += 1;
        let file = good.with(RANGE, PARTS, longs(&range));
        assert_eq!(
            refused(&file.write()),
            Refused { at: file.numbers(RANGE), why: not("colours that do not reach from 0 to 255") },
            "{range:?}"
        );
    }
    let count = bad("another count of numbers than there should be");
    for (tag, kind, bytes) in
        [(258, U16, words(&[8, 8])), (SHARED, U16, words(&[2])), (RANGE, PARTS, longs(&[0, 1])), (339, U16, words(&[1]))]
    {
        let file = good.with(tag, kind, bytes);
        assert_eq!(refused(&file.write()), Refused { at: file.at(tag) + 4, why: count }, "{tag}");
    }

    // Tiles. One has 768 bytes unpacked, and may have 2,268 as it is in the file.
    let sizes: Vec<u32> = good.tiles.iter().map(|tile| tile.len() as u32).collect();
    for size in [0, 1, 2269, u32::MAX] {
        let file = good.with(TILE_BYTES, U32, longs(&[sizes[0], sizes[1], size, sizes[3]]));
        let why = not("a tile of a size that it should not have");
        assert_eq!(refused(&file.write()), Refused { at: file.numbers(TILE_BYTES) + 8, why }, "{size} bytes");
    }

    // Each byte belongs to one tile. With 25 of them that are the same one there are more bytes than the file has.
    let shape = Shape { columns: 80, rows: 80, ..SMALL };
    let (many, ..) = photo(&mut r, &shape, 20);
    all(&many.write(), 1 << 16).unwrap();
    let again = File { tiles: many.tiles[..1].to_vec(), ..many.with(TILE_BYTES, U32, longs(&[many.tiles[0].len() as u32; 25])) };
    let again = again.with(TILES_AT, U32, longs(&[again.tile(0) as u32; 25]));
    let file = again.write();
    assert!(many.tiles[0].len() < file.len() && file.len() < 25 * many.tiles[0].len(), "{} bytes", file.len());
    let why = bad("tiles that have more bytes together than the file");
    assert_eq!(refused(&file), Refused { at: again.numbers(TILE_BYTES), why });

    // Where it is: cells of whole centimetres that are square, on the plane.
    let why = not("cells that are not square, or not so many centimetres wide");
    for [across, up] in [[0.1, 0.2], [-0.1; 2], [0.0; 2], [0.005; 2], [0.125; 2], [10.01; 2], [f64::NAN; 2], [f64::INFINITY; 2]] {
        let file = good.with(SCALE, F64, floats(&[across, up, 0.0]));
        assert_eq!(refused(&file.write()), Refused { at: file.numbers(SCALE), why }, "{across} {up}");
    }
    let tied = |left: f64, up: f64| {
        let file = good.with(SCALE, F64, floats(&[1.0, 1.0, 0.0])).with(TIE, F64, floats(&[0.0, 0.0, 0.0, left, up, 0.0]));
        all(&file.write(), 1 << 16).map(|(photo, _)| photo.corner).map_err(|refused| (refused.at - file.numbers(TIE), refused.why))
    };
    // (It is 20 m wide and 18 m high.)
    for corner in [[2_480_000.0, 1_300_000.0], [2_839_980.0, 1_070_018.0], [2_600_000.25, 1_200_000.01]] {
        assert_eq!(tied(corner[0], corner[1]), Ok(corner));
    }
    for corner in
        [[2_479_999.0, 1_300_000.0], [2_839_981.0, 1_200_000.0], [2_600_000.0, 1_300_001.0], [2_600_000.0, 1_070_017.0], [f64::NAN; 2]]
    {
        assert_eq!(tied(corner[0], corner[1]), Err((0, bad("a photo that is not where its plane is"))), "{corner:?}");
    }
    for corner in [[2_600_000.005, 1_200_000.0], [2_600_000.0, 1_200_000.001]] {
        assert_eq!(tied(corner[0], corner[1]), Err((0, not("a photo that does not begin with a whole centimetre"))), "{corner:?}");
    }

    // What all tiles have in common.
    let common = |bytes: Vec<u8>| {
        let file = good.with(TABLES, BYTES, bytes);
        all(&file.write(), 1 << 16).map(|_| ()).map_err(|refused| (refused.at as i64 - file.numbers(TABLES) as i64, refused.why))
    };
    let whole = shared(&[tables.steps(), tables.codes()]);
    let long = whole.len();
    assert_eq!(common(whole.clone()), Ok(()));
    assert_eq!(common(whole[..long - 1].to_vec()), Err((long as i64 - 1, Why::Truncated)));
    assert_eq!(common([whole.as_slice(), &[0]].concat()), Err((long as i64, bad("more after the end"))));
    assert_eq!(common(whole[2..].to_vec()), Err((0, bad("something else than a JPEG stream"))));
    assert_eq!(common(shared(&[tables.steps(), vec![0]])), Err((140, bad("something between the parts of a stream"))));
    assert_eq!(common(shared(&[part(0xfe, b"by hand")])), Err((2, not("a part of a picture that is not known here"))));
}

#[test]
fn e2e_every_broken_rule_of_a_jpeg_stream_is_named() {
    let mut r = Random(9);
    let (bad, not) = (Why::Malformed, Why::Unsupported);
    let tables = Tables::random(&mut r, 1);
    let nothing = Tile { side: 16, shared: true, blocks: vec![[0; 64]; 6] };
    let good = File::new(&Shape { columns: 16, rows: 16, ..SMALL }, shared(&[tables.steps()]), vec![nothing.write(&tables)]);
    let read = |parts: &[&[u8]]| first_tile(&good, [&[0xff, 0xd8], parts.concat().as_slice()].concat());
    let (plan, codes, scan, cells, end) = (nothing.plan(), tables.codes(), Tile::scan(), nothing.cells(&tables), [0xff, 0xd9]);
    assert_eq!(read(&[&plan, &codes, &scan, &cells, &end]), Ok(()));
    assert_eq!(read(&[&codes, &plan, &tables.steps(), &scan, &cells, &end]), Ok(()), "tables may come at any place, and again");
    let behind = |parts: &[&[u8]]| 2 + parts.iter().map(|part| part.len() as i64).sum::<i64>();

    // Its parts.
    let unknown = not("a part of a picture that is not known here");
    for what in [0x01, 0xc1, 0xc2, 0xc3, 0xc9, 0xcc, 0xd0, 0xd8, 0xdd, 0xe0, 0xee, 0xfe] {
        assert_eq!(read(&[&codes, &part(what, &[0, 1]), &plan, &scan, &cells, &end]), Err((behind(&[&codes]), unknown)), "{what:x}");
    }
    assert_eq!(read(&[&plan, &plan, &codes, &scan, &cells, &end]), Err((behind(&[&plan]), unknown)));
    assert_eq!(read(&[&plan, &codes, &end, &end]), Err((behind(&[&plan, &codes]), unknown)));
    assert_eq!(read(&[&codes, &scan, &cells, &end]), Err((behind(&[&codes]), bad("cells before anything is said of them"))));
    assert_eq!(read(&[&plan, &scan, &cells, &end]), Err((behind(&[&plan]), bad("cells whose tables are not there"))));
    assert_eq!(
        read(&[&plan, &[0xff, 0xff], &codes, &scan, &cells, &end]),
        Err((behind(&[&plan]), bad("something between the parts of a stream")))
    );

    // What is said of it.
    let planned = |at: usize, byte: u8| {
        let mut plan = plan.clone();
        plan[4 + at] = byte;
        read(&[&plan, &codes, &scan, &cells, &end])
    };
    let (size, other) = (bad("a tile of another size than it says"), not("differences for other cells than the file says"));
    for (at, byte, why) in [
        (0, 12, not("colours that have not 8 bits")),
        (1, 1, size),
        (2, 8, size),
        (4, 32, size),
        (5, 1, not("colours that are not brightness and two differences")),
        (5, 4, not("colours that are not brightness and two differences")),
        (7, 0x11, other),
        (7, 0x21, other),
        (10, 0x22, other),
        (13, 0x12, other),
        (8, 2, bad("cells whose tables are not there")),
    ] {
        assert_eq!(planned(at, byte), Err((2, why)), "{byte} at {at}");
    }
    let short = |part: &[u8], long: usize| [&part[..2], &(long as u16).to_be_bytes(), &part[4..2 + long]].concat();
    for (long, at) in [(16, 20), (8, 12), (2, 6)] {
        let why = bad("a part that is shorter than what is in it");
        assert_eq!(read(&[&short(&plan, long), &codes, &scan, &cells, &end]), Err((at, why)), "{long}");
    }
    assert_eq!(read(&[&[0xff, 0xc0, 0, 1], &codes, &scan]), Err((4, bad("a part that is shorter than what is in it"))));
    let longer = |own: &[u8]| part(own[1], &[&own[4..], &[0]].concat());
    assert_eq!(read(&[&longer(&plan), &codes, &scan, &cells, &end]), Err((21, bad("a part that is longer than what is in it"))));
    let at = behind(&[&plan, &codes]);
    assert_eq!(read(&[&plan, &codes, &longer(&scan), &cells, &end]), Err((at + 14, bad("a part that is longer than what is in it"))));

    // What is said before the cells.
    for (place, byte, why) in [
        (0, 1, not("a picture that comes in more than one piece")),
        (1, 2, bad("cells in another order than was said")),
        (3, 1, bad("cells in another order than was said")),
        (2, 0x20, bad("cells whose tables are not there")),
        (4, 0x12, bad("cells whose tables are not there")),
        (7, 1, not("a picture that comes in more than one piece")),
        (8, 5, not("a picture that comes in more than one piece")),
        (9, 1, not("a picture that comes in more than one piece")),
    ] {
        let mut scan = scan.clone();
        scan[4 + place] = byte;
        assert_eq!(read(&[&plan, &codes, &scan, &cells, &end]), Err((at, why)), "{byte} at {place}");
    }

    // Tables: of 8 bits, two of each kind, with no more codes than there are and none for what cannot be.
    let own = |table: &[u8]| read(&[table, &plan, &codes, &scan, &cells, &end]);
    let more = not("tables for more than 8 bits, or more than two");
    for (what, first) in [(0xdb, 0x02), (0xdb, 0x10), (0xc4, 0x02), (0xc4, 0x13), (0xc4, 0x20)] {
        assert_eq!(own(&part(what, &[&[first], [1; 64].as_slice()].concat())), Err((6, more)), "{what:x} {first:x}");
    }
    assert_eq!(own(&part(0xdb, &[&[0], [1; 63].as_slice(), &[0]].concat())), Err((6, bad("waves in steps of nothing"))));
    assert_eq!(own(&part(0xdb, &[&[0], [1; 63].as_slice()].concat())), Err((70, bad("a part that is shorter than what is in it"))));
    let codes_of = |kind: u8, counts: &[(usize, u8)], values: &[u8]| {
        let mut all = [0; 16];
        counts.iter().for_each(|(long, count)| all[long - 1] = *count);
        own(&part(0xc4, &[&[kind], all.as_slice(), values].concat()))
    };
    assert_eq!(codes_of(0x00, &[(1, 1), (2, 1)], &[0, 11]), Ok(()));
    assert_eq!(codes_of(0x10, &[(1, 1), (16, 3)], &[0, 0xf0, 0x1a, 0xfa]), Ok(()));
    let many = bad("more codes than there are");
    assert_eq!(codes_of(0x00, &[(1, 2)], &[0, 1]), Err((6, many)), "one that is nothing but ones");
    assert_eq!(codes_of(0x00, &[(1, 1), (2, 2)], &[0, 1, 2]), Err((6, many)));
    assert_eq!(codes_of(0x10, &[(16, 255), (3, 7), (4, 2)], &[1; 264]), Err((6, many)));
    let wrong = bad("a code for what is not there with 8 bits");
    for (kind, value) in [(0x00, 12), (0x00, 0x10), (0x10, 0x0b), (0x10, 0x10), (0x10, 0xe0), (0x10, 0xff)] {
        assert_eq!(codes_of(kind, &[(2, 1)], &[value]), Err((6, wrong)), "{kind:x} {value:x}");
    }

    // The cells themselves, with codes that are easy to write down. For a first wave: 0 for no other one than before, 10 for a number of
    // eleven bits. For the others: 0 for no more, 10 for a one, 110 for fifteen that are nothing and a one, 1110 for sixteen that are.
    let easy = [
        part(0xc4, &[&[0x00], [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].as_slice(), &[0, 11]].concat()),
        part(0xc4, &[&[0x10], [1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].as_slice(), &[0, 0x01, 0xf1, 0xf0]].concat()),
        part(0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]),
    ]
    .concat();
    let before = behind(&[&plan, &easy]);
    let bits = |bits: &str, end: &[u8]| {
        let mut out = Bits::default();
        bits.bytes().filter(|bit| *bit != b' ').for_each(|bit| out.put(u32::from(bit - b'0'), 1));
        read(&[&plan, &easy, &[out.finish(), end.to_vec()].concat()]).map_err(|(at, why)| (at - before, why))
    };
    let blocks = |n: usize| "00".repeat(n);
    assert_eq!(bits(&format!("{} 1111", blocks(6)), &end), Ok(()));
    let more = bad("more cells than there should be");
    assert_eq!(bits(&format!("{} 1110", blocks(6)), &end), Err((2, more)), "what fills up the last byte");
    assert_eq!(bits(&format!("{} 1111 11111111", blocks(6)), &[0, 0xff, 0xd9]).unwrap_err().1, more);
    assert_eq!(bits(&format!("{} 1111", blocks(6)), &[0xff, 0xd9, 0]), Err((2, bad("more after the end"))));
    assert_eq!(bits(&format!("{} 1111", blocks(6)), &[0xff, 0xd0]), Err((2, bad("more after the end"))));
    assert_eq!(bits(&format!("{} 1111", blocks(6)), &[0xff]), Err((2, Why::Truncated)));
    // It ends in a block, with another part behind it or without.
    assert_eq!(bits(&blocks(4), &end), Err((1, bad("cells that end too early"))));
    assert_eq!(bits(&blocks(4), &[]), Err((1, Why::Truncated)));
    assert_eq!(bits(&format!("{} 10 111111", blocks(4)), &end), Err((2, bad("cells that end too early"))), "in a number");
    // 63 waves: as many as there are, and one more.
    assert_eq!(bits(&format!("0 {} {}", "10 1 ".repeat(63), blocks(5)), &end), Ok(()));
    let beyond = bad("more waves than a block has");
    let ones = |n: usize| "10 1 ".repeat(n);
    for run in [
        "110 1 ".repeat(4),
        format!("{} 1110", ones(48)),
        "1110".repeat(4),
        format!("{} 110 1", ones(48)),
        // (Sixteen that are nothing up to the last one: that a block ends has a code of its own.)
        format!("{} 1110", ones(47)),
    ] {
        assert_eq!(bits(&format!("0 {run} {}", "1".repeat(256)), &[]).unwrap_err().1, beyond, "{run}");
    }
    assert_eq!(bits(&format!("0 {} 110 1 {} 1111", ones(47), blocks(5)), &end), Ok(()), "fifteen, and the last one is something");
    assert_eq!(
        bits(&format!("0 1110 1110 1110 {} 0 {} ", "10 1".repeat(14), blocks(5)), &[]).unwrap_err().1,
        Why::Truncated,
        "62 of them are fine"
    );
    // 1111 is no code.
    assert_eq!(bits(&format!("0 1111 {}", "0".repeat(27)), &end).unwrap_err().1, bad("a code that stands for nothing"));
    // Twice as bright as white, and more.
    let step = "10 11111111111";
    assert_eq!(bits(&format!("{step} 0 {} 11", blocks(4)), &end).map_err(|(_, why)| why), Err(bad("cells that end too early")));
    let brighter = bits(&format!("{step} 0 {step} 0 {}", "0".repeat(60)), &end);
    assert_eq!(brighter.unwrap_err().1, bad("cells that are brighter than white, or darker than black"));
}

/// A wrong bit in a photo gives other colours, or none, and never a panic.
#[test]
fn e2e_a_damaged_photo_gives_colours_or_nothing() {
    let mut r = Random(7);
    for shared in [true, false] {
        let (good, _, _, _) = photo(&mut r, &Shape { shared, ..SMALL }, 20);
        let tiles = good.tile(0);
        let mut file = good.write();
        let (whole, colours) = all(&file, 1 << 16).unwrap();
        let (mut others, mut changed) = (0, 0);
        for bit in 0..8 * file.len() {
            file[bit / 8] ^= 1 << (bit % 8);
            match all(&file, 1 << 16) {
                Ok((other, read)) => {
                    others += u32::from(other != whole);
                    changed += u32::from(bit / 8 >= tiles && read != colours);
                }
                Err(refused) => assert!(refused.at <= file.len(), "{refused}"),
            }
            file[bit / 8] ^= 1 << (bit % 8);
        }
        // (JPEG has no checksum, so a wrong bit can go unnoticed. That is a known flaw.)
        assert!(others > 10 && changed > 100, "{others} other photos, {changed} with other colours");
        // Whatever is cut off is missed.
        for end in 0..file.len() {
            assert_eq!(all(&file[..end], 1 << 16).map(|_| ()), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
        }
        for tile in &good.tiles {
            for end in 0..tile.len() {
                assert_eq!(
                    first_tile(&good, tile[..end].to_vec()).unwrap_err().1,
                    if 512 * end < 768 { Why::Unsupported("a tile of a size that it should not have") } else { Why::Truncated }
                );
            }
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
fn e2e_memory_for_a_photo_is_bounded_by_the_caller() {
    let mut r = Random(11);
    let shape = Shape { columns: 250, rows: 200, side: 64, ..SMALL };
    let (good, ..) = photo(&mut r, &shape, 20);
    let file = good.write();
    let size = file.len() as u64;
    // Where the tiles are, one as it is in the file, and twice what it is unpacked.
    let unpacked = 3 * 64 * 64;
    let needed = 8 * 16 + 2 * unpacked + unpacked + 1500;
    assert_eq!(Photo::new(&file, size, needed - 1).map(|_| ()).unwrap_err().why, Why::TooLarge);
    let held = HeldScope::begin();
    let photo = Photo::new(&file, size, needed).unwrap();
    let mut room = Room::default();
    let mut read = |tile: usize| {
        let range = photo.range(tile);
        photo.read(tile, &file[range.start as usize..range.end as usize], &mut room).unwrap().colours.len()
    };
    assert_eq!(read(0), 64 * 64);
    assert!(held.peak() <= needed as i64, "{} bytes", held.peak());
    let again = AllocScope::begin();
    assert_eq!((1..photo.tiles()).map(&mut read).sum::<usize>(), 250 * 200 - 64 * 64);
    assert_eq!(again.allocs(), 0, "for tiles that follow");
}
