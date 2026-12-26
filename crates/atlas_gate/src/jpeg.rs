//! Pictures as JPEG has them (ITU-T T.81), as far as photos of the ground in TIFF files are packed so (TIFF's technical note 2): brightness
//! and two differences of colour, 8 bits each, blocks of 8 x 8 as sums of waves, and Huffman's codes. Of the differences there may be
//! one for each four cells.
//!
//! A tile of such a file is a picture of its own. What all of them have the same stands in the file once ([`Tables`]), and a tile
//! has the rest: here how fine its waves are told is said once, and each has codes that fit it.
//!
//! Colours come out as sRGB (JFIF's formulas). A difference that four cells share stands in the middle of them. From there to the next it
//! goes in a straight line, three quarters of the nearest one and a quarter of the next, both ways. That is what most programs show.

use crate::reader::Reader;
use crate::{Refused, Why};
use alloc::vec::Vec;

/// Cells along a side of a block.
const BLOCK: usize = 8;

/// The most bytes of colours that one byte can stand for: a block takes two bits at least, and with one difference for four cells six blocks are
/// 16 x 16 cells of three bytes.
pub const DENSEST: u64 = 512;

// What the parts of a stream are, behind a byte 255.
const PICTURE: u8 = 0xc0;
const CODES: u8 = 0xc4;
const BEGIN: u8 = 0xd8;
const END: u8 = 0xd9;
const SCAN: u8 = 0xda;
const STEPS: u8 = 0xdb;

/// In which order the waves of a block stand: number of the row, times 8, and of the column.
const ORDER: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56,
    57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Half the cosine of so many sixteenths of half a turn.
const HALF_COS: [f32; 9] = [0.5, 0.490_392_64, 0.461_939_77, 0.415_734_8, 0.353_553_4, 0.277_785_12, 0.191_341_72, 0.097_545_16, 0.0];

/// How much of each wave is in each cell of a line.
const WAVES: [[f32; BLOCK]; BLOCK] = {
    // (The first one is no wave but the same everywhere.)
    let mut waves = [[HALF_COS[4]; BLOCK]; BLOCK];
    let mut wave = 1;
    while wave < BLOCK {
        let mut cell = 0;
        while cell < BLOCK {
            let turn = (2 * cell + 1) * wave % 32;
            let turn = if turn > 16 { 32 - turn } else { turn };
            waves[wave][cell] = if turn > 8 { -HALF_COS[16 - turn] } else { HALF_COS[turn] };
            cell += 1;
        }
        wave += 1;
    }
    waves
};

/// So many bits are looked up at once.
const AT_ONCE: u32 = 9;

/// Which value a code stands for.
#[derive(Clone, Debug, PartialEq)]
struct Codes {
    /// For all beginnings of so many bits: the value, and above it how long its code is. 0 if that is longer.
    short: [u16; 1 << AT_ONCE],
    /// For each length the first code behind those that are so long, filled up to 16 bits, and what has to be added to a code
    /// to get the number of its value.
    behind: [u32; 17],
    add: [i32; 17],
    values: [u8; 256],
}

impl Codes {
    /// `counts` are how many codes there are of 1 to 16 bits, and `values` stand in the order of the codes. `None` if there are more
    /// codes than so many bits have. (One of nothing but ones is none, says the book.)
    fn new(counts: &[u8], values: &[u8]) -> Option<Self> {
        let mut codes = Self { short: [0; 1 << AT_ONCE], behind: [0; 17], add: [0; 17], values: [0; 256] };
        codes.values.get_mut(..values.len())?.copy_from_slice(values);
        let (mut code, mut number) = (0u32, 0usize);
        for (long, count) in (1u32..).zip(counts) {
            code <<= 1;
            codes.add[long as usize] = number as i32 - code as i32;
            for _ in 0..*count {
                if code + 1 >= 1 << long {
                    return None;
                }
                if long <= AT_ONCE {
                    let from = (code << (AT_ONCE - long)) as usize;
                    codes.short[from..from + (1 << (AT_ONCE - long))].fill((long as u16) << 8 | u16::from(codes.values[number]));
                }
                code += 1;
                number += 1;
            }
            codes.behind[long as usize] = code << (16 - long);
        }
        Some(codes)
    }
}

/// What the pictures of a file have in common, or one of them for itself: how fine each wave is told, and codes. There are two of
/// each, for the first wave of a block and for all others the codes, and mostly for brightness and for colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    steps: [Option<[u8; 64]>; 2],
    firsts: [Option<Codes>; 2],
    others: [Option<Codes>; 2],
}

impl Tables {
    /// Reads them out of a stream that has nothing else in it.
    pub fn new(input: &[u8]) -> Result<Self, Refused> {
        let mut tables = Self::default();
        let mut r = begun(input)?;
        loop {
            let at = r.at;
            match marker(&mut r)? {
                END if r.at == input.len() => return Ok(tables),
                END => return Err(Refused { at: r.at, why: Why::Malformed("more after the end") }),
                what => tables.take(what, at, &mut r)?,
            }
        }
    }

    /// Takes the part of a stream that begins at a place, if it is tables. It takes the place of those with the same number.
    fn take(&mut self, what: u8, at: usize, r: &mut Reader<'_>) -> Result<(), Refused> {
        if what != STEPS && what != CODES {
            return Err(Refused { at, why: Why::Unsupported("a part of a picture that is not known here") });
        }
        let mut part = part(r)?;
        while part.at < part.input.len() {
            let at = part.at;
            let refuse = |why: Why| Err(Refused { at, why });
            // What kind it is, and which number it has.
            let [kind, number] = [|byte: u8| byte >> 4, |byte: u8| byte & 15].map(|half| half(part.input[at]));
            part.at += 1;
            if number > 1 || kind > 1 {
                return refuse(Why::Unsupported("tables for more than 8 bits, or more than two"));
            }
            let number = usize::from(number);
            if what == STEPS {
                if kind != 0 {
                    return refuse(Why::Unsupported("tables for more than 8 bits, or more than two"));
                }
                let steps: [u8; 64] = part.bytes(64)?.try_into().unwrap_or([0; 64]);
                if steps.contains(&0) {
                    return refuse(Why::Malformed("waves in steps of nothing"));
                }
                self.steps[number] = Some(steps);
                continue;
            }
            let counts = part.bytes(16)?;
            let values = part.bytes(counts.iter().map(|count| usize::from(*count)).sum())?;
            // A value says how many bits come next, and in all but the first of a block how many waves before that one are nothing.
            let possible = |value: &u8| if kind == 0 { *value <= 11 } else { matches!(value & 15, 1..=10) || matches!(value, 0 | 0xf0) };
            if !values.iter().all(possible) {
                return refuse(Why::Malformed("a code for what is not there with 8 bits"));
            }
            let Some(codes) = Codes::new(counts, values) else {
                return refuse(Why::Malformed("more codes than there are"));
            };
            (if kind == 0 { &mut self.firsts } else { &mut self.others })[number] = Some(codes);
        }
        Ok(())
    }

    /// Unpacks a picture that is so many cells wide and high, both a multiple of 16: row by row, red, green and blue of each. It has one
    /// difference of colour for four cells if `shared` says so, else one for each. The input is all of its stream.
    ///
    /// Memory is reserved in `planes` and `cells`, if they have not as much already.
    pub fn read(
        &self,
        input: &[u8],
        size: [usize; 2],
        shared: bool,
        planes: &mut Vec<u8>,
        cells: &mut Vec<[u8; 3]>,
    ) -> Result<(), Refused> {
        let [columns, rows] = size;
        assert!(columns % 16 == 0 && rows % 16 == 0, "tiles of a TIFF file are so wide");
        // Those of the picture itself come on top of those that all have.
        let mut own = None;
        let mut r = begun(input)?;
        let mut parts = None;
        let (planned, mut bits) = loop {
            let at = r.at;
            match marker(&mut r)? {
                PICTURE if parts.is_none() => parts = Some(plan(part(&mut r)?, at, size, shared)?),
                SCAN => {
                    let Some(parts) = parts else {
                        return Err(Refused { at, why: Why::Malformed("cells before anything is said of them") });
                    };
                    let tables = own.as_ref().unwrap_or(self);
                    let codes = scan(part(&mut r)?, parts, at)?;
                    break (tables.for_all(codes, parts.map(|[_, steps]| steps.into()), at)?, Bits { input, at: r.at, held: 0, bits: 0 });
                }
                what => own.get_or_insert_with(|| self.clone()).take(what, at, &mut r)?,
            }
        };
        // Brightness first, then both differences.
        let small = if shared { [columns / 2, rows / 2] } else { size };
        enough(planes, columns * rows + 2 * small[0] * small[1]);
        let (light, colour) = planes.split_at_mut(columns * rows);
        let (blue, red) = colour.split_at_mut(small[0] * small[1]);
        let mut planes = [(light, columns), (blue, small[0]), (red, small[0])];
        // Each first wave is told by how much it is more than that of the block before.
        let mut before = [0i32; 3];
        for y in 0..small[1] / BLOCK {
            for x in 0..small[0] / BLOCK {
                for ((plane, wide), (tables, before)) in planes.iter_mut().zip(planned.iter().zip(&mut before)) {
                    let across = if *wide > small[0] { 2 } else { 1 };
                    for part in 0..across * across {
                        let (x, y) = (across * x + part % across, across * y + part / across);
                        let waves = bits.block(tables, before)?;
                        put(&waves, &mut plane[y * BLOCK * *wide + x * BLOCK..], *wide);
                    }
                }
            }
        }
        bits.end()?;
        enough(cells, columns * rows);
        let [light, blue, red] = planes.map(|(plane, _)| &*plane);
        colours(light, [blue, red], columns, shared, cells);
        Ok(())
    }

    /// The tables that brightness and both differences use.
    fn for_all(&self, codes: [[usize; 2]; 3], steps: [usize; 3], at: usize) -> Result<[Its<'_>; 3], Refused> {
        let its = |i: usize| match (&self.firsts[codes[i][0]], &self.others[codes[i][1]], &self.steps[steps[i]]) {
            (Some(firsts), Some(others), Some(steps)) => Ok(Its { firsts, others, steps }),
            _ => Err(Refused { at, why: Why::Malformed("cells whose tables are not there") }),
        };
        Ok([its(0)?, its(1)?, its(2)?])
    }
}

/// The tables that one of the three uses.
#[derive(Clone, Copy)]
struct Its<'a> {
    firsts: &'a Codes,
    others: &'a Codes,
    steps: &'a [u8; 64],
}

/// The first bytes of a stream, and what comes behind them.
fn begun(input: &[u8]) -> Result<Reader<'_>, Refused> {
    let mut r = Reader { input, at: 0, short: Why::Truncated };
    if r.bytes(2)? != [255, BEGIN] {
        return Err(Refused { at: 0, why: Why::Malformed("something else than a JPEG stream") });
    }
    Ok(r)
}

/// What comes next.
fn marker(r: &mut Reader<'_>) -> Result<u8, Refused> {
    let at = r.at;
    match r.bytes(2)? {
        [255, what @ 1..=254] => Ok(*what),
        _ => Err(Refused { at, why: Why::Malformed("something between the parts of a stream") }),
    }
}

/// A part of the stream, which says itself how long it is.
fn part<'a>(r: &mut Reader<'a>) -> Result<Reader<'a>, Refused> {
    let short = Why::Malformed("a part that is shorter than what is in it");
    let at = r.at;
    let long = usize::from(r.u16_big()?);
    if long < 2 {
        return Err(Refused { at, why: short });
    }
    let from = r.at;
    r.bytes(long - 2)?;
    Ok(Reader { input: &r.input[..r.at], at: from, short })
}

/// Nothing may be left of a part.
fn all_of(part: &Reader<'_>) -> Result<(), Refused> {
    if part.at < part.input.len() {
        return Err(Refused { at: part.at, why: Why::Malformed("a part that is longer than what is in it") });
    }
    Ok(())
}

/// Reads what is said of a picture, which has to be of this size: what each of the three is called, and which steps it has.
fn plan(mut part: Reader<'_>, at: usize, [columns, rows]: [usize; 2], shared: bool) -> Result<[[u8; 2]; 3], Refused> {
    let refuse = |why: Why| Err(Refused { at, why });
    if part.bytes(1)? != [8] {
        return refuse(Why::Unsupported("colours that have not 8 bits"));
    }
    let [high, wide] = [part.u16_big()?, part.u16_big()?].map(usize::from);
    if [wide, high] != [columns, rows] {
        return refuse(Why::Malformed("a tile of another size than it says"));
    }
    if part.bytes(1)? != [3] {
        return refuse(Why::Unsupported("colours that are not brightness and two differences"));
    }
    let mut three = [[0; 2]; 3];
    for (i, one) in three.iter_mut().enumerate() {
        let [name, sides, steps] = <[u8; 3]>::try_from(part.bytes(3)?).unwrap_or_default();
        if sides != if i == 0 && shared { 0x22 } else { 0x11 } {
            return refuse(Why::Unsupported("differences for other cells than the file says"));
        }
        if steps > 1 {
            return refuse(Why::Malformed("cells whose tables are not there"));
        }
        *one = [name, steps];
    }
    all_of(&part)?;
    Ok(three)
}

/// Reads what is said before the cells: which codes each of the three has, for the first wave and for the others. All of them have
/// to come, in the same order, and whole.
fn scan(mut part: Reader<'_>, parts: [[u8; 2]; 3], at: usize) -> Result<[[usize; 2]; 3], Refused> {
    let refuse = |why: Why| Err(Refused { at, why });
    if part.bytes(1)? != [3] {
        return refuse(Why::Unsupported("a picture that comes in more than one piece"));
    }
    let mut codes = [[0; 2]; 3];
    for (own, [name, _]) in codes.iter_mut().zip(parts) {
        let [named, both] = <[u8; 2]>::try_from(part.bytes(2)?).unwrap_or_default();
        if named != name {
            return refuse(Why::Malformed("cells in another order than was said"));
        }
        *own = [both >> 4, both & 15].map(usize::from);
        if own.iter().any(|number| *number > 1) {
            return refuse(Why::Malformed("cells whose tables are not there"));
        }
    }
    if part.bytes(3)? != [0, 63, 0] {
        return refuse(Why::Unsupported("a picture that comes in more than one piece"));
    }
    all_of(&part)?;
    Ok(codes)
}

/// The waves of a block, line by line, and in how many of the 8 lines there are any.
struct Waves {
    waves: [f32; 64],
    lines: usize,
}

/// The cells of a stream, bit by bit.
struct Bits<'a> {
    input: &'a [u8],
    /// Behind the bytes that were taken.
    at: usize,
    /// The next ones, the first of them in the highest bit. Behind them are zeros.
    held: u64,
    bits: u32,
}

impl Bits<'_> {
    /// Takes as many as there is room for.
    fn fill(&mut self) {
        while self.bits <= 56 {
            // (Behind a 255 that belongs to the cells is a 0.)
            let (byte, long) = match self.input.get(self.at) {
                Some(255) if self.input.get(self.at + 1) == Some(&0) => (255, 2),
                Some(255) | None => return,
                Some(byte) => (*byte, 1),
            };
            self.held |= u64::from(byte) << (56 - self.bits);
            self.bits += 8;
            self.at += long;
        }
    }

    /// Takes so many, if there are as many.
    fn take(&mut self, bits: u32) -> Result<(), Refused> {
        if bits > self.bits {
            return Err(self.short());
        }
        self.held <<= bits;
        self.bits -= bits;
        Ok(())
    }

    /// There are no more.
    fn short(&self) -> Refused {
        let why = if self.at + 1 < self.input.len() { Why::Malformed("cells that end too early") } else { Why::Truncated };
        Refused { at: self.at, why }
    }

    /// The value of the next code.
    fn value(&mut self, codes: &Codes) -> Result<u8, Refused> {
        // (Enough for this code and the number behind it, of 11 bits at most.)
        if self.bits < 32 {
            self.fill();
        }
        let next = (self.held >> 48) as u32;
        let short = codes.short[(next >> (16 - AT_ONCE)) as usize];
        if short != 0 {
            self.take(u32::from(short >> 8))?;
            return Ok(short as u8);
        }
        let Some(long) = (AT_ONCE as usize + 1..=16).find(|long| next < codes.behind[*long]) else {
            return Err(if self.bits < 16 {
                self.short()
            } else {
                Refused { at: self.at, why: Why::Malformed("a code that stands for nothing") }
            });
        };
        self.take(long as u32)?;
        let number = (next >> (16 - long)) as i32 + codes.add[long];
        Ok(codes.values[number as usize & 255])
    }

    /// A number of so many bits, 1 to 11. Its first one says whether it is positive.
    fn number(&mut self, bits: u32) -> Result<i32, Refused> {
        let number = (self.held >> (64 - bits)) as i32;
        self.take(bits)?;
        Ok(if number >> (bits - 1) == 0 { number - (1 << bits) + 1 } else { number })
    }

    /// The waves of the next block. Its first one is told by how much it is more than the one `before`.
    fn block(&mut self, its: &Its<'_>, before: &mut i32) -> Result<Waves, Refused> {
        let mut block = Waves { waves: [0.0; 64], lines: 1 };
        let bits = self.value(its.firsts)?;
        if bits > 0 {
            *before += self.number(bits.into())?;
        }
        // (With 8 bits there is nothing beyond 1024 steps of one.)
        if before.unsigned_abs() > 2047 {
            return Err(Refused { at: self.at, why: Why::Malformed("cells that are brighter than white, or darker than black") });
        }
        block.waves[0] = *before as f32 * f32::from(its.steps[0]);
        let mut wave = 1;
        while wave < 64 {
            let value = self.value(its.others)?;
            if value == 0 {
                break;
            }
            let (nothing, bits) = (usize::from(value >> 4), u32::from(value & 15));
            wave += nothing;
            if wave > 63 || wave == 63 && bits == 0 {
                return Err(Refused { at: self.at, why: Why::Malformed("more waves than a block has") });
            }
            // (Sixteen that are nothing, if there are no bits.)
            if bits > 0 {
                let place = usize::from(ORDER[wave]);
                block.waves[place] = self.number(bits)? as f32 * f32::from(its.steps[wave]);
                block.lines = block.lines.max(place / BLOCK + 1);
            }
            wave += 1;
        }
        Ok(block)
    }

    /// Behind the last block only ones fill up its byte. Then the stream ends.
    fn end(mut self) -> Result<(), Refused> {
        self.fill();
        let refuse = |why: Why| Err(Refused { at: self.at, why });
        if self.bits > 7 || self.held != !(u64::MAX >> self.bits) {
            return refuse(Why::Malformed("more cells than there should be"));
        }
        match self.input.get(self.at..).unwrap_or_default() {
            [255, END] => Ok(()),
            [] | [255] => refuse(Why::Truncated),
            _ => refuse(Why::Malformed("more after the end")),
        }
    }
}

/// Adds up the waves of a block, and puts its cells where they belong, in lines of so many.
fn put(block: &Waves, out: &mut [u8], wide: usize) {
    // First along the lines of waves, then across them.
    let mut lines = [[0.0f32; BLOCK]; BLOCK];
    let of_waves = block.waves.chunks_exact(BLOCK);
    for (line, waves) in lines[..block.lines].iter_mut().zip(of_waves) {
        for (much, wave) in waves.iter().zip(&WAVES) {
            if *much != 0.0 {
                for (cell, wave) in line.iter_mut().zip(wave) {
                    *cell += much * wave;
                }
            }
        }
    }
    for (y, out) in out.chunks_mut(wide).take(BLOCK).enumerate() {
        // 0 is halfway between black and white. (And half of one, as what is behind the point is cut off.)
        let mut cells = [128.5f32; BLOCK];
        for (line, wave) in lines[..block.lines].iter().zip(&WAVES) {
            for (cell, one) in cells.iter_mut().zip(line) {
                *cell += one * wave[y];
            }
        }
        for (out, cell) in out.iter_mut().zip(cells) {
            *out = cell as u8;
        }
    }
}

// How much of a difference is in red, green and blue: 1.402, 0.344136, 0.714136 and 1.772, times 2^16.
const RED: i32 = 91_881;
const GREEN: [i32; 2] = [22_553, 46_802];
const BLUE: i32 = 116_130;

/// The colours of all cells, out of their brightness and the differences to blue and to red.
fn colours(light: &[u8], differences: [&[u8]; 2], columns: usize, shared: bool, out: &mut [[u8; 3]]) {
    let small = if shared { columns / 2 } else { columns };
    for (y, (light, out)) in light.chunks_exact(columns).zip(out.chunks_exact_mut(columns)).enumerate() {
        // The line of differences that a cell is in and the one next to it, or the same again on the border.
        let (near, next) = if shared { (y / 2, if y % 2 == 0 { (y / 2).saturating_sub(1) } else { y / 2 + 1 }) } else { (y, y) };
        let next = if next * small < differences[0].len() { next } else { near };
        let lines = differences.map(|plane| [near, next].map(|line| &plane[line * small..][..small]));
        for (x, (light, out)) in light.iter().zip(out).enumerate() {
            // A sixteenth is a step here.
            let [blue, red] = lines.map(|[near, next]| {
                let at = |x: usize| 3 * i32::from(near[x]) + i32::from(next[x]);
                let sixteenths = if shared {
                    let beside = if x % 2 == 0 { (x / 2).saturating_sub(1) } else { (x / 2 + 1).min(small - 1) };
                    3 * at(x / 2) + at(beside)
                } else {
                    4 * at(x)
                };
                sixteenths - 16 * 128
            });
            let light = i32::from(*light) << 20;
            let round = |colour: i32| ((colour + (1 << 19)) >> 20).clamp(0, 255) as u8;
            *out = [round(light + RED * red), round(light - GREEN[0] * blue - GREEN[1] * red), round(light + BLUE * blue)];
        }
    }
}

/// Makes room for so many.
fn enough<T: Copy + Default>(room: &mut Vec<T>, long: usize) {
    room.reserve_exact(long.saturating_sub(room.len()));
    room.resize(long, T::default());
}
