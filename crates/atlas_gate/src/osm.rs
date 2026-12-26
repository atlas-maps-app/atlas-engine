//! OpenStreetMap in its own binary format (PBF): a row of blobs, each packed by
//! itself, that hold nodes, ways and relations and the tags that say what they
//! are.
//!
//! ```no_run
//! # fn f(bytes: &[u8]) -> Result<(), atlas_gate::Refused> {
//! let mut file = atlas_gate::osm::File::new(bytes, 64 << 20)?;
//! let mut block = atlas_gate::osm::Block::default();
//! while file.next(&mut block)? {
//!     for way in block.ways().filter(|way| way.tags.get("building").is_some()) {
//!         println!("{} has {} corners", way.id, way.nodes.len());
//!     }
//! }
//! # Ok(())
//! # }
//! ```

use crate::{DENSEST, Refused, Why, zlib};
use alloc::{string::String, vec::Vec};
use atlas_geo::Place;
use core::ops::Range;

/// So many bytes before a blob say how long its header is, the highest first.
const SIZE: u64 = 4;
/// The header of a blob has fewer bytes than this.
const HEADER: usize = 64 << 10;
/// A blob has fewer bytes than this, packed and unpacked. (Usually it has some 100 KB.)
const BLOB: usize = 32 << 20;

const CUT_OFF: Why = Why::Malformed("a number or a list that ends too early");
const UNKNOWN: Why = Why::Unsupported("a field that OpenStreetMap does not use");
const CONTRADICTION: Why = Why::Malformed("a size that contradicts itself");
const TOO_LONG: Why = Why::Malformed("a blob of 32 MB or more");
const NO_TEXT: Why = Why::Malformed("text that is not UTF-8");
const UNEQUAL: Why = Why::Malformed("lists that should be equally long");
const NO_HEADER: Why = Why::Malformed("something else than the header of a file");
const NO_ID: Why = Why::Malformed("something without an id");
/// Editors number what is not in OpenStreetMap yet from -1 downwards.
const NOT_ABOVE_0: Why = Why::Unsupported("an id that is not above 0");

// ------------------------------------------------------------- the grammar --

/// What is left of a message, or of a list of numbers.
///
/// A message is a row of fields, each with its number and what it holds: a
/// number, or bytes that may be a message again (Protocol Buffers).
struct Rest<'a>(&'a [u8]);

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

impl<'a> Rest<'a> {
    fn new(list: Option<&'a [u8]>) -> Self {
        Self(list.unwrap_or_default())
    }

    /// Seven bits per byte, the lowest first. The last byte is below 128.
    #[inline]
    fn number(&mut self) -> Result<u64, Why> {
        // Most have one.
        if let [byte @ 0..128, rest @ ..] = self.0 {
            self.0 = rest;
            return Ok(u64::from(*byte));
        }
        let mut number = 0;
        for (i, &byte) in self.0.iter().enumerate().take(10) {
            number |= u64::from(byte & 127) << (7 * i);
            if byte < 128 {
                if i == 9 && byte > 1 {
                    return Err(Why::Malformed("a number of more than 64 bits"));
                }
                self.0 = &self.0[i + 1..];
                return Ok(number);
            }
        }
        Err(if self.0.len() < 10 { CUT_OFF } else { Why::Malformed("a number of more than 64 bits") })
    }

    /// Adds the next number of a list to the one before. The sign is in the
    /// lowest bit.
    #[inline]
    fn add_to(&mut self, sum: &mut i64) -> Result<(), Why> {
        let n = self.number()?;
        let difference = (n >> 1) as i64 ^ -((n & 1) as i64);
        *sum = sum.checked_add(difference).ok_or(Why::Malformed("a sum of more than 64 bits"))?;
        Ok(())
    }

    fn bytes(&mut self) -> Result<&'a [u8], Why> {
        let size = usize::try_from(self.number()?).map_err(|_| CUT_OFF)?;
        let bytes = self.0.get(..size).ok_or(CUT_OFF)?;
        self.0 = &self.0[size..];
        Ok(bytes)
    }

    fn field(&mut self) -> Result<Option<(u64, Field<'a>)>, Why> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let head = self.number()?;
        let holds = match head % 8 {
            0 => Field::Number(self.number()?),
            2 => Field::Bytes(self.bytes()?),
            _ => return Err(UNKNOWN),
        };
        Ok(Some((head / 8, holds)))
    }
}

/// How many numbers a list has: each of them ends with a byte below 128.
fn numbers(list: &[u8]) -> usize {
    list.iter().filter(|byte| **byte < 128).count()
}

/// Keeps what a field holds. In the messages used here it may be there once.
fn once<T>(slot: &mut Option<T>, holds: T) -> Result<(), Why> {
    if slot.replace(holds).is_some() { Err(Why::Malformed("a field that is there twice")) } else { Ok(()) }
}

// ---------------------------------------------------------------- the file --

/// A file of OpenStreetMap data, read block by block.
///
/// Everything in it must be in order: first nodes, then ways, then relations, by
/// their ids. (OpenStreetMap's own extracts are.) So nothing is there twice, and
/// what is looked for by its id is found by halving.
pub struct File<'a> {
    file: &'a [u8],
    pieces: Pieces,
}

/// The same for a file that is not in memory. Whoever has it open reads the bytes that
/// [`Pieces::wants`] names, always fewer than 32 MB, and hands them to [`Pieces::take`]:
///
/// ```no_run
/// # fn f(size: u64, read: impl Fn(std::ops::Range<u64>) -> Vec<u8>) -> Result<(), atlas_gate::Refused> {
/// let mut pieces = atlas_gate::osm::Pieces::new(size, 64 << 20);
/// let mut block = atlas_gate::osm::Block::default();
/// while let Some(range) = pieces.wants()? {
///     if pieces.take(&read(range), &mut block)? {
///         println!("{} ways", block.ways().len());
///     }
/// }
/// # Ok(())
/// # }
/// ```
pub struct Pieces {
    /// How many bytes the file has.
    size: u64,
    /// How many bytes the unpacked blob may have, and a block as well.
    limit: usize,
    /// Where the next blob begins.
    at: u64,
    /// What is known of it.
    known: Known,
    /// The next blob, unpacked.
    blob: Vec<u8>,
    /// The last thing that was read.
    last: (Kind, i64),
    /// What the file's header says, when that has been read.
    header: Option<Header>,
}

/// Where a block begins in a file, to read on from there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    at: u64,
    last: (Kind, i64),
}

/// How much is known of a blob.
#[derive(Clone, Copy)]
enum Known {
    /// Only where it begins, with four bytes for the size of its header.
    Nothing,
    /// How long its header is.
    Header(usize),
    /// What it holds, and where that is.
    All(Holds, u64, u64),
}

/// What a blob says that it holds.
#[derive(Clone, Copy, PartialEq)]
enum Holds {
    Header,
    Data,
}

/// What is taken from the header of a file.
struct Header {
    /// Up to when it has what was changed in OpenStreetMap, in seconds since the beginning of 1970.
    as_of: Option<i64>,
    /// Where one gets what has been changed since.
    updates: Option<String>,
}

impl<'a> File<'a> {
    /// Takes a whole file. Neither what is unpacked of it at a time nor the [`Block`]
    /// that is made of that may take up more than `limit` bytes; what needs more is
    /// refused as [`Why::TooLarge`] before memory is reserved for it.
    ///
    /// 256 MB let every file in: a blob has less than 32 MB by the format's own rule,
    /// and a block at most 8 times as much as its blob. In an extract like a small
    /// city's both together have 1.4 MB.
    pub fn new(file: &'a [u8], limit: usize) -> Result<Self, Refused> {
        let mut new = Self { file, pieces: Pieces::new(file.len() as u64, limit) };
        while new.pieces.header.is_none() {
            new.step(&mut Block::default())?;
        }
        Ok(new)
    }

    /// Reads the next block into `block`, in place of what that held. `false` at
    /// the end of the file. A refusal is final: the next call says the same.
    pub fn next(&mut self, block: &mut Block) -> Result<bool, Refused> {
        block.clear();
        loop {
            if let Some(more) = self.step(block)? {
                return Ok(more);
            }
        }
    }

    /// Hands over one piece. Says whether there is a block now, or none any more.
    fn step(&mut self, block: &mut Block) -> Result<Option<bool>, Refused> {
        let Some(range) = self.pieces.wants()? else { return Ok(Some(false)) };
        // (What is wanted is in the file.)
        let bytes = &self.file[range.start as usize..range.end as usize];
        Ok(self.pieces.take(bytes, block)?.then_some(true))
    }
}

impl Pieces {
    /// A file of so many bytes. What `limit` means [`File::new`] says.
    pub fn new(size: u64, limit: usize) -> Self {
        Self { size, limit, at: 0, known: Known::Nothing, blob: Vec::new(), last: (Kind::Node, 0), header: None }
    }

    /// Which bytes of the file have to be handed over next. `None` at its end.
    pub fn wants(&self) -> Result<Option<Range<u64>>, Refused> {
        let range = match self.known {
            Known::Nothing if self.at == self.size => {
                // (No blob at all is no file.)
                return if self.header.is_some() { Ok(None) } else { Err(Refused { at: 0, why: NO_HEADER }) };
            }
            Known::Nothing => self.at..self.at + SIZE,
            Known::Header(size) => self.at + SIZE..self.at + SIZE + size as u64,
            Known::All(_, start, end) => start..end,
        };
        if range.end > self.size {
            return Err(Refused { at: self.size as usize, why: Why::Truncated });
        }
        Ok(Some(range))
    }

    /// Takes these bytes. If a block is complete with them it is in `block`, in place of what that held, and the answer is `true`.
    /// A refusal is final: the same bytes are wanted again, and refused again. At the end of the file nothing is taken.
    pub fn take(&mut self, bytes: &[u8], block: &mut Block) -> Result<bool, Refused> {
        let refuse = |why| Refused { at: self.at as usize, why };
        let wanted = self.wants()?;
        if bytes.len() as u64 != wanted.as_ref().map_or(0, |wanted| wanted.end - wanted.start) {
            return Err(refuse(Why::Truncated));
        }
        let Some(wanted) = wanted else { return Ok(false) };
        match self.known {
            Known::Nothing => {
                block.clear();
                let size = bytes.iter().fold(0, |size, byte| size << 8 | usize::from(*byte));
                if size >= HEADER {
                    return Err(refuse(Why::Malformed("something else than a blob")));
                }
                self.known = Known::Header(size);
            }
            Known::Header(_) => {
                let (holds, size) = blob_header(bytes).map_err(refuse)?;
                // Before anybody makes room for it: a file can say that a blob is as long as it has room for.
                if size >= BLOB as u64 {
                    return Err(refuse(TOO_LONG));
                }
                self.known = Known::All(holds, wanted.end, wanted.end.saturating_add(size));
            }
            Known::All(holds, _, next) => {
                blob(bytes, self.limit, &mut self.blob).map_err(refuse)?;
                match (holds, &self.header) {
                    (Holds::Header, None) => self.header = Some(check_header(&self.blob).map_err(refuse)?),
                    (Holds::Header, Some(_)) => return Err(refuse(Why::Malformed("a second header"))),
                    (Holds::Data, None) => return Err(refuse(NO_HEADER)),
                    (Holds::Data, Some(_)) => {
                        block.clear();
                        let mut last = self.last;
                        if let Err(why) = block.read(&self.blob, self.limit, &mut last) {
                            block.clear();
                            return Err(refuse(why));
                        }
                        self.last = last;
                    }
                }
                (self.at, self.known) = (next, Known::Nothing);
                return Ok(holds == Holds::Data);
            }
        }
        Ok(false)
    }

    /// Where the block begins that comes next.
    pub fn mark(&self) -> Mark {
        Mark { at: self.at, last: self.last }
    }

    /// Goes on with the block that begins there. The mark has to be one of the same file.
    pub fn go_to(&mut self, mark: Mark) {
        (self.at, self.last, self.known) = (mark.at, mark.last, Known::Nothing);
    }

    /// Up to when the file has what was changed in OpenStreetMap, in seconds since the beginning of 1970, if it says so.
    pub fn as_of(&self) -> Option<i64> {
        self.header.as_ref()?.as_of
    }

    /// Where one gets what has been changed since then, if the file says so: an address, but nobody has checked that it is one.
    pub fn updates(&self) -> Option<&str> {
        self.header.as_ref()?.updates.as_deref()
    }
}

/// What a blob holds, and its size as it is in the file.
fn blob_header(message: &[u8]) -> Result<(Holds, u64), Why> {
    let (mut kind, mut index, mut size) = (None, None, None);
    let mut rest = Rest(message);
    while let Some(field) = rest.field()? {
        match field {
            (1, Field::Bytes(bytes)) => once(&mut kind, bytes)?,
            // For whoever wants to pass over blobs.
            (2, Field::Bytes(bytes)) => once(&mut index, bytes)?,
            (3, Field::Number(n)) => once(&mut size, n)?,
            _ => return Err(UNKNOWN),
        }
    }
    let holds = match kind {
        Some(b"OSMHeader") => Holds::Header,
        Some(b"OSMData") => Holds::Data,
        _ => return Err(Why::Unsupported("a blob of another kind")),
    };
    // A blob without a size is empty.
    Ok((holds, size.unwrap_or(0)))
}

/// Unpacks a blob of up to `limit` bytes into `out`, in place of what that held.
fn blob(message: &[u8], limit: usize, out: &mut Vec<u8>) -> Result<(), Why> {
    let (mut raw, mut size, mut packed) = (None, None, None);
    let mut rest = Rest(message);
    while let Some(field) = rest.field()? {
        match field {
            (1, Field::Bytes(bytes)) => once(&mut raw, bytes)?,
            (2, Field::Number(n)) => once(&mut size, n)?,
            (3, Field::Bytes(bytes)) => once(&mut packed, bytes)?,
            (4..=7, _) => return Err(Why::Unsupported("a compression other than zlib")),
            _ => return Err(UNKNOWN),
        }
    }
    let (size, possible) = match (raw, packed, size) {
        (Some(raw), None, size) => (raw.len() as u64, size.is_none_or(|size| size == raw.len() as u64)),
        (None, Some(packed), Some(size)) => (size, size <= DENSEST * packed.len() as u64),
        _ => return Err(Why::Malformed("a blob without content, or with two")),
    };
    // All of this comes before memory is reserved.
    if size >= BLOB as u64 {
        return Err(TOO_LONG);
    }
    if !possible {
        return Err(CONTRADICTION);
    }
    if size > limit as u64 {
        return Err(Why::TooLarge);
    }
    make_room(out, size as usize);
    if let Some(raw) = raw {
        out.clear();
        out.extend_from_slice(raw);
        return Ok(());
    }
    // Whatever it held is written over.
    out.resize(size as usize, 0);
    match zlib(packed.unwrap_or_default(), out) {
        Ok(written) if written == out.len() => Ok(()),
        Ok(_) | Err(Refused { why: Why::TooLarge, .. }) => Err(CONTRADICTION),
        // Inside the blob nothing is missing for the lack of the file.
        Err(Refused { why: Why::Truncated, .. }) => Err(CUT_OFF),
        Err(refused) => Err(refused.why),
    }
}

/// Makes sure that `list` has room for `entries`; what it held may be gone then.
/// It gets room for no more than that, and never holds the old and the new one.
fn make_room<T>(list: &mut Vec<T>, entries: usize) {
    if list.capacity() < entries {
        *list = Vec::new();
        list.reserve_exact(entries);
    }
}

/// The file's header says what one must know to read it.
fn check_header(message: &[u8]) -> Result<Header, Why> {
    let (mut schema, mut dense, mut as_of, mut updates) = (false, false, None, None);
    let mut rest = Rest(message);
    while let Some(field) = rest.field()? {
        match field {
            (4, Field::Bytes(b"OsmSchema-V0.6")) => schema = true,
            (4, Field::Bytes(b"DenseNodes")) => dense = true,
            (4, Field::Bytes(b"HistoricalInformation")) => return Err(Why::Unsupported("a history of the map")),
            (4, Field::Bytes(_)) => return Err(Why::Unsupported("a feature that is required to read it")),
            (32, Field::Number(n)) => once(&mut as_of, n as i64)?,
            (34, Field::Bytes(bytes)) => once(&mut updates, core::str::from_utf8(bytes).map_err(|_| NO_TEXT)?.into())?,
            // A box around everything, features that nobody has to know, who wrote
            // it and where from, and the number of the last change.
            (1 | 5 | 16 | 17, Field::Bytes(_)) | (33, Field::Number(_)) => {}
            _ => return Err(UNKNOWN),
        }
    }
    if schema && dense { Ok(Header { as_of, updates }) } else { Err(Why::Unsupported("another version of the format")) }
}

// --------------------------------------------------------------- the block --

/// What there is in OpenStreetMap, in the order of its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Node,
    Way,
    Relation,
}

/// A place, with tags or for ways to refer to.
#[derive(Clone, Copy, Debug)]
pub struct Node<'a> {
    pub id: i64,
    pub place: Place,
    pub tags: Tags<'a>,
}

/// A line from node to node, or an area if it ends where it began.
#[derive(Clone, Copy, Debug)]
pub struct Way<'a> {
    pub id: i64,
    /// Their ids. They need not be in the file.
    pub nodes: &'a [i64],
    pub tags: Tags<'a>,
}

/// Things that belong together: a building and its courtyards, a bus route.
#[derive(Clone, Copy, Debug)]
pub struct Relation<'a> {
    pub id: i64,
    members: &'a [Member],
    pub tags: Tags<'a>,
}

impl<'a> Relation<'a> {
    /// What belongs to it, its id, and the role it has in it. It need not be in
    /// the file.
    pub fn members(&self) -> impl ExactSizeIterator<Item = (Kind, i64, &'a str)> + use<'a> {
        let block = self.tags.block;
        self.members.iter().map(|m| (m.kind, m.id, block.text(m.role)))
    }
}

#[derive(Clone, Copy, Debug)]
struct Member {
    id: i64,
    role: u32,
    kind: Kind,
}

/// What something is: `building` = `house`, `name` = `Tromsø`.
#[derive(Clone, Copy)]
pub struct Tags<'a> {
    block: &'a Block,
    tags: &'a [[u32; 2]],
}

impl<'a> Tags<'a> {
    pub fn iter(self) -> impl ExactSizeIterator<Item = (&'a str, &'a str)> {
        self.tags.iter().map(move |[key, value]| (self.block.text(*key), self.block.text(*value)))
    }

    /// The value of the first tag with this key.
    pub fn get(self, key: &str) -> Option<&'a str> {
        self.iter().find(|(k, _)| *k == key).map(|(_, value)| value)
    }
}

impl core::fmt::Debug for Tags<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

/// Nodes, ways and relations that are read at once: usually 8000 of one kind.
/// One block can be used for all of a file; it keeps its memory.
#[derive(Default)]
pub struct Block {
    /// All texts, one after the other, and where each one ends.
    text: String,
    text_ends: Vec<u32>,
    /// Keys and values, as numbers of texts.
    tags: Vec<[u32; 2]>,
    /// The nodes of the ways.
    refs: Vec<i64>,
    members: Vec<Member>,
    /// With their tags.
    nodes: Vec<(i64, Place, Part)>,
    /// With their nodes and tags.
    ways: Vec<(i64, Part, Part)>,
    /// With their members and tags.
    relations: Vec<(i64, Part, Part)>,
}

/// How many bytes an entry of each of a block's lists takes up.
const BYTES: [usize; 8] = [
    1,
    size_of::<u32>(),
    size_of::<[u32; 2]>(),
    size_of::<i64>(),
    size_of::<Member>(),
    size_of::<(i64, Place, Part)>(),
    size_of::<(i64, Part, Part)>(),
    size_of::<(i64, Part, Part)>(),
];

/// How many entries each of a block's lists will have at most, in the order of
/// [`Block::room`]. Whether they are right is seen when they are read.
fn count(message: &[u8]) -> Result<[usize; 8], Why> {
    let [mut text, mut texts, mut tags, mut refs, mut members, mut nodes, mut ways, mut relations] = [0; 8];
    let mut rest = Rest(message);
    while let Some(field) = rest.field()? {
        match field {
            (1, Field::Bytes(table)) => {
                let mut table = Rest(table);
                while let Some((_, Field::Bytes(bytes))) = table.field()? {
                    (text, texts) = (text + bytes.len(), texts + 1);
                }
            }
            (2, Field::Bytes(group)) => {
                let mut group = Rest(group);
                while let Some((kind, Field::Bytes(thing))) = group.field()? {
                    (ways, relations) = (ways + usize::from(kind == 3), relations + usize::from(kind == 4));
                    let mut thing = Rest(thing);
                    while let Some(field) = thing.field()? {
                        match (kind, field) {
                            (2, (1, Field::Bytes(ids))) => nodes += numbers(ids),
                            // A key, a value, and a 0 behind the last tag of a node.
                            (2, (10, Field::Bytes(list))) => tags += numbers(list) / 2,
                            (3 | 4, (2, Field::Bytes(keys))) => tags += numbers(keys),
                            (3, (8, Field::Bytes(ids))) => refs += numbers(ids),
                            (4, (9, Field::Bytes(ids))) => members += numbers(ids),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok([text, texts, tags, refs, members, nodes, ways, relations])
}

/// The part of a list that belongs to one thing.
#[derive(Clone, Copy)]
struct Part {
    start: u32,
    end: u32,
}

impl Part {
    /// What has been added to a list since it had `start` entries.
    fn since<T>(start: usize, list: &[T]) -> Self {
        Self { start: start as u32, end: list.len() as u32 }
    }

    fn of<T>(self, list: &[T]) -> &[T] {
        &list[self.start as usize..self.end as usize]
    }
}

/// How a block writes places: `offset + unit * number`, in 1e-9 degrees.
struct Scale {
    unit: i64,
    lat: i64,
    lon: i64,
}

impl Scale {
    fn place(&self, lat: i64, lon: i64) -> Result<Place, Why> {
        let steps = |offset: i64, n: i64| {
            let nano = n.checked_mul(self.unit)?.checked_add(offset)?;
            // To the nearest step of 1e-7 degrees.
            i32::try_from(nano.checked_add(50)?.div_euclid(100)).ok()
        };
        let place = steps(self.lat, lat).zip(steps(self.lon, lon)).and_then(|(lat, lon)| Place::new(lat, lon));
        place.ok_or(Why::Malformed("a place that is not on the globe"))
    }
}

/// Whether `id` comes after `last`, and is an id at all.
fn in_order(last: &mut (Kind, i64), kind: Kind, id: i64) -> Result<(), Why> {
    if id <= 0 || (kind, id) <= *last {
        return Err(Why::Unsupported("things that are not in the order of their ids"));
    }
    *last = (kind, id);
    Ok(())
}

impl Block {
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = Node<'_>> {
        self.nodes.iter().map(|&(id, place, tags)| Node { id, place, tags: self.tags(tags) })
    }

    pub fn ways(&self) -> impl ExactSizeIterator<Item = Way<'_>> {
        self.ways.iter().map(|&(id, refs, tags)| Way { id, nodes: refs.of(&self.refs), tags: self.tags(tags) })
    }

    pub fn relations(&self) -> impl ExactSizeIterator<Item = Relation<'_>> {
        self.relations.iter().map(|&(id, members, tags)| Relation { id, members: members.of(&self.members), tags: self.tags(tags) })
    }

    fn tags(&self, tags: Part) -> Tags<'_> {
        Tags { block: self, tags: tags.of(&self.tags) }
    }

    fn text(&self, i: u32) -> &str {
        let i = i as usize;
        let start = if i == 0 { 0 } else { self.text_ends[i - 1] };
        &self.text[start as usize..self.text_ends[i] as usize]
    }

    /// How many entries there is room for: texts' bytes, texts, tags, nodes of ways,
    /// members, nodes, ways, relations.
    fn room(&self) -> [usize; 8] {
        [
            self.text.capacity(),
            self.text_ends.capacity(),
            self.tags.capacity(),
            self.refs.capacity(),
            self.members.capacity(),
            self.nodes.capacity(),
            self.ways.capacity(),
            self.relations.capacity(),
        ]
    }

    /// Makes room for so many entries of each kind and no more, unless they take up
    /// more than `limit` bytes together. What the block held before may be gone then.
    fn make_room(&mut self, entries: [usize; 8], limit: usize) -> Result<(), Why> {
        let bytes = |entries: [usize; 8]| entries.iter().zip(BYTES).map(|(n, bytes)| n * bytes).sum::<usize>();
        if bytes(entries) > limit {
            return Err(Why::TooLarge);
        }
        // Room that is left from other blocks stays, as long as there is enough.
        let room = self.room();
        if bytes(core::array::from_fn(|i| entries[i].max(room[i]))) > limit {
            *self = Self::default();
        }
        let [text, texts, tags, refs, members, nodes, ways, relations] = entries;
        if self.text.capacity() < text {
            self.text = String::new();
            self.text.reserve_exact(text);
        }
        make_room(&mut self.text_ends, texts);
        make_room(&mut self.tags, tags);
        make_room(&mut self.refs, refs);
        make_room(&mut self.members, members);
        make_room(&mut self.nodes, nodes);
        make_room(&mut self.ways, ways);
        make_room(&mut self.relations, relations);
        Ok(())
    }

    fn clear(&mut self) {
        self.text.clear();
        self.text_ends.clear();
        self.tags.clear();
        self.refs.clear();
        self.members.clear();
        self.nodes.clear();
        self.ways.clear();
        self.relations.clear();
    }

    /// Reads what a blob holds into an empty block.
    fn read(&mut self, message: &[u8], limit: usize, last: &mut (Kind, i64)) -> Result<(), Why> {
        self.make_room(count(message)?, limit)?;
        // What the groups need may stand behind them.
        let [mut unit, mut lat, mut lon, mut time] = [None; 4];
        let mut texts = None;
        let mut rest = Rest(message);
        while let Some(field) = rest.field()? {
            match field {
                (1, Field::Bytes(bytes)) => once(&mut texts, bytes)?,
                (2, Field::Bytes(_)) => {}
                (17, Field::Number(n)) => once(&mut unit, n)?,
                (18, Field::Number(n)) => once(&mut time, n)?,
                (19, Field::Number(n)) => once(&mut lat, n)?,
                (20, Field::Number(n)) => once(&mut lon, n)?,
                _ => return Err(UNKNOWN),
            }
        }
        let unit = unit.map_or(Some(100), |unit| i32::try_from(unit).ok().filter(|unit| *unit > 0));
        let unit = unit.ok_or(Why::Malformed("a unit that is not above 0"))?.into();
        let scale = Scale { unit, lat: lat.unwrap_or(0) as i64, lon: lon.unwrap_or(0) as i64 };
        let mut texts = Rest::new(texts);
        while let Some(field) = texts.field()? {
            let (1, Field::Bytes(bytes)) = field else { return Err(UNKNOWN) };
            self.text.push_str(core::str::from_utf8(bytes).map_err(|_| NO_TEXT)?);
            self.text_ends.push(self.text.len() as u32);
        }
        let mut rest = Rest(message);
        while let Some(field) = rest.field()? {
            if let (2, Field::Bytes(group)) = field {
                self.read_group(group, &scale, last)?;
            }
        }
        Ok(())
    }

    /// Things of one kind.
    fn read_group(&mut self, message: &[u8], scale: &Scale, last: &mut (Kind, i64)) -> Result<(), Why> {
        let mut kind = None;
        let mut rest = Rest(message);
        while let Some(field) = rest.field()? {
            let (this, Field::Bytes(bytes)) = field else { return Err(UNKNOWN) };
            if kind.replace(this).is_some_and(|kind| kind != this || this == 2) {
                return Err(Why::Malformed("a group of different things"));
            }
            match this {
                1 => return Err(Why::Unsupported("nodes that are not packed together")),
                2 => self.read_nodes(bytes, scale, last)?,
                3 => self.read_way(bytes, last)?,
                4 => self.read_relation(bytes, last)?,
                _ => return Err(UNKNOWN),
            }
        }
        Ok(())
    }

    /// All nodes of a group: a list of ids, one of latitudes, one of longitudes,
    /// and one with the tags of each, which end with 0.
    fn read_nodes(&mut self, message: &[u8], scale: &Scale, last: &mut (Kind, i64)) -> Result<(), Why> {
        let [mut ids, mut lats, mut lons, mut tags, mut info] = [None; 5];
        let mut rest = Rest(message);
        while let Some(field) = rest.field()? {
            match field {
                (1, Field::Bytes(bytes)) => once(&mut ids, bytes)?,
                // Who put them there, and when. It is not looked at.
                (5, Field::Bytes(bytes)) => once(&mut info, bytes)?,
                (8, Field::Bytes(bytes)) => once(&mut lats, bytes)?,
                (9, Field::Bytes(bytes)) => once(&mut lons, bytes)?,
                (10, Field::Bytes(bytes)) => once(&mut tags, bytes)?,
                _ => return Err(UNKNOWN),
            }
        }
        let [mut ids, mut lats, mut lons, mut tags] = [ids, lats, lons, tags].map(Rest::new);
        // If no node has any, the list may be empty.
        let tagged = !tags.0.is_empty();
        let (mut id, mut lat, mut lon) = (0, 0, 0);
        while !ids.0.is_empty() {
            ids.add_to(&mut id)?;
            in_order(last, Kind::Node, id)?;
            lats.add_to(&mut lat)?;
            lons.add_to(&mut lon)?;
            let start = self.tags.len();
            if tagged {
                while let key @ 1.. = tags.number()? {
                    match tags.number()? {
                        0 => return Err(Why::Malformed("a key without a value")),
                        value => self.push_tag(key, value)?,
                    }
                }
            }
            self.nodes.push((id, scale.place(lat, lon)?, Part::since(start, &self.tags)));
        }
        if [lats, lons, tags].iter().any(|list| !list.0.is_empty()) {
            return Err(UNEQUAL);
        }
        Ok(())
    }

    fn read_way(&mut self, message: &[u8], last: &mut (Kind, i64)) -> Result<(), Why> {
        let (mut id, [mut keys, mut values, mut info, mut refs]) = (None, [None; 4]);
        let mut rest = Rest(message);
        while let Some(field) = rest.field()? {
            match field {
                (1, Field::Number(n)) => once(&mut id, n as i64)?,
                (2, Field::Bytes(bytes)) => once(&mut keys, bytes)?,
                (3, Field::Bytes(bytes)) => once(&mut values, bytes)?,
                (4, Field::Bytes(bytes)) => once(&mut info, bytes)?,
                (8, Field::Bytes(bytes)) => once(&mut refs, bytes)?,
                (9 | 10, _) => return Err(Why::Unsupported("places in ways")),
                _ => return Err(UNKNOWN),
            }
        }
        let id = id.ok_or(NO_ID)?;
        in_order(last, Kind::Way, id)?;
        let start = self.refs.len();
        let (mut refs, mut node) = (Rest::new(refs), 0);
        while !refs.0.is_empty() {
            refs.add_to(&mut node)?;
            if node <= 0 {
                return Err(NOT_ABOVE_0);
            }
            self.refs.push(node);
        }
        let tags = self.push_tags(keys, values)?;
        self.ways.push((id, Part::since(start, &self.refs), tags));
        Ok(())
    }

    fn read_relation(&mut self, message: &[u8], last: &mut (Kind, i64)) -> Result<(), Why> {
        let (mut id, [mut keys, mut values, mut info, mut roles, mut ids, mut kinds]) = (None, [None; 6]);
        let mut rest = Rest(message);
        while let Some(field) = rest.field()? {
            match field {
                (1, Field::Number(n)) => once(&mut id, n as i64)?,
                (2, Field::Bytes(bytes)) => once(&mut keys, bytes)?,
                (3, Field::Bytes(bytes)) => once(&mut values, bytes)?,
                (4, Field::Bytes(bytes)) => once(&mut info, bytes)?,
                (8, Field::Bytes(bytes)) => once(&mut roles, bytes)?,
                (9, Field::Bytes(bytes)) => once(&mut ids, bytes)?,
                (10, Field::Bytes(bytes)) => once(&mut kinds, bytes)?,
                _ => return Err(UNKNOWN),
            }
        }
        let id = id.ok_or(NO_ID)?;
        in_order(last, Kind::Relation, id)?;
        let start = self.members.len();
        let ([mut roles, mut ids, mut kinds], mut member) = ([roles, ids, kinds].map(Rest::new), 0);
        while !ids.0.is_empty() {
            ids.add_to(&mut member)?;
            if member <= 0 {
                return Err(NOT_ABOVE_0);
            }
            let kind = match kinds.number()? {
                0 => Kind::Node,
                1 => Kind::Way,
                2 => Kind::Relation,
                _ => return Err(Why::Malformed("a member of no known kind")),
            };
            self.members.push(Member { id: member, role: self.number_of_text(roles.number()?)?, kind });
        }
        if !roles.0.is_empty() || !kinds.0.is_empty() {
            return Err(UNEQUAL);
        }
        let tags = self.push_tags(keys, values)?;
        self.relations.push((id, Part::since(start, &self.members), tags));
        Ok(())
    }

    fn number_of_text(&self, n: u64) -> Result<u32, Why> {
        if n < self.text_ends.len() as u64 { Ok(n as u32) } else { Err(Why::Malformed("a text that is not in the table")) }
    }

    fn push_tag(&mut self, key: u64, value: u64) -> Result<(), Why> {
        self.tags.push([self.number_of_text(key)?, self.number_of_text(value)?]);
        Ok(())
    }

    fn push_tags(&mut self, keys: Option<&[u8]>, values: Option<&[u8]>) -> Result<Part, Why> {
        let start = self.tags.len();
        let (mut keys, mut values) = (Rest::new(keys), Rest::new(values));
        while !keys.0.is_empty() {
            self.push_tag(keys.number()?, values.number()?)?;
        }
        if !values.0.is_empty() {
            return Err(UNEQUAL);
        }
        Ok(Part::since(start, &self.tags))
    }
}
