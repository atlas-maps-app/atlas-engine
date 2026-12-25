//! Heights of the ground in tiles, in the engine's own file format. `assembler/src/pack.rs` writes
//! it.
//!
//! ```text
//! file    "HEIGHTS", 1: of the whole Earth, 2: of a part      8 bytes
//!         levels                                              1 byte
//!         what the heights are over: 1, the geoid EGM2008     1 byte
//!         of a part of the Earth only:
//!             its first level, and the face that it is on     2 bytes
//!             how many bytes the notice has                   u16
//!             for each level the tiles that there are:
//!             the column and the row of the first one,
//!             and how many columns and rows                   4 u16
//!             the notice: where the heights come from         UTF-8
//!         the step of every level, in 64ths of a metre        u16 each
//!         for every doubt the chances of the kinds, in 1024ths    13 x 63 u16
//!         every tile: how many bytes it has                   u16
//!                     its Bounds: lowest, highest             2 i16
//!                     how far off the ground it is at most,
//!                     in halves of a metre                    u16
//!                     CRC-32 of its bytes                     u32
//!         CRC-32 of all bytes before                          u32
//!         the bytes of every tile, one after the other
//! tile    four states                                         4 u32
//!         words                                               u16 each
//! ```
//!
//! All numbers have their lowest byte first. The tiles are in order level by level: the six faces,
//! then the quarters of the first face, those of the second, and so on.
//!
//! **A part of the Earth** has fewer: on each level a rectangle of tiles on one face, row by row from its lower left one.
//! Each is a quarter of one on the level before. Those of the first level have nothing above them and are told as whole faces
//! are. So such a file can be read without any other. With the one of the whole Earth it goes on where that ends.
//!
//! A tile says a number for each of its places, by how many steps it is off what is expected there.
//! [`atlas_geo::heights`] has it exactly: in which order the places come, what is expected, and how
//! much that is in doubt. There are 63 kinds of numbers. 0 to 14 are -7 to 7. Then there are four for
//! each count of binary digits from 4 to 15: those that begin with 10, the same below 0, those that
//! begin with 11, the same below 0. Such a number has 2 to 13 more digits, which do not belong to its
//! kind.
//!
//! The numbers are packed by their chances (rANS, "range asymmetric numeral systems", which come as
//! close to the fewest bits that are possible as whole states allow). Of a row of places of one kind
//! the first is in the first state, the next in the second, the fifth in the first again. To take a
//! number out of a state `x`:
//!
//! 1. The chances of all kinds, for its doubt, stand one behind the other. The kind is the one in
//!    which `x % 1024` falls. If that begins at `b` and is `c` long, `x` becomes
//!    `x / 1024 * c + x % 1024 - b`.
//! 2. If `x` is below 65536 now, the next word is put behind it: `x * 65536 + word`.
//! 3. If the number has more digits, they are the lowest ones of `x`, and are taken off. After that
//!    the second step comes once more.
//!
//! In the end all four states are 65536, and there is no word left.

use crate::buildings::NOTICE;
use crate::reader::Reader;
use crate::{Refused, Why, sums};
use alloc::{string::String, vec, vec::Vec};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::heights::{Bounds, DOUBTS, Grid, MAX_LEVELS, METRE, POSSIBLE, Room, Steps, finer};
use core::borrow::Borrow;
use core::ops::Range;

/// Kinds of numbers that have no other digits, and all kinds.
const SMALL: usize = 15;
const KINDS: usize = SMALL + 4 * 12;
/// Chances are parts of this.
const WHOLE: usize = 1024;
/// Where a state begins and ends.
const FULL: u32 = 1 << 16;

/// Bytes before those that there are more of if there are more levels.
const HEAD: usize = 10;
/// Bytes that say something about a tile.
const ENTRY: usize = 12;
/// Bytes more in a file about a part of the Earth, before those that there are more of if there are more levels, and how many of
/// those for each level.
const PART: usize = 4;
const AREA: usize = 8;

/// The first number of each kind. (One more, so that no number of six digits is beyond the end.)
static FIRST: [i32; KINDS + 1] = {
    let mut first = [0; KINDS + 1];
    let mut kind = 0;
    while kind < KINDS {
        first[kind] = if kind < SMALL {
            kind as i32 - SMALL as i32 / 2
        } else {
            let more = kind - SMALL;
            let number = (2 + (more as i32 / 2) % 2) << (2 + more / 4);
            if more % 2 == 0 { number } else { -number }
        };
        kind += 1;
    }
    first
};

/// For a doubt and the ten lowest digits of a state: the kind (8 bits), its chance (11), and how far
/// behind its begin that is. (There is room for 16 doubts, so that no four digits are beyond them.)
type Chances = [[u32; WHOLE]; 16];

/// Where a tile is in the file, and what is in it.
struct Entry {
    at: u64,
    sum: u32,
    bounds: Bounds,
}

/// The tiles of a level in a file about a part of the Earth: a rectangle of them on one face.
#[derive(Clone, Copy, Debug)]
struct Area {
    /// Column and row of the lower left one, and how many columns and rows there are.
    from: [u32; 2],
    size: [u32; 2],
    /// How many tiles there are on all levels before.
    before: u32,
}

impl Area {
    /// Where a tile stands among all.
    fn place(&self, x: u32, y: u32) -> Option<usize> {
        let [right, up] = [x.wrapping_sub(self.from[0]), y.wrapping_sub(self.from[1])];
        (right < self.size[0] && up < self.size[1]).then(|| (self.before + up * self.size[0] + right) as usize)
    }

    /// Column and row of one of them.
    fn at(&self, i: u32) -> [u32; 2] {
        [self.from[0] + i % self.size[0], self.from[1] + i / self.size[0]]
    }

    fn count(&self) -> u32 {
        self.size[0] * self.size[1]
    }
}

/// What a file says about the part of the Earth that it is about.
struct Part {
    first: u8,
    face: u8,
    areas: Vec<Area>,
    notice: String,
}

/// What the beginning of a file says about the heights of the ground in it, in metres over the geoid
/// EGM2008: which tiles there are, where, and what to expect of them.
///
/// The heights themselves are not here. Whoever wants a tile reads its bytes, has them unpacked, and
/// keeps what comes out for as long as one of its quarters may be wanted: these are told by how far
/// they are off it. Nothing changes here by that. So several threads can ask at the same time.
///
/// ```no_run
/// use atlas_gate::{Heights, Refused, Unpacked};
/// use atlas_geo::cube::Tile;
/// # fn f(first: &[u8], size: u64, tile: Tile, part: impl Fn(core::ops::Range<u64>) -> Vec<u8>) -> Result<(), Refused> {
/// let heights = Heights::new(first, size, 1 << 20)?;
/// // This is known before anything else is read: between which heights the tile is, with all that is
/// // finer in its place, and how far it is off the ground.
/// let (bounds, off) = (heights.bounds(tile)?, heights.off(tile)?);
/// // What has to be read for it, the whole face first and the tile itself last. Whoever has some of
/// // these tiles already goes on from there.
/// let (mut room, mut above) = (Default::default(), None);
/// for (tile, range) in heights.parts(tile)? {
///     let mut own = Unpacked::default();
///     heights.read(tile, &part(range), above.as_ref(), &mut room, &mut own)?;
///     above = Some(own);
/// }
/// # Ok(())
/// # }
/// ```
///
/// A file that is in memory can be asked for the height at a place:
///
/// ```no_run
/// use atlas_geo::cube::{Tile, to_unit};
/// use atlas_geo::{Geodetic, geodetic_to_ecef};
/// # fn f(file: &[u8], latitude: f64, longitude: f64) -> Result<f64, atlas_gate::Refused> {
/// let heights = atlas_gate::Heights::new(file, file.len() as u64, 1 << 20)?;
/// let place = geodetic_to_ecef(Geodetic::from_degrees(latitude, longitude, 0.0));
/// let (tile, [x, y]) = Tile::seen(to_unit(place), heights.levels() - 1);
/// let metres = heights.way(file).to(tile)?.ground(x, y);
/// # Ok(metres)
/// # }
/// ```
pub struct Heights {
    /// `None`: it is about the whole Earth.
    part: Option<Part>,
    /// Of each level, in 64ths of a metre.
    steps: Vec<i32>,
    tiles: Vec<Entry>,
    /// How far off the ground they are, in halves of a metre.
    off: Vec<u16>,
    size: u64,
    /// The sum of the beginning, in which those of all tiles are. It tells this file from others.
    sum: u32,
    /// There is one of them.
    chances: Vec<Chances>,
}

/// How long the beginning of a file is, how many tiles there are, and if it is about a part of the Earth which one that is, but for its
/// notice, and where that is.
type Beginning = (usize, usize, Option<(Part, Range<usize>)>);

/// How many tiles there are before this level.
fn before(level: u8) -> u64 {
    2 * ((1 << (2 * level)) - 1)
}

impl Heights {
    /// How long the beginning of a file is. Its first [`Heights::ENOUGH`] bytes say that, or all of it. `limit` is the most memory
    /// that may be taken to know what is in it. That is always more than what has to be read here.
    pub fn beginning(file: &[u8], limit: usize) -> Result<usize, Refused> {
        Self::first(file, limit).map(|(length, ..)| length)
    }

    /// So many bytes say how long the beginning is, whatever is in the file.
    pub const ENOUGH: usize = HEAD + PART + AREA * MAX_LEVELS as usize;

    /// All that these say.
    fn first(file: &[u8], limit: usize) -> Result<Beginning, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let mut r = Reader { input: file, at: 0, short: Why::Truncated };
        if r.bytes(7)? != b"HEIGHTS" {
            return refuse(0, Why::Malformed("something else than heights"));
        }
        let version = r.bytes(1)?[0];
        if !(1..=2).contains(&version) {
            return refuse(7, Why::Unsupported("another version than 1 or 2"));
        }
        let levels = r.bytes(1)?[0];
        if levels == 0 || levels > MAX_LEVELS {
            return refuse(8, Why::Malformed("no such number of levels"));
        }
        if r.bytes(1)? != [1] {
            return refuse(9, Why::Unsupported("heights that are not over the geoid EGM2008"));
        }
        let mut part = None;
        let mut tiles = before(levels);
        if version == 2 {
            let &[first, face] = r.bytes(2)? else { return refuse(HEAD, Why::Truncated) };
            if first > MAX_LEVELS - levels || face >= FACES {
                return refuse(HEAD, Why::Malformed("a part of the Earth that is not on it"));
            }
            let notice = usize::from(r.u16()?);
            if notice == 0 || notice > NOTICE {
                return refuse(HEAD + 2, NO_NOTICE);
            }
            let mut areas: Vec<Area> = Vec::with_capacity(levels.into());
            tiles = 0;
            for level in first..first + levels {
                let start = r.at;
                let [x, y, across, up] = [r.u16()?, r.u16()?, r.u16()?, r.u16()?].map(u32::from);
                let area = Area { from: [x, y], size: [across, up], before: tiles as u32 };
                let ends = [x + across, y + up];
                // Every one of them has one above it, or is on the first level.
                let within = areas.last().is_none_or(|above| {
                    (0..2).all(|i| area.from[i] / 2 >= above.from[i] && ends[i].div_ceil(2) <= above.from[i] + above.size[i])
                });
                if across == 0 || up == 0 || ends.iter().any(|end| *end > 1 << level) || !within {
                    return refuse(start, Why::Malformed("tiles that are not on the face, or not in those of the level before"));
                }
                tiles += u64::from(area.count());
                // (So no number of tiles here goes beyond 32 bits.)
                if tiles > limit as u64 {
                    return refuse(start, Why::TooLarge);
                }
                areas.push(area);
            }
            part = Some((Part { first, face, areas, notice: String::new() }, r.at..r.at + notice));
        }
        let of_tile = size_of::<Entry>() + size_of::<u16>();
        let of_part = part.as_ref().map_or(0, |(_, notice)| notice.len() + usize::from(levels) * size_of::<Area>());
        let of_levels = usize::from(levels) * size_of::<i32>() + of_part;
        if tiles * of_tile as u64 + (size_of::<Chances>() + of_levels) as u64 > limit as u64 {
            return refuse(8, Why::TooLarge);
        }
        let start = part.as_ref().map_or(HEAD, |(_, notice)| notice.end);
        let tiles = tiles as usize;
        Ok((tiles * ENTRY + start + 2 * usize::from(levels) + 2 * DOUBTS * KINDS + 4, tiles, part))
    }

    /// Reads the beginning of a file that has `size` bytes. `file` may be more than that, or all of
    /// it. The `limit` is that of [`Heights::beginning`].
    ///
    /// Whether neighbours agree about the heights on their border is not looked at.
    pub fn new(file: &[u8], size: u64, limit: usize) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let (end, count, part) = Self::first(file, limit)?;
        let Some(head) = file.get(..end) else { return refuse(file.len(), Why::Truncated) };
        let levels = head[8];
        let sum = sums::crc32(&head[..end - 4]);
        if sum.to_le_bytes() != head[end - 4..] {
            return refuse(end - 4, Why::Damaged);
        }

        let mut start = HEAD;
        let part = match part {
            None => None,
            Some((part, notice)) => {
                start = notice.end;
                let text = core::str::from_utf8(&head[notice.clone()]).ok().filter(|text| !text.contains(char::is_control));
                let Some(text) = text else { return refuse(notice.start, NO_NOTICE) };
                Some(Part { notice: text.into(), ..part })
            }
        };
        let mut r = Reader { input: head, at: start, short: Why::Truncated };
        let mut steps = Vec::with_capacity(usize::from(levels));
        for _ in 0..levels {
            match r.u16()? {
                0 => return refuse(r.at - 2, Why::Malformed("a step of 0")),
                step => steps.push(i32::from(step)),
            }
        }
        let mut chances = vec![[[0; WHOLE]; 16]];
        for of_doubt in chances[0].iter_mut().take(DOUBTS) {
            let start = r.at;
            let mut begin = 0;
            for kind in 0..KINDS as u32 {
                let chance = usize::from(r.u16()?);
                let Some(places) = of_doubt.get_mut(begin..begin + chance) else { return refuse(r.at - 2, OTHER_CHANCES) };
                for (behind, place) in places.iter_mut().enumerate() {
                    *place = kind | (chance as u32) << 8 | (behind as u32) << 19;
                }
                begin += chance;
            }
            if begin != WHOLE {
                return refuse(start, OTHER_CHANCES);
            }
        }
        let mut entries: Vec<Entry> = Vec::with_capacity(count);
        let mut all_off = Vec::with_capacity(count);
        let mut at = end as u64;
        for level in 0..levels {
            let areas = part.as_ref().map(|part| &part.areas[usize::from(level.max(1) - 1)..=usize::from(level)]);
            let of_level = areas.map_or(before(level + 1) - before(level), |areas| areas[areas.len() - 1].count().into());
            for i in 0..of_level {
                let start = r.at;
                let bytes = r.u16()?;
                let [lowest, highest] = [r.u16()?, r.u16()?].map(|metres| metres as i16);
                let bounds = Bounds { lowest, highest };
                if lowest > highest || !POSSIBLE.contains(&lowest) || !POSSIBLE.contains(&highest) {
                    return refuse(start + 2, Why::Malformed("no possible heights"));
                }
                // Where the one stands that it is a quarter of. (It is there: `first` has seen to that.)
                let above = match areas {
                    _ if level == 0 => None,
                    None => Some((before(level - 1) + i / 4) as usize),
                    Some(areas) => {
                        let [x, y] = areas[1].at(i as u32);
                        areas[0].place(x / 2, y / 2)
                    }
                };
                if above.is_some_and(|above| !entries[above].bounds.hold(bounds)) {
                    return refuse(start + 2, Why::Malformed("a tile beyond the heights of the one it is a quarter of"));
                }
                let off = r.u16()?;
                if i32::from(off) > 2 * (i32::from(highest) - i32::from(lowest)) {
                    return refuse(start + 6, Why::Malformed("a tile that is farther off the ground than both can be apart"));
                }
                all_off.push(off);
                entries.push(Entry { at, sum: r.u32()?, bounds });
                at += u64::from(bytes);
            }
        }
        if at > size {
            return refuse(usize::try_from(size).unwrap_or(usize::MAX), Why::Truncated);
        }
        if at < size {
            return refuse(usize::try_from(at).unwrap_or(usize::MAX), Why::Malformed("more after the end"));
        }
        Ok(Self { part, steps, tiles: entries, off: all_off, size, sum, chances })
    }

    /// One more than the last level that there is.
    pub fn levels(&self) -> u8 {
        self.first_level() + self.steps.len() as u8
    }

    /// The first level that there is: 0, the whole faces, but for a part of the Earth.
    pub fn first_level(&self) -> u8 {
        self.part.as_ref().map_or(0, |part| part.first)
    }

    /// What has to be said about a part of the Earth to whoever sees something of it: where its heights come from. About the whole
    /// Earth nothing has to be.
    pub fn notice(&self) -> Option<&str> {
        self.part.as_ref().map(|part| part.notice.as_str())
    }

    /// All tiles that there are on a level: face by face and row by row, from the lower left one on.
    pub fn tiles(&self, level: u8) -> impl Iterator<Item = Tile> + '_ {
        let there = (self.first_level()..self.levels()).contains(&level);
        let (faces, area) = match &self.part {
            _ if !there => (0..0, Area { from: [0; 2], size: [0; 2], before: 0 }),
            None => (0..FACES, Area { from: [0; 2], size: [1 << level; 2], before: 0 }),
            Some(part) => (part.face..part.face + 1, part.areas[usize::from(level - part.first)]),
        };
        faces.flat_map(move |face| {
            (0..area.count()).map(move |i| {
                let [x, y] = area.at(i);
                Tile { level, face, x, y }
            })
        })
    }

    /// How far a height of this level can be off what it was made of, in metres. That is half a step
    /// of the level. (In a file about a part of the Earth land is never told as water, nor water as land. For that a height
    /// that is closer to 0 than this may be off by twice as much.)
    pub fn error(&self, level: u8) -> Result<f64, Refused> {
        let step = self.steps.get(usize::from(level.wrapping_sub(self.first_level()))).ok_or(MISSING)?;
        Ok(0.5 * f64::from(*step) / f64::from(METRE))
    }

    /// Between which heights a tile is, with all that is finer in its place.
    pub fn bounds(&self, tile: Tile) -> Result<Bounds, Refused> {
        Ok(self.tiles[self.place(tile)?].bounds)
    }

    /// How far the ground is above or below a tile at most, in metres: the finest that its maker had,
    /// off a surface through the heights of the tile. Each of its cells may be cut into two triangles
    /// either way.
    pub fn off(&self, tile: Tile) -> Result<f64, Refused> {
        Ok(0.5 * f64::from(self.off[self.place(tile)?]))
    }

    /// The part of the file that a tile is in.
    pub fn range(&self, tile: Tile) -> Result<Range<u64>, Refused> {
        let place = self.place(tile)?;
        Ok(self.tiles[place].at..self.tiles.get(place + 1).map_or(self.size, |next| next.at))
    }

    /// All that has to be read to have a tile, for somebody who has nothing yet: the whole face that
    /// it is on, the quarter of that, and so on, down to the tile itself. (In a part of the Earth the one on its first level comes
    /// first.) These are few and small, and known at once.
    pub fn parts(&self, tile: Tile) -> Result<impl DoubleEndedIterator<Item = (Tile, Range<u64>)> + ExactSizeIterator + Clone, Refused> {
        self.place(tile)?;
        Ok((self.first_level()..=tile.level).map(move |level| {
            let up = tile.level - level;
            let part = Tile { level, x: tile.x >> up, y: tile.y >> up, ..tile };
            (part, self.range(part).unwrap_or_default())
        }))
    }

    /// Unpacks a tile. `bytes` are those in its [`Heights::range`], and `above` is the tile that it is
    /// a quarter of. One on the first level has none. What comes out is in `out`, which is nothing if the tile
    /// is refused.
    ///
    /// No memory is taken.
    pub fn read<'o>(
        &self,
        tile: Tile,
        bytes: &[u8],
        above: Option<&Unpacked>,
        room: &mut Room,
        out: &'o mut Unpacked,
    ) -> Result<&'o Grid, Refused> {
        out.is = None;
        let range = self.range(tile)?;
        let entry = &self.tiles[self.place(tile)?];
        let (coarser, quarter) = tile.within().filter(|_| tile.level > self.first_level()).unzip();
        // With another tile, or with one of another file, nothing right would come out.
        if above.and_then(|above| above.is) != coarser.map(|coarser| (coarser, self.sum)) {
            return Err(MISSING);
        }
        let start = usize::try_from(range.start).unwrap_or(usize::MAX);
        let refuse = |at: usize, why: Why| Err(Refused { at: start.saturating_add(at), why });
        let long = (range.end - range.start) as usize;
        if bytes.len() < long {
            return refuse(bytes.len(), Why::Truncated);
        }
        if bytes.len() > long {
            return refuse(long, Why::Malformed("more bytes than the tile has"));
        }
        if sums::crc32(bytes) != entry.sum {
            return refuse(0, Why::Damaged);
        }
        let mut r = Reader { input: bytes, at: 0, short: Why::Truncated };
        let mut states = [0; 4];
        for state in &mut states {
            *state = r.u32().map_err(|short| Refused { at: start.saturating_add(short.at), ..short })?;
        }
        let mut numbers = Numbers { chances: &self.chances[0], words: Words { input: bytes, at: r.at }, states };
        let coarse = coarser.and(above).map(|above| &above.grid);
        finer(coarse, quarter.unwrap_or(0), self.steps[usize::from(tile.level - self.first_level())], &mut numbers, room, &mut out.grid);
        if numbers.words.at != long || numbers.states != [FULL; 4] {
            return refuse(numbers.words.at.min(long), Why::Malformed("numbers that end elsewhere than their bytes"));
        }
        let [lowest, highest] = out.grid.extent();
        if lowest < i32::from(entry.bounds.lowest) * METRE || highest > i32::from(entry.bounds.highest) * METRE {
            return refuse(0, Why::Malformed("a height beyond the bounds of its tile"));
        }
        out.is = Some((tile, self.sum));
        Ok(&out.grid)
    }

    /// For somebody who has the whole file in memory.
    pub fn way<'a>(&'a self, file: &'a [u8]) -> Way<&'a Self, &'a [u8]> {
        Way::new(self, file)
    }

    /// Where a tile stands among all.
    fn place(&self, tile: Tile) -> Result<usize, Refused> {
        if tile.level >= self.levels() || tile.face >= FACES || tile.x >> tile.level != 0 || tile.y >> tile.level != 0 {
            return Err(MISSING);
        }
        if let Some(part) = &self.part {
            let area = tile.level.checked_sub(part.first).filter(|_| tile.face == part.face).map(|level| &part.areas[usize::from(level)]);
            return area.and_then(|area| area.place(tile.x, tile.y)).ok_or(MISSING);
        }
        Ok((before(tile.level) + tile.number()) as usize)
    }
}

/// The heights of a tile that was unpacked, and which one it is. Its quarters need it.
#[derive(Clone, Debug)]
pub struct Unpacked {
    /// The tile, and the sum of the file that it is out of.
    is: Option<(Tile, u32)>,
    grid: Grid,
}

impl Default for Unpacked {
    /// No tile, but all the memory for one.
    fn default() -> Self {
        Self { is: None, grid: Grid::flat() }
    }
}

impl Unpacked {
    /// Which tile it is. `None`: nothing has been unpacked yet, or the last one was refused.
    pub fn tile(&self) -> Option<Tile> {
        self.is.map(|(tile, _)| tile)
    }

    pub fn grid(&self) -> Option<&Grid> {
        self.is.map(|_| &self.grid)
    }
}

/// Goes from tile to tile of a file that is in memory. The last one of each level stays, so to one
/// that is near it is not far. Both the heights and the file can be borrowed, or belong to it.
pub struct Way<H, F> {
    heights: H,
    file: F,
    tiles: Vec<Unpacked>,
    room: Room,
}

impl<H: Borrow<Heights>, F: AsRef<[u8]>> Way<H, F> {
    /// `file` is the one that these are the heights of.
    pub fn new(heights: H, file: F) -> Self {
        let tiles = vec![Unpacked::default(); heights.borrow().levels().into()];
        Self { heights, file, tiles, room: Room::default() }
    }

    /// The heights of a tile.
    pub fn to(&mut self, tile: Tile) -> Result<&Grid, Refused> {
        let (heights, file): (&Heights, &[u8]) = (self.heights.borrow(), self.file.as_ref());
        let parts = heights.parts(tile)?;
        // From the finest on that is there.
        let there = parts.clone().rposition(|(part, _)| self.tiles[usize::from(part.level)].tile() == Some(part));
        for (part, range) in parts.skip(there.map_or(0, |there| there + 1)) {
            let place = usize::try_from(range.start).ok().zip(usize::try_from(range.end).ok());
            let bytes = place.and_then(|(start, end)| file.get(start..end));
            let bytes = bytes.ok_or(Refused { at: file.len(), why: Why::Truncated })?;
            let (above, own) = self.tiles.split_at_mut(usize::from(part.level));
            heights.read(part, bytes, above.last(), &mut self.room, &mut own[0])?;
        }
        self.tiles[usize::from(tile.level)].grid().ok_or(MISSING)
    }
}

const OTHER_CHANCES: Why = Why::Malformed("chances that are not 1024 together");
const NO_NOTICE: Why = Why::Malformed("nothing that says where the heights come from");
const MISSING: Refused = Refused { at: 0, why: Why::Missing };

/// Takes the numbers of steps out of the bytes of a tile.
struct Numbers<'a> {
    chances: &'a Chances,
    words: Words<'a>,
    states: [u32; 4],
}

#[derive(Clone, Copy)]
struct Words<'a> {
    input: &'a [u8],
    /// Where the next one is. Beyond the end there are zeros, which is noticed in the end.
    at: usize,
}

impl Words<'_> {
    /// Puts the next word behind a state that has become too small.
    #[inline(always)]
    fn fill(&mut self, x: u32) -> u32 {
        let word = match self.input.get(self.at..self.at + 2) {
            Some(word) => u32::from(u16::from_le_bytes([word[0], word[1]])),
            None => 0,
        };
        let (empty, more) = (x < FULL, x << 16 | word);
        self.at += 2 * usize::from(empty);
        if empty { more } else { x }
    }

    /// The next number out of a state. (Nothing here has to be guessed by the processor but whether
    /// the number is a small one.)
    #[inline(always)]
    fn number(&mut self, chances: &Chances, state: &mut u32, doubt: u8) -> i32 {
        let place = chances[usize::from(doubt & 15)][*state as usize % WHOLE];
        let mut x = self.fill((place >> 8 & 0x7ff) * (*state / WHOLE as u32) + (place >> 19));
        let kind = place as usize & 63;
        let mut number = FIRST[kind];
        if kind >= SMALL {
            let digits = 2 + (kind - SMALL) / 4;
            let more = (x & ((1 << digits) - 1)) as i32;
            number += if number < 0 { -more } else { more };
            x = self.fill(x >> digits);
        }
        *state = x;
        number
    }
}

impl Steps for Numbers<'_> {
    #[inline(always)]
    fn row(&mut self, _: [usize; 2], _: &[i32], doubts: &[u8], steps: &mut [i32]) {
        // On its own what changes with every number stays in the processor.
        let (chances, mut words, mut states) = (self.chances, self.words, self.states);
        let mut fours = doubts.chunks_exact(4).zip(steps.chunks_exact_mut(4));
        for (doubts, steps) in &mut fours {
            for ((state, doubt), step) in states.iter_mut().zip(doubts).zip(steps) {
                *step = words.number(chances, state, *doubt);
            }
        }
        let done = doubts.len() / 4 * 4;
        for ((state, doubt), step) in states.iter_mut().zip(&doubts[done..]).zip(&mut steps[done..]) {
            *step = words.number(chances, state, *doubt);
        }
        (self.words, self.states) = (words, states);
    }
}
