//! Outlines of letters out of a TrueType typeface (`.ttf`).

use crate::reader::Reader;
use crate::{Refused, Why};
use alloc::vec::Vec;
use atlas_text::{Curve, Typeface};

/// A part of the file: where it begins, and where it ends.
#[derive(Clone, Copy, Default)]
struct Table {
    at: usize,
    end: usize,
}

/// The tables that are read, in the order of their names.
const TABLES: [[u8; 4]; 7] = [*b"cmap", *b"glyf", *b"head", *b"hhea", *b"hmtx", *b"loca", *b"maxp"];

/// So deep a letter may be put together from others that are put together from others.
const DEPTH: u32 = 8;

/// Reads what a typeface has for some characters: their outlines, and how wide they are.
///
/// `limit` is how many places all outlines may go through or lean to, where a letter, and each part that
/// it is put together from, counts as one more. No more pieces than that come out. A character that is
/// not in the typeface is not in the result either: whoever asks has to look. Those beyond the first
/// 65,536 never are.
///
/// Memory is reserved four times: three times for the characters, and to the piece for the outlines.
pub fn typeface(file: &[u8], characters: &[char], limit: u32) -> Result<Typeface, Refused> {
    let file = File::new(file)?;
    let mut characters = characters.to_vec();
    characters.sort_unstable();
    characters.dedup();
    // First how many pieces there are, and which glyph says how wide each letter is.
    let (mut left, mut pieces) = (limit, 0u32);
    let (mut letters, mut glyphs) = (Vec::with_capacity(characters.len()), Vec::with_capacity(characters.len()));
    for character in characters {
        let Some(glyph) = file.glyph(character)? else { continue };
        let who = file.outline(glyph, 0, &mut left, &mut |_| pieces += 1)?;
        letters.push((character, 2 * u32::from(file.width(who).0), pieces));
        glyphs.push((glyph, who));
    }
    let (mut curves, mut left) = (Vec::with_capacity(pieces as usize), limit);
    for (glyph, who) in glyphs {
        // It goes to where the widths say that its leftmost place is. (In most typefaces it is there.)
        let leftmost = file.place(who)?.map_or(0, |place| i32::from(file.number(place.at, 1) as i16));
        let way = Way { scale: Way::SAME, by: [i32::from(file.width(who).1) - leftmost, 0] };
        file.moved(glyph, 0, &way, &mut left, &mut |curve| curves.push(curve))?;
    }
    let em = 2 * u32::from(file.em);
    Typeface::new(em, letters, curves).ok_or(Refused { at: file.bytes.len(), why: Why::Malformed("letters that are none") })
}

struct File<'a> {
    bytes: &'a [u8],
    /// Steps in the size of the type.
    em: u16,
    glyphs: u16,
    /// The outlines, and where in them that of each glyph begins.
    outlines: Table,
    begins: Table,
    /// Whether these take four bytes each and not two.
    wide: bool,
    /// How wide so many of the glyphs are. The others are as wide as the last one of these.
    widths: Table,
    metrics: u16,
    /// Which glyph each character is: ranges of characters.
    ranges: Table,
    /// How many there are.
    count: usize,
}

impl<'a> File<'a> {
    fn new(file: &'a [u8]) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let mut r = Reader { input: file, at: 0, short: Why::Truncated };
        match &r.u32_big()?.to_be_bytes() {
            [0, 1, 0, 0] | b"true" => {}
            b"OTTO" => return refuse(0, Why::Unsupported("outlines that are not TrueType's")),
            b"ttcf" => return refuse(0, Why::Unsupported("several typefaces in one file")),
            _ => return refuse(0, Why::Malformed("something else than a typeface")),
        }
        let count = usize::from(r.u16_big()?);
        // How to find a table by halving, which follows from their number.
        r.bytes(6)?;
        let directory = r.at + 16 * count;
        let mut tables = [Table::default(); TABLES.len()];
        let mut before = None;
        for _ in 0..count {
            let start = r.at;
            let name = r.bytes(4)?;
            let (sum, at, size) = (r.u32_big()?, r.u32_big()? as usize, r.u32_big()? as usize);
            if before.is_some_and(|before| before >= name) {
                return refuse(start, Why::Malformed("tables that are not in the order of their names"));
            }
            before = Some(name);
            if at < directory {
                return refuse(start + 8, Why::Malformed("a table where the list of them is"));
            }
            let end = at.saturating_add(size);
            if end > file.len() {
                return refuse(file.len(), Why::Truncated);
            }
            if let Ok(i) = TABLES.binary_search_by(|wanted| wanted.as_slice().cmp(name)) {
                if sum != sum_of(&file[at..end], TABLES[i] == *b"head") {
                    return refuse(at, Why::Damaged);
                }
                tables[i] = Table { at, end };
            }
        }
        if tables.iter().any(|table| table.end == 0) {
            return refuse(directory, Why::Missing);
        }
        let [characters, outlines, head, line, widths, begins, most] = tables;
        let within = |table: Table| Reader { input: &file[..table.end], at: table.at, short: Why::Malformed("a table that is too short") };

        let mut r = within(head);
        if r.u32_big()? != 0x1_0000 {
            return refuse(head.at, Why::Unsupported("a typeface of another version than 1.0"));
        }
        // Which version of this typeface it is, and a sum over all of the file.
        r.bytes(8)?;
        if r.u32_big()? != 0x5f0f_3cf5 {
            return refuse(head.at + 12, Why::Malformed("a typeface without its mark"));
        }
        // What only matters to who draws letters on a grid of pixels.
        r.bytes(2)?;
        let em = r.u16_big()?;
        if !(16..=16384).contains(&em) {
            return refuse(head.at + 18, Why::Malformed("a size that no type has"));
        }
        // When it was made and changed, a box around all letters, its style and the smallest size to read.
        r.bytes(16 + 8 + 2 + 2 + 2)?;
        let wide = match r.u16_big()? {
            0 => false,
            1 => true,
            _ => return refuse(head.at + 50, Why::Malformed("places of outlines in a third way")),
        };
        if r.u16_big()? != 0 {
            return refuse(head.at + 52, Why::Unsupported("outlines in another way than the first one"));
        }

        let mut r = within(most);
        if r.u32_big()? != 0x1_0000 {
            return refuse(most.at, Why::Unsupported("limits of another version than 1.0"));
        }
        let glyphs = r.u16_big()?;

        let mut r = within(line);
        if r.u32_big()? != 0x1_0000 {
            return refuse(line.at, Why::Unsupported("widths of another version than 1.0"));
        }
        // How high the lines are, how far letters go, how a cursor stands, and nothing.
        r.bytes(28)?;
        if r.u16_big()? != 0 {
            return refuse(line.at + 32, Why::Unsupported("widths in another way than the first one"));
        }
        let metrics = r.u16_big()?;
        if metrics == 0 || metrics > glyphs {
            return refuse(line.at + 34, Why::Malformed("widths of no glyph, or of more than there are"));
        }
        within(widths).bytes(2 * (usize::from(metrics) + usize::from(glyphs)))?;
        within(begins).bytes((usize::from(glyphs) + 1) * if wide { 4 } else { 2 })?;

        let (ranges, count) = ranges(within(characters))?;
        Ok(Self { bytes: file, em, glyphs, outlines, begins, wide, widths, metrics, ranges, count })
    }

    /// Of numbers of two bytes that begin somewhere in the file, the one with this index. (That they are
    /// there has been seen to.)
    fn number(&self, at: usize, i: usize) -> u16 {
        let at = at + 2 * i;
        self.bytes.get(at..at + 2).map_or(0, |bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    /// Which glyph a character is.
    fn glyph(&self, character: char) -> Result<Option<u16>, Refused> {
        let Ok(character) = u16::try_from(u32::from(character)) else { return Ok(None) };
        // One list after the other: where the ranges end, nothing, where they begin, what to add, and
        // where there is a list instead of that. (The last one ends with the last character.)
        let [ends, firsts, more, lists] = [0, 1, 2, 3].map(|i| self.ranges.at + 2 * self.count * i + if i > 0 { 2 } else { 0 });
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = (low + high) / 2;
            if self.number(ends, middle) < character { low = middle + 1 } else { high = middle }
        }
        let first = self.number(firsts, low);
        if character < first {
            return Ok(None);
        }
        let list = usize::from(self.number(lists, low));
        let glyph = if list == 0 {
            character.wrapping_add(self.number(more, low))
        } else {
            // It says how far behind itself the list begins.
            let at = lists + 2 * low + list + 2 * usize::from(character - first);
            if at + 2 > self.ranges.end {
                return Err(Refused { at: lists + 2 * low, why: Why::Malformed("a character beyond the end of its list") });
            }
            match self.number(at, 0) {
                0 => 0,
                glyph => glyph.wrapping_add(self.number(more, low)),
            }
        };
        if glyph >= self.glyphs {
            return Err(Refused { at: firsts + 2 * low, why: Why::Malformed("a character that is a glyph beyond the last one") });
        }
        // The first one is what is shown for characters that are not there.
        Ok((glyph != 0).then_some(glyph))
    }

    /// How wide a glyph is, and where its leftmost place is to be.
    fn width(&self, glyph: u16) -> (u16, i16) {
        let (glyph, metrics) = (usize::from(glyph), usize::from(self.metrics));
        let left = if glyph < metrics { 2 * glyph + 1 } else { metrics + glyph };
        (self.number(self.widths.at, 2 * glyph.min(metrics - 1)), self.number(self.widths.at, left) as i16)
    }

    /// Where a glyph has its outline, or `None` if there is nothing to see of it.
    fn place(&self, glyph: u16) -> Result<Option<Table>, Refused> {
        let glyph = usize::from(glyph);
        let place = |i: usize| match self.wide {
            true => usize::from(self.number(self.begins.at, 2 * i)) << 16 | usize::from(self.number(self.begins.at, 2 * i + 1)),
            false => 2 * usize::from(self.number(self.begins.at, i)),
        };
        let (at, end) = (place(glyph), place(glyph + 1));
        if at > end || end > self.outlines.end - self.outlines.at {
            let at = self.begins.at + glyph * if self.wide { 4 } else { 2 };
            return Err(Refused { at, why: Why::Malformed("an outline that is not among the outlines") });
        }
        Ok((at < end).then_some(Table { at: self.outlines.at + at, end: self.outlines.at + end }))
    }

    /// Tells the outline of a glyph as it is in the file, piece by piece. Says which glyph is as wide as
    /// this one is to be: itself, or a part of it.
    fn outline(&self, glyph: u16, depth: u32, left: &mut u32, tell: &mut dyn FnMut(Curve)) -> Result<u16, Refused> {
        let place = self.place(glyph)?;
        let at = place.unwrap_or(self.outlines).at;
        less(left, 1, at)?;
        let Some(Table { end, .. }) = place else { return Ok(glyph) };
        let mut r = Reader { input: &self.bytes[..end], at, short: Why::Malformed("an outline that is not complete") };
        let rings = r.i16_big()?;
        // The box around it. It says nothing that the outline does not say.
        r.bytes(8)?;
        match usize::try_from(rings) {
            // (Without rings it may end here. If it goes on, what follows has to be right.)
            Ok(0) if r.at == end => Ok(glyph),
            Ok(rings) => draw(r, rings, left, tell).map(|()| glyph),
            Err(_) if rings == -1 => Ok(self.parts(r, depth, left, tell)?.unwrap_or(glyph)),
            Err(_) => Err(Refused { at, why: Why::Malformed("an outline of fewer rings than none") }),
        }
    }

    /// The same in another place and another size.
    fn moved(&self, glyph: u16, depth: u32, way: &Way, left: &mut u32, tell: &mut dyn FnMut(Curve)) -> Result<u16, Refused> {
        let mut fits = true;
        let who = self.outline(glyph, depth, left, &mut |curve| match way.moved(curve) {
            Some(curve) => tell(curve),
            None => fits = false,
        })?;
        if fits { Ok(who) } else { Err(Refused { at: self.place(glyph)?.unwrap_or(self.outlines).at, why: TOO_FAR }) }
    }

    /// A glyph that is put together from others. Says which of them it is as wide as, if there is one.
    fn parts(&self, mut r: Reader, depth: u32, left: &mut u32, tell: &mut dyn FnMut(Curve)) -> Result<Option<u16>, Refused> {
        // Whether the place of a part is in words and not in bytes, whether it is a place, how it is
        // scaled: in one way, in two, or turned as well. Whether there are more parts. Whether all of it
        // is as wide as this part. And whether its place is scaled, too.
        const WORDS: u16 = 1;
        const PLACE: u16 = 2;
        const ONE: u16 = 8;
        const MORE: u16 = 0x20;
        const TWO: u16 = 0x40;
        const FOUR: u16 = 0x80;
        const AS_WIDE: u16 = 0x200;
        const PLACE_TOO: u16 = 0x800;
        let mut who = None;
        loop {
            let at = r.at;
            let refuse = |why: Why| Err(Refused { at, why });
            let (flags, part) = (r.u16_big()?, r.u16_big()?);
            if part >= self.glyphs {
                return refuse(Why::Malformed("a part that is a glyph beyond the last one"));
            }
            if flags & PLACE == 0 {
                return refuse(Why::Unsupported("a part that is placed by a corner of it"));
            }
            let by = if flags & WORDS != 0 {
                [i32::from(r.i16_big()?), i32::from(r.i16_big()?)]
            } else {
                let bytes = r.bytes(2)?;
                [bytes[0], bytes[1]].map(|byte| i32::from(byte as i8))
            };
            let mut scale = || r.i16_big().map(i32::from);
            let scale = match flags & (ONE | TWO | FOUR) {
                0 => Way::SAME,
                ONE => scale().map(|both| [both, 0, 0, both])?,
                TWO => [scale()?, 0, 0, scale()?],
                FOUR => [scale()?, scale()?, scale()?, scale()?],
                _ => return refuse(Why::Malformed("a part that is scaled in two ways")),
            };
            if scale != Way::SAME && flags & PLACE_TOO != 0 {
                return refuse(Why::Unsupported("a part whose place is scaled"));
            }
            if depth == DEPTH {
                return refuse(Why::Unsupported("parts of parts of parts, and so on"));
            }
            let part = self.moved(part, depth + 1, &Way { scale, by }, left, tell)?;
            who = if flags & AS_WIDE != 0 { Some(part) } else { who };
            if flags & MORE == 0 {
                return Ok(who);
            }
        }
    }
}

const TOO_FAR: Why = Why::Unsupported("a letter that goes on for more than 16,383 steps");

/// Of what the caller has room for so much is needed.
fn less(left: &mut u32, n: u32, at: usize) -> Result<(), Refused> {
    *left = left.checked_sub(n).ok_or(Refused { at, why: Why::TooLarge })?;
    Ok(())
}

/// Where a part of a letter goes.
struct Way {
    /// What a step to the right becomes, and then what a step up does, in 1 / 16384.
    scale: [i32; 4],
    /// So many steps after that.
    by: [i32; 2],
}

impl Way {
    const SAME: [i32; 4] = [1 << 14, 0, 0, 1 << 14];

    /// `None` if it does not get there.
    fn moved(&self, curve: Curve) -> Option<Curve> {
        let ([a, b, c, d], by) = (self.scale, self.by);
        let moved = |[x, y]: [i16; 2]| {
            // To the nearest half step.
            let scaled = |p: i32, q: i32| (i64::from(p) * i64::from(x) + i64::from(q) * i64::from(y) + (1 << 13)) >> 14;
            let place = [scaled(a, c) + 2 * i64::from(by[0]), scaled(b, d) + 2 * i64::from(by[1])];
            Some([i16::try_from(place[0]).ok()?, i16::try_from(place[1]).ok()?])
        };
        Some(Curve { from: moved(curve.from)?, over: moved(curve.over)?, to: moved(curve.to)? })
    }
}

/// Tells the outline of a glyph of so many rings. A ring is a list of places that it goes through or only
/// leans to. Where it leans to two of them in a row it goes through the middle between them.
fn draw(mut r: Reader, rings: usize, left: &mut u32, tell: &mut dyn FnMut(Curve)) -> Result<(), Refused> {
    let start = r.at;
    let ends = r.bytes(2 * rings)?.chunks_exact(2).map(|end| usize::from(u16::from_be_bytes([end[0], end[1]])));
    if ends.clone().zip(ends.clone().skip(1)).any(|(end, next)| end >= next) {
        return Err(Refused { at: start, why: Why::Malformed("a ring that ends before it begins") });
    }
    // No more than one piece for each place comes of them. (A few bytes may stand for hundreds.)
    let count = ends.clone().next_back().map_or(0, |last| last + 1);
    less(left, count as u32, start)?;
    // How to fit it to a grid of pixels.
    let instructions = usize::from(r.u16_big()?);
    r.bytes(instructions)?;
    let mut places = Places::new(r, count)?;
    let mut begin = 0;
    for end in ends {
        let mut pen: Option<Pen> = None;
        // If it only leans to the first place, that one comes last.
        let mut first = None;
        for _ in begin..=end {
            let (place, through) = places.next()?;
            match (&mut pen, first) {
                (Some(pen), _) => pen.go(place, through, tell),
                (None, None) if !through => first = Some(place),
                (None, _) => {
                    let start = if through { place } else { middle(first.unwrap_or(place), place) };
                    pen = Some(Pen { start, at: start, over: (!through).then_some(place) });
                }
            }
        }
        begin = end + 1;
        if let Some(mut pen) = pen {
            if let Some(first) = first {
                pen.go(first, false, tell);
            }
            pen.go(pen.start, true, tell);
        }
    }
    Ok(())
}

/// Draws a ring.
struct Pen {
    start: [i16; 2],
    at: [i16; 2],
    /// Where it leans to.
    over: Option<[i16; 2]>,
}

impl Pen {
    /// On to the next place, through it or only in its direction.
    fn go(&mut self, place: [i16; 2], through: bool, tell: &mut dyn FnMut(Curve)) {
        let to = match self.over {
            _ if through => place,
            Some(over) => middle(over, place),
            None => return self.over = Some(place),
        };
        let over = self.over.take().unwrap_or(self.at);
        // (Where it stays where it is there is nothing to draw.)
        if [over, to] != [self.at; 2] {
            tell(Curve { from: self.at, over, to });
        }
        self.at = to;
        if !through {
            self.over = Some(place);
        }
    }
}

/// Between two places of the grid. In half steps that is a whole number.
fn middle(a: [i16; 2], b: [i16; 2]) -> [i16; 2] {
    [0, 1].map(|i| ((i32::from(a[i]) + i32::from(b[i])) / 2) as i16)
}

/// The places of a glyph, one after the other. In the file come first a byte about each, then for all of
/// them how far it is to the right from the one before, and then how far up.
struct Places<'a> {
    flags: Reader<'a>,
    right: Reader<'a>,
    up: Reader<'a>,
    flag: u8,
    /// So many more have the same.
    again: u8,
    at: [i32; 2],
}

/// What is said about a place: whether the ring goes through it, whether the ways to it take one byte,
/// whether the next byte says how many more are like this one. And then for each way whether it goes to
/// the right or up, if it takes one byte, or else whether there is none.
const THROUGH: u8 = 1;
const SHORT: [u8; 2] = [2, 4];
const AGAIN: u8 = 8;
const SAME: [u8; 2] = [16, 32];

impl<'a> Places<'a> {
    fn new(flags: Reader<'a>, count: usize) -> Result<Self, Refused> {
        let Reader { input, at, short } = flags;
        let reader = |at: usize| Reader { input, at, short };
        let mut r = reader(at);
        let (mut n, mut size) = (0, 0);
        while n < count {
            let flag = r.bytes(1)?[0];
            let times = 1 + if flag & AGAIN != 0 { usize::from(r.bytes(1)?[0]) } else { 0 };
            n += times;
            size += times
                * match (flag & SHORT[0] != 0, flag & SAME[0] != 0) {
                    (true, _) => 1,
                    (false, false) => 2,
                    (false, true) => 0,
                };
        }
        if n > count {
            return Err(Refused { at: r.at - 1, why: Why::Malformed("more is said about places than there are") });
        }
        Ok(Self { flags, right: reader(r.at), up: reader(r.at + size), flag: 0, again: 0, at: [0; 2] })
    }

    /// In half steps, and whether the ring goes through it.
    fn next(&mut self) -> Result<([i16; 2], bool), Refused> {
        if self.again > 0 {
            self.again -= 1;
        } else {
            self.flag = self.flags.bytes(1)?[0];
            self.again = if self.flag & AGAIN != 0 { self.flags.bytes(1)?[0] } else { 0 };
        }
        let mut place = [0; 2];
        for (i, r) in [&mut self.right, &mut self.up].into_iter().enumerate() {
            let at = r.at;
            self.at[i] += match (self.flag & SHORT[i] != 0, self.flag & SAME[i] != 0) {
                (true, true) => i32::from(r.bytes(1)?[0]),
                (true, false) => -i32::from(r.bytes(1)?[0]),
                (false, true) => 0,
                (false, false) => i32::from(r.i16_big()?),
            };
            place[i] = i16::try_from(2 * self.at[i]).map_err(|_| Refused { at, why: TOO_FAR })?;
        }
        Ok((place, self.flag & THROUGH != 0))
    }
}

/// The sum that the list of tables has for one of them. The first one of all has a word in it that is
/// not counted, as it is made from the sum of everything.
fn sum_of(table: &[u8], is_head: bool) -> u32 {
    let word = |bytes: &[u8]| {
        let mut word = [0; 4];
        word[..bytes.len()].copy_from_slice(bytes);
        u32::from_be_bytes(word)
    };
    let sum = table.chunks(4).fold(0u32, |sum, bytes| sum.wrapping_add(word(bytes)));
    if is_head { sum.wrapping_sub(table.get(8..12).map_or(0, word)) } else { sum }
}

/// Where the ranges of characters are, and how many there are of them. There may be several lists for
/// different machines. The one that is read is for the first 65,536 characters of Unicode. (Some old
/// typefaces do not have it, and are refused.)
fn ranges(mut r: Reader) -> Result<(Table, usize), Refused> {
    let start = r.at;
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    if r.u16_big()? != 0 {
        return refuse(start, Why::Unsupported("characters of another version than 0"));
    }
    let mut found = None;
    for _ in 0..r.u16_big()? {
        let entry = r.at;
        let (machine, characters, at) = (r.u16_big()?, r.u16_big()?, r.u32_big()?);
        if (machine, characters) == (3, 1) && found.replace(start.saturating_add(at as usize)).is_some() {
            return refuse(entry, Why::Malformed("the same characters twice"));
        }
    }
    let Some(at) = found else { return refuse(start, Why::Missing) };
    r.at = at;
    if r.u16_big()? != 4 {
        return refuse(at, Why::Unsupported("characters in another way than in ranges"));
    }
    let size = usize::from(r.u16_big()?);
    // For which language that is, which only an old kind needs.
    r.bytes(2)?;
    let twice = usize::from(r.u16_big()?);
    // How to find a range by halving, which follows from their number.
    r.bytes(6)?;
    let table = Table { at: r.at, end: at + size };
    if twice % 2 != 0 || size < 16 + 4 * twice || table.end > r.input.len() {
        return refuse(at + 2, Why::Malformed("characters of a size that they cannot have"));
    }
    let ends = r.bytes(twice)?.chunks_exact(2);
    r.bytes(2)?;
    let firsts = r.bytes(twice)?.chunks_exact(2);
    let mut next = 0;
    for (i, range) in firsts.zip(ends).enumerate() {
        let [first, end] = [range.0, range.1].map(|two| u32::from(u16::from_be_bytes([two[0], two[1]])));
        if first < next || first > end {
            return refuse(table.at + 2 * i, Why::Malformed("characters that are not in their order"));
        }
        next = end + 1;
    }
    if next != 0x1_0000 {
        return refuse(table.at, Why::Malformed("characters without an end"));
    }
    Ok((table, twice / 2))
}
