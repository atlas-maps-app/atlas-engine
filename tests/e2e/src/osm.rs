//! Maps made up for a test, in a file as OpenStreetMap writes them (PBF). What the format is, the
//! tests of the gate judge (`crates/atlas_gate/tests/osm.rs`): this writes the plainest one.

use atlas_assembler::buildings::Id;
use atlas_geo::Place;
use std::ops::Range;

/// Texts by which things say what they are.
pub type Tags<'a> = &'a [(&'a str, &'a str)];

/// What is on a map. Everything gets its number when it is put there, counted from 1.
#[derive(Clone, Debug, Default)]
pub struct Map {
    pub nodes: Vec<Place>,
    /// What some of them say, in their order.
    points: Vec<(i64, Owned)>,
    ways: Vec<(Vec<i64>, Owned)>,
    relations: Vec<(Vec<(Id, String)>, Owned)>,
}

type Owned = Vec<(String, String)>;

fn owned(tags: Tags) -> Owned {
    tags.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

impl Map {
    pub fn node(&mut self, place: Place) -> i64 {
        self.nodes.push(place);
        self.nodes.len() as i64
    }

    /// A place that says something itself.
    pub fn point(&mut self, place: Place, tags: Tags) -> i64 {
        let id = self.node(place);
        self.points.push((id, owned(tags)));
        id
    }

    /// Puts places on the map, one after the other.
    pub fn row(&mut self, places: &[Place]) -> Vec<i64> {
        places.iter().map(|place| self.node(*place)).collect()
    }

    /// A way through these nodes. (They need not be on the map.)
    pub fn way(&mut self, nodes: &[i64], tags: Tags) -> i64 {
        self.ways.push((nodes.to_vec(), owned(tags)));
        self.ways.len() as i64
    }

    /// A way round these places, back to the first.
    pub fn ring(&mut self, places: &[Place], tags: Tags) -> i64 {
        let mut nodes = self.row(places);
        nodes.extend(nodes.first().copied());
        self.way(&nodes, tags)
    }

    /// What is made of these ways, each with its role. (They need not be on the map either.)
    pub fn relation(&mut self, ways: &[(i64, &str)], tags: Tags) -> i64 {
        self.whole(&ways.iter().map(|(id, role)| (Id::Way(*id), *role)).collect::<Vec<_>>(), tags)
    }

    /// What is made of ways and other relations.
    pub fn whole(&mut self, members: &[(Id, &str)], tags: Tags) -> i64 {
        self.relations.push((members.iter().map(|(id, role)| (*id, role.to_string())).collect(), owned(tags)));
        self.relations.len() as i64
    }

    /// The file.
    pub fn file(&self) -> Vec<u8> {
        let mut file = header();
        let [nodes, ways, relations] = [self.nodes.len(), self.ways.len(), self.relations.len()];
        // As many in a block as others write, and of one kind.
        let blocks = |all: usize| (0..all).step_by(8000).map(move |first| first..(first + 8000).min(all));
        blocks(nodes).for_each(|some| file.extend(self.block([some, 0..0, 0..0])));
        blocks(ways).for_each(|some| file.extend(self.block([0..0, some, 0..0])));
        file.extend(self.block([0..0, 0..0, 0..relations]));
        file
    }

    /// The same with so many things in each block, whatever they are: where one kind ends the next one begins, in the same block.
    pub fn mixed(&self, many: usize) -> Vec<u8> {
        let mut file = header();
        let ends = [self.nodes.len(), self.nodes.len() + self.ways.len(), self.nodes.len() + self.ways.len() + self.relations.len()];
        for first in (0..ends[2]).step_by(many) {
            let part = |begin: usize, end: usize| first.clamp(begin, end) - begin..(first + many).clamp(begin, end) - begin;
            file.extend(self.block([part(0, ends[0]), part(ends[0], ends[1]), part(ends[1], ends[2])]));
        }
        file
    }

    /// Some of the nodes, some of the ways and some of the relations, each kind in a group of its own.
    fn block(&self, [nodes, ways, relations]: [Range<usize>; 3]) -> Vec<u8> {
        let (mut texts, mut groups) = (Texts::default(), Vec::new());
        if !nodes.is_empty() {
            let first = nodes.start as i64 + 1;
            let nodes = &self.nodes[nodes];
            let ids = list(1, differences((first..).take(nodes.len())));
            let places =
                [list(8, differences(nodes.iter().map(|p| p.lat().into()))), list(9, differences(nodes.iter().map(|p| p.lon().into())))];
            // What each of them says, and a 0 after that. If none does, nothing at all.
            let here = |id: i64| self.points.iter().find(|(point, _)| *point == id).map(|(_, tags)| tags);
            let mut says: Vec<u64> = Vec::new();
            for id in (first..).take(nodes.len()) {
                says.extend(here(id).into_iter().flatten().flat_map(|(key, value)| [key, value]).map(|text| texts.number(text)));
                says.push(0);
            }
            let says = if says.iter().any(|n| *n > 0) { list(10, says) } else { vec![] };
            groups.push(put(2, &[ids, places.concat(), says].concat()));
        }
        if !ways.is_empty() {
            let mut group = Vec::new();
            for (id, (nodes, tags)) in (ways.start as u64 + 1..).zip(&self.ways[ways]) {
                group.extend(put(3, &[num(1, id), texts.tags(tags), list(8, differences(nodes.iter().copied()))].concat()));
            }
            groups.push(group);
        }
        if !relations.is_empty() {
            let mut group = Vec::new();
            for (id, (members, tags)) in (relations.start as u64 + 1..).zip(&self.relations[relations]) {
                let roles: Vec<u64> = members.iter().map(|(_, role)| texts.number(role)).collect();
                let (id, tags) = (num(1, id), texts.tags(tags));
                let (kinds, ids): (Vec<u64>, Vec<i64>) = members
                    .iter()
                    .map(|(id, _)| match id {
                        Id::Way(id) => (1, *id),
                        Id::Relation(id) => (2, *id),
                    })
                    .unzip();
                group.extend(put(4, &[id, tags, list(8, roles), list(9, differences(ids)), list(10, kinds)].concat()));
            }
            groups.push(group);
        }
        // (Some write a group of nothing where there is nothing.)
        if groups.is_empty() {
            groups.push(Vec::new());
        }
        data(&texts, &groups)
    }
}

/// The texts of a block. The first one is empty.
#[derive(Default)]
struct Texts(Vec<String>);

impl Texts {
    fn number(&mut self, text: &str) -> u64 {
        if text.is_empty() {
            return 0;
        }
        let i = self.0.iter().position(|known| known == text).unwrap_or_else(|| {
            self.0.push(text.to_string());
            self.0.len() - 1
        });
        i as u64 + 1
    }

    fn tags(&mut self, tags: &Owned) -> Vec<u8> {
        let keys: Vec<u64> = tags.iter().map(|tag| self.number(&tag.0)).collect();
        let values: Vec<u64> = tags.iter().map(|tag| self.number(&tag.1)).collect();
        [list(2, keys), list(3, values)].concat()
    }
}

fn number(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out
}

/// A field that holds a number.
fn num(field: u64, n: u64) -> Vec<u8> {
    [number(field * 8), number(n)].concat()
}

/// A field that holds bytes.
fn put(field: u64, bytes: &[u8]) -> Vec<u8> {
    [&number(field * 8 + 2), &number(bytes.len() as u64), bytes].concat()
}

/// A field that holds a list of numbers, or nothing if it is empty.
fn list(field: u64, numbers: impl IntoIterator<Item = u64>) -> Vec<u8> {
    let bytes: Vec<u8> = numbers.into_iter().flat_map(number).collect();
    if bytes.is_empty() { bytes } else { put(field, &bytes) }
}

/// Each number less the one before, with the sign in the lowest bit.
fn differences(numbers: impl IntoIterator<Item = i64>) -> Vec<u64> {
    let mut last = 0;
    let difference = |n: i64| {
        let d = n - std::mem::replace(&mut last, n);
        (d << 1 ^ d >> 63) as u64
    };
    numbers.into_iter().map(difference).collect()
}

/// How a file begins.
fn header() -> Vec<u8> {
    blob("OSMHeader", &[put(4, b"OsmSchema-V0.6"), put(4, b"DenseNodes")].concat())
}

/// A block of data: its texts and its groups.
fn data(texts: &Texts, groups: &[Vec<u8>]) -> Vec<u8> {
    let texts: Vec<u8> = std::iter::once("").chain(texts.0.iter().map(String::as_str)).flat_map(|text| put(1, text.as_bytes())).collect();
    blob("OSMData", &[put(1, &texts), groups.iter().flat_map(|group| put(2, group)).collect()].concat())
}

/// A blob, packed without making it smaller (RFC 1950 and 1951).
fn blob(kind: &str, data: &[u8]) -> Vec<u8> {
    let mut packed = vec![0x78, 0x01];
    let mut parts = data.chunks(65_535).peekable();
    while let Some(part) = parts.next() {
        packed.push(u8::from(parts.peek().is_none()));
        packed.extend((part.len() as u16).to_le_bytes());
        packed.extend((!(part.len() as u16)).to_le_bytes());
        packed.extend(part);
    }
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), byte| ((a + u32::from(*byte)) % 65_521, (a + u32::from(*byte) + b) % 65_521));
    packed.extend((b << 16 | a).to_be_bytes());
    let body = [num(2, data.len() as u64), put(3, &packed)].concat();
    let head = [put(1, kind.as_bytes()), num(3, body.len() as u64)].concat();
    [&(head.len() as u32).to_be_bytes()[..], &head, &body].concat()
}
