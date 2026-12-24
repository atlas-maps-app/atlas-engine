//! Letters out of TrueType typefaces that are written here after the description of the format, right
//! and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, typeface};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use atlas_text::{Curve, Typeface};
use std::collections::{BTreeMap, BTreeSet};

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
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    /// From -n to n.
    fn around(&mut self, n: i32) -> i32 {
        self.below(2 * n as usize + 1) as i32 - n
    }
}

/// A place, and whether the ring goes through it or only leans to it.
type Corner = ([i32; 2], bool);

#[derive(Clone)]
struct Part {
    glyph: u16,
    by: [i32; 2],
    /// None, one, two or four numbers, in 1 / 16384.
    scale: Vec<i16>,
    /// Whether the letter is as wide as this one.
    as_wide: bool,
}

#[derive(Clone)]
enum Glyph {
    Nothing,
    Rings(Vec<Vec<Corner>>),
    Parts(Vec<Part>),
}

/// What is written.
#[derive(Clone)]
struct Face {
    em: u16,
    glyphs: Vec<Glyph>,
    /// For each glyph how wide it is, and how far its left edge is from where it should be.
    widths: Vec<(u16, i32)>,
    characters: BTreeMap<char, u16>,
}

fn big(numbers: impl IntoIterator<Item = i32>) -> Vec<u8> {
    numbers.into_iter().flat_map(|number| (number as u16).to_be_bytes()).collect()
}

impl Face {
    /// Its leftmost corner, as the file says it. (Of a glyph of parts any will do.)
    fn leftmost(&self, glyph: usize) -> i32 {
        match &self.glyphs[glyph] {
            Glyph::Nothing => 0,
            Glyph::Rings(rings) => rings.iter().flatten().map(|corner| corner.0[0]).min().unwrap_or(0),
            Glyph::Parts(parts) => parts[0].by[0],
        }
    }

    /// One glyph as the file has it, with every way to say something somewhere.
    fn outline(&self, glyph: usize, r: &mut Random) -> Vec<u8> {
        let of = |count: i32| big([count, self.leftmost(glyph), -7, 8, 9]);
        match &self.glyphs[glyph] {
            Glyph::Nothing => Vec::new(),
            // (Then it may also end here.)
            Glyph::Rings(rings) if rings.is_empty() && r.one_in(2) => of(0),
            Glyph::Rings(rings) => {
                let mut out = of(rings.len() as i32);
                let mut end = -1;
                for ring in rings {
                    end += ring.len() as i32;
                    out.extend(big([end]));
                }
                let instructions = r.below(5);
                out.extend(big([instructions as i32]));
                out.extend((0..instructions).map(|_| r.next() as u8));
                let (mut flags, mut ways) = (Vec::new(), [Vec::new(), Vec::new()]);
                let mut at = [0, 0];
                for (place, through) in rings.iter().flatten() {
                    // (The highest two say nothing: one is for what crosses itself, one is never set.)
                    let mut flag = u8::from(*through) | if r.one_in(9) { 64 } else { 0 };
                    for i in [0, 1] {
                        let way = place[i] - at[i];
                        let (short, same) = ([2, 4][i], [16, 32][i]);
                        match way {
                            0 if !r.one_in(9) => flag |= same,
                            -255..=255 if !r.one_in(9) => {
                                flag |= short | if way > 0 || way == 0 && r.one_in(2) { same } else { 0 };
                                ways[i].push(way.unsigned_abs() as u8);
                            }
                            _ => ways[i].extend(big([way])),
                        }
                    }
                    at = *place;
                    flags.push(flag);
                }
                let mut i = 0;
                while i < flags.len() {
                    let same = flags[i..].iter().take(256).take_while(|flag| **flag == flags[i]).count();
                    let said = 1 + r.below(same);
                    // (Also for one that is alone.)
                    if said > 1 || r.one_in(9) {
                        out.extend([flags[i] | 8, said as u8 - 1])
                    } else {
                        out.push(flags[i])
                    }
                    i += said;
                }
                out.extend(ways.concat());
                out
            }
            Glyph::Parts(parts) => {
                let mut out = of(-1);
                for (i, part) in parts.iter().enumerate() {
                    let bytes = part.by.iter().all(|by| (-128..128).contains(by)) && !r.one_in(4);
                    let mut flags = 2 | i32::from(!bytes) | [0, 8, 0x40, 0, 0x80][part.scale.len()];
                    flags |= if i + 1 < parts.len() { 0x20 } else { 0 } | if part.as_wide { 0x200 } else { 0 };
                    // To the grid of pixels, with instructions, crossing others, and its place as it is.
                    flags |= r.next() as i32 & (4 | 0x100 | 0x400 | 0x1000);
                    if part.scale.is_empty() {
                        flags |= r.next() as i32 & 0x800;
                    }
                    out.extend(big([flags, i32::from(part.glyph)]));
                    if bytes {
                        out.extend(part.by.map(|by| by as u8))
                    } else {
                        out.extend(big(part.by))
                    }
                    out.extend(big(part.scale.iter().map(|scale| i32::from(*scale))));
                }
                out
            }
        }
    }

    /// Ranges of characters: with something to add, or with a list.
    fn ranges(&self, r: &mut Random) -> Vec<u8> {
        let mut ranges: Vec<Vec<(u16, u16)>> = Vec::new();
        for (character, glyph) in &self.characters {
            let one = (u32::from(*character) as u16, *glyph);
            match ranges.last_mut() {
                // Over gaps, too, in which there is nothing.
                Some(range) if one.0 - range[range.len() - 1].0 < 4 && !r.one_in(5) => {
                    range.extend((range[range.len() - 1].0 + 1..one.0).map(|between| (between, 0)));
                    range.push(one);
                }
                _ => ranges.push(vec![one]),
            }
        }
        let count = ranges.len() + 1;
        let (mut ends, mut firsts, mut more, mut lists, mut glyphs) = (vec![], vec![], vec![], vec![], vec![]);
        for (i, range) in ranges.iter().enumerate() {
            let first = range[0];
            firsts.push(i32::from(first.0));
            ends.push(i32::from(range[range.len() - 1].0));
            let is_row = range.iter().enumerate().all(|(n, one)| one.1 == first.1 + n as u16);
            if is_row && !r.one_in(3) {
                more.push(i32::from(first.1) - i32::from(first.0));
                lists.push(0);
            } else {
                // (Nothing is added to 0, which is no glyph.)
                let add = [0, -1, -300, 40_000][r.below(4)];
                more.push(add);
                lists.push(2 * (count - i + glyphs.len()) as i32);
                glyphs.extend(range.iter().map(|one| if one.1 == 0 { 0 } else { i32::from(one.1) - add }));
            }
        }
        for (list, last) in [(&mut ends, 0xffff), (&mut firsts, 0xffff), (&mut more, 1), (&mut lists, 0)] {
            list.push(last);
        }
        let size = 16 + 2 * (4 * count + glyphs.len());
        let mut out = big([4, size as i32, 0, 2 * count as i32, 1, 2, 3]);
        out.extend(big([ends, vec![0], firsts, more, lists, glyphs].concat()));
        out
    }

    fn tables(&self, r: &mut Random) -> Vec<([u8; 4], Vec<u8>)> {
        let wide = r.one_in(2);
        let (mut outlines, mut begins) = (Vec::new(), Vec::new());
        for glyph in 0..self.glyphs.len() {
            begins.push(outlines.len());
            outlines.extend(self.outline(glyph, r));
            // (Filled up, but for one of which there is nothing at all.)
            let size = outlines.len() - begins[glyph];
            if size > 0 {
                let more = if wide { r.below(4) } else { size % 2 };
                // (Behind one that ends after its head a single byte would be the beginning of something.)
                outlines.resize(outlines.len() + if (size, more) == (10, 1) { 0 } else { more }, 0);
            }
        }
        begins.push(outlines.len());
        let begins: Vec<u8> = match wide {
            true => begins.iter().flat_map(|begin| (*begin as u32).to_be_bytes()).collect(),
            false => big(begins.iter().map(|begin| *begin as i32 / 2)),
        };
        // The last ones that are as wide as one before them have only their left edge.
        let mut metrics = self.widths.len();
        while metrics > 1 && self.widths[metrics - 2].0 == self.widths[metrics - 1].0 && !r.one_in(9) {
            metrics -= 1;
        }
        let left = |glyph: usize| self.leftmost(glyph) + self.widths[glyph].1;
        let mut widths = big((0..metrics).flat_map(|glyph| [i32::from(self.widths[glyph].0), left(glyph)]));
        widths.extend(big((metrics..self.widths.len()).map(left)));
        // Characters for other machines, before and behind.
        let ranges = self.ranges(r);
        let before = r.one_in(2);
        let entry = |machine: i32, at: i32| [machine, if machine == 3 { 1 } else { 0 }, 0, at];
        let entries: Vec<_> = if before { vec![entry(1, 28), entry(3, 34), entry(4, 28)] } else { vec![entry(3, 12)] };
        let mut characters = big([0, entries.len() as i32]);
        characters.extend(big(entries.concat()));
        characters.extend(if before { vec![0, 6, 0, 6, 1, 2] } else { vec![] });
        characters.extend(ranges);
        let mut head = big([1, 0, 1, 2]);
        head.extend((r.next() as u32).to_be_bytes());
        head.extend(big([0x5f0f, 0x3cf5, r.next() as i32, i32::from(self.em)]));
        head.extend((0..28).map(|_| r.next() as u8));
        head.extend(big([r.around(2), i32::from(wide), 0]));
        let mut line = big([1, 0]);
        line.extend((0..28).map(|_| r.next() as u8));
        line.extend(big([0, metrics as i32]));
        let mut most = big([1, 0, self.glyphs.len() as i32]);
        most.extend((0..26).map(|_| r.next() as u8));
        vec![
            (*b"OS/2", (0..96).map(|_| r.next() as u8).collect()),
            (*b"cmap", characters),
            (*b"glyf", outlines),
            (*b"head", head),
            (*b"hhea", line),
            (*b"hmtx", widths),
            (*b"loca", begins),
            (*b"maxp", most),
            (*b"prep", vec![1, 2, 3]),
        ]
    }

    fn write(&self, r: &mut Random) -> Vec<u8> {
        file(&self.tables(r), r)
    }
}

/// The tables in any order behind the list of them.
fn file(tables: &[([u8; 4], Vec<u8>)], r: &mut Random) -> Vec<u8> {
    let mut out = if r.one_in(2) { vec![0, 1, 0, 0] } else { b"true".to_vec() };
    out.extend(big([tables.len() as i32, 1, 2, 3]));
    let mut data = Vec::new();
    let mut at = vec![0; tables.len()];
    let mut order: Vec<usize> = (0..tables.len()).collect();
    (1..order.len()).for_each(|i| order.swap(i, r.below(i + 1)));
    for i in order {
        at[i] = 12 + 16 * tables.len() + data.len();
        data.extend(&tables[i].1);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    for ((name, table), at) in tables.iter().zip(at) {
        out.extend(name);
        out.extend(sum(name, table).to_be_bytes());
        out.extend([at as u32, table.len() as u32].map(u32::to_be_bytes).concat());
    }
    out.extend(data);
    out
}

/// Of words of four bytes. One in the first table of all is for the sum of the whole file, and stands for
/// nothing here.
fn sum(name: &[u8; 4], table: &[u8]) -> u32 {
    let mut table = table.to_vec();
    if name == b"head" && table.len() >= 12 {
        table[8..12].fill(0);
    }
    table.resize(table.len().next_multiple_of(4), 0);
    table.chunks(4).fold(0, |sum, word| sum.wrapping_add(u32::from_be_bytes([word[0], word[1], word[2], word[3]])))
}

/// What has to come out of a ring, in half steps: all places in the middle between two that it only leans
/// to are put in, and then it goes from one that it goes through to the next one.
fn curves_of(ring: &[Corner]) -> Vec<Curve> {
    let twice = |place: [i32; 2]| place.map(|v| 2 * v);
    let mut all = Vec::new();
    for (i, (place, through)) in ring.iter().enumerate() {
        all.push((twice(*place), *through));
        let next = ring[(i + 1) % ring.len()];
        if !through && !next.1 && ring.len() > 1 {
            all.push(([place[0] + next.0[0], place[1] + next.0[1]], true));
        }
    }
    let Some(start) = all.iter().position(|corner| corner.1) else { return Vec::new() };
    all.rotate_left(start);
    let first = all[0];
    all.push(first);
    let mut out = Vec::new();
    let mut from = first.0;
    let mut over = None;
    for (place, through) in all.into_iter().skip(1) {
        if through {
            let over = over.take().unwrap_or(from);
            if over != from || place != from {
                out.push([from, over, place]);
            }
            from = place;
        } else {
            over = Some(place);
        }
    }
    out.into_iter().map(|curve| of(curve.map(|place| place.map(f64::from)))).collect()
}

fn of(curve: [[f64; 2]; 3]) -> Curve {
    // Halves go up.
    let [from, over, to] = curve.map(|place| place.map(|v| (v + 0.5).floor() as i16));
    Curve { from, over, to }
}

/// What has to come out of a glyph, ring by ring, and which one is as wide as it.
fn expected(face: &Face, glyph: u16) -> (Vec<Vec<Curve>>, u16) {
    match &face.glyphs[usize::from(glyph)] {
        Glyph::Nothing => (Vec::new(), glyph),
        Glyph::Rings(rings) => (rings.iter().map(|ring| curves_of(ring)).collect(), glyph),
        Glyph::Parts(parts) => {
            let (mut out, mut who) = (Vec::new(), glyph);
            for part in parts {
                let (rings, as_wide) = expected(face, part.glyph);
                who = if part.as_wide { as_wide } else { who };
                let whole = |i: usize| f64::from(part.scale[i]) / 16384.0;
                let [a, b, c, d] = match part.scale.len() {
                    0 => [1.0, 0.0, 0.0, 1.0],
                    1 => [whole(0), 0.0, 0.0, whole(0)],
                    2 => [whole(0), 0.0, 0.0, whole(1)],
                    _ => [0, 1, 2, 3].map(whole),
                };
                let by = part.by.map(|by| f64::from(2 * by));
                let moved = |place: [i16; 2]| {
                    let [x, y] = place.map(f64::from);
                    [a * x + c * y + by[0], b * x + d * y + by[1]]
                };
                let ring =
                    |ring: Vec<Curve>| ring.into_iter().map(|curve| of([moved(curve.from), moved(curve.over), moved(curve.to)])).collect();
                out.extend(rings.into_iter().map(ring));
            }
            (out, who)
        }
    }
}

/// The same with the pieces of each ring in an order of their own: where a ring begins says nothing.
fn from_the_least(mut ring: Vec<Curve>) -> Vec<Curve> {
    let least = (0..ring.len()).min_by_key(|i| {
        let mut turned = ring.clone();
        turned.rotate_left(*i);
        turned.iter().map(|curve| [curve.from, curve.over, curve.to]).collect::<Vec<_>>()
    });
    ring.rotate_left(least.unwrap_or(0));
    ring
}

fn random_ring(r: &mut Random) -> Vec<Corner> {
    let mut at = [r.around(900), r.around(900)];
    let leans = r.below(4);
    (0..1 + r.below(9))
        .map(|_| {
            for v in &mut at {
                *v += [0, r.around(3), r.around(255), r.around(256), r.around(1200)][r.below(5)];
            }
            (at, r.below(4) >= leans)
        })
        .collect()
}

/// The characters that a random typeface may have: in six groups, so that there are gaps of all sizes.
fn maybe_there() -> impl Iterator<Item = char> {
    [0x20, 0x41, 0xc0, 0x400, 0x4e00, 0xfff0].into_iter().flat_map(|first| first..first + 14).filter_map(char::from_u32)
}

fn random_face(r: &mut Random) -> Face {
    let glyphs = 2 + r.below(20);
    let mut face = Face { em: [16, 1000, 2048, 16384][r.below(4)], glyphs: Vec::new(), widths: Vec::new(), characters: BTreeMap::new() };
    for glyph in 0..glyphs {
        face.glyphs.push(match r.below(8) {
            0 => Glyph::Nothing,
            // Of those before it, so that nothing is a part of itself.
            1 | 2 if glyph > 0 => Glyph::Parts(
                (0..1 + r.below(3))
                    .map(|_| Part {
                        glyph: r.below(glyph) as u16,
                        by: [0, 1].map(|_| {
                            let far = [3, 128, 700][r.below(3)];
                            r.around(far)
                        }),
                        scale: (0..[0, 0, 0, 1, 2, 4][r.below(6)])
                            .map(|_| [r.around(16384) as i16, 8192, 16384, -16384][r.below(4)])
                            .collect(),
                        as_wide: r.one_in(3),
                    })
                    .collect(),
            ),
            _ => Glyph::Rings((0..r.below(4)).map(|_| random_ring(r)).collect()),
        });
        let width = if r.one_in(3) { r.below(65536) as u16 } else { 600 };
        face.widths.push((width, if r.one_in(5) { r.around(90) } else { 0 }));
    }
    let all: Vec<char> = maybe_there().collect();
    for _ in 0..r.below(40) {
        face.characters.insert(all[r.below(all.len())], 1 + r.below(glyphs - 1) as u16);
    }
    face
}

/// As many as there are, and more that are not there.
const ALL: u32 = 1 << 20;

#[test]
fn e2e_letters_come_out_as_they_went_in() {
    let mut r = Random(1991);
    let (mut letters, mut not_there, mut curves, mut parts, mut moved, mut borrowed, mut deep) = (0, 0, 0, 0, 0, 0, 0);
    for n in 0..600 {
        let face = random_face(&mut r);
        let file = face.write(&mut r);
        // They are asked for in any order, some twice, and some that are not there.
        let mut wanted: Vec<char> = maybe_there().chain(face.characters.keys().copied()).collect();
        // (Those would be a space and an A if only the last 16 bits counted.)
        wanted.extend(['\u{10020}', '\u{10041}', '\u{ffff}']);
        (1..wanted.len()).for_each(|i| wanted.swap(i, r.below(i + 1)));
        let found = typeface(&file, &wanted, ALL).unwrap_or_else(|refused| panic!("typeface {n}: {refused}"));
        assert_eq!(found.em(), 2 * u32::from(face.em));
        assert_eq!(found.letters().len(), face.characters.len(), "typeface {n}");
        not_there += wanted.iter().filter(|character| found.letter(**character).is_none()).count();
        for (character, glyph) in &face.characters {
            let (rings, who) = expected(&face, *glyph);
            let shift = 2 * face.widths[usize::from(who)].1 as i16;
            let rings: Vec<Vec<Curve>> = rings
                .into_iter()
                .filter(|ring| !ring.is_empty())
                .map(|ring| {
                    let to = |place: [i16; 2]| [place[0] + shift, place[1]];
                    from_the_least(
                        ring.into_iter().map(|curve| Curve { from: to(curve.from), over: to(curve.over), to: to(curve.to) }).collect(),
                    )
                })
                .collect();
            let letter = found.letter(*character).unwrap_or_else(|| panic!("typeface {n}: no {character:?}"));
            assert_eq!(letter.advance, 2 * u32::from(face.widths[usize::from(who)].0), "typeface {n}, {character:?}");
            // Its rings are as long as those that are expected.
            let (mut outline, mut came) = (letter.outline, Vec::new());
            for ring in &rings {
                let (one, rest) = outline.split_at_checked(ring.len()).unwrap_or_else(|| panic!("typeface {n}, {character:?}: too little"));
                came.push(from_the_least(one.to_vec()));
                outline = rest;
            }
            assert_eq!((came, outline), (rings, &[][..]), "typeface {n}, {character:?}");
            letters += 1;
            curves += letter.outline.len();
            moved += usize::from(shift != 0 && !letter.outline.is_empty());
            borrowed += usize::from(who != *glyph);
            if let Glyph::Parts(some) = &face.glyphs[usize::from(*glyph)] {
                parts += 1;
                deep += usize::from(some.iter().any(|part| matches!(face.glyphs[usize::from(part.glyph)], Glyph::Parts(_))));
            }
        }
    }
    let seen = [letters, not_there, curves, parts, moved, borrowed, deep];
    assert!(seen.iter().zip([4000, 30_000, 40_000, 1000, 500, 300, 250]).all(|(seen, least)| *seen > least), "{seen:?}");
}

/// Where outlines begin is said in four bytes, or in two with half of it. (Open Sans has two. So this is about a
/// letter so far behind the others that each of the four matters.)
#[test]
fn e2e_outlines_are_found_wherever_they_are() {
    let right = typeface(&in_a_row(&plain()).0, &LETTERS, ALL).expect("a typeface");
    let before = 0x0102_0304;
    let mut tables = plain();
    for (name, table) in &mut tables {
        match &*name {
            b"head" => table[50..52].copy_from_slice(&[0, 1]),
            b"glyf" => drop(table.splice(0..0, vec![0; before])),
            b"loca" => {
                let begin = |half: &[u8]| before as u32 + 2 * u32::from(u16::from_be_bytes([half[0], half[1]]));
                *table = table.chunks(2).flat_map(|half| begin(half).to_be_bytes()).collect();
            }
            _ => {}
        }
    }
    assert!(typeface(&in_a_row(&tables).0, &LETTERS, ALL) == Ok(right), "other letters");
}

type Tables = Vec<([u8; 4], Vec<u8>)>;

/// A typeface with everything in its place, whose tables follow each other in the order of their names:
/// "ABC" and "a", and five glyphs of which the first is nothing. B has two rings, C is put together from
/// A and B, and "a" is C at half its size.
fn plain() -> Tables {
    // Three places of which the ring goes through two, all ways in one byte.
    let a = [big([1, 0, 0, 100, 90, 2, 0]), vec![0x37, 0x37, 0x36, 0, 100, 50, 0, 0, 90]].concat();
    let square = |by: u8| [vec![by, 80, 0, 80], vec![by, 0, 80, 0]];
    let [[x, y], [x2, y2]] = [square(0), square(20)];
    // (0x27: a way to the left.)
    let b = [big([2, 0, 0, 100, 100, 3, 7, 0]), vec![0x37, 0x37, 0x37, 0x27, 0x37, 0x37, 0x37, 0x27], x, x2, y, y2].concat();
    let c = big([-1, 0, 0, 100, 100, 0x23, 1, 0, 0, 0x03, 2, 100, 0]);
    let small = big([-1, 0, 0, 50, 50, 0x0b, 3, 0, 0, 8192]);
    let mut begins = vec![0, 0];
    let mut outlines = Vec::new();
    for mut glyph in [a, b, c, small] {
        glyph.resize(glyph.len().next_multiple_of(4), 0);
        outlines.extend(glyph);
        begins.push(outlines.len() as i32 / 2);
    }
    let ranges = big([
        [4, 46, 0, 6, 0, 0, 0].as_slice(),
        &[0x43, 0x62, 0xffff, 0],
        &[0x41, 0x61, 0xffff],
        &[1 - 0x41, 1, 1],
        // The list begins four bytes behind the place that says so.
        &[0, 4, 0],
        &[3, 0],
        &[0],
    ]
    .concat());
    let head = [big([1, 0, 0, 0, 0, 0, 0x5f0f, 0x3cf5, 0, 1000]), vec![0; 30], big([0, 0])].concat();
    let line = [big([1, 0]), vec![0; 28], big([0, 2])].concat();
    vec![
        (*b"cmap", [big([0, 1, 3, 1, 0, 12]), ranges].concat()),
        (*b"glyf", outlines),
        (*b"head", head),
        (*b"hhea", line),
        (*b"hmtx", big([500, 0, 600, 0, 0, 0, 0])),
        (*b"kern", vec![1, 2, 3, 4]),
        (*b"loca", big(begins)),
        (*b"maxp", big([1, 0, 5])),
    ]
}

/// The tables one after the other, and where each of them is.
fn in_a_row(tables: &Tables) -> (Vec<u8>, BTreeMap<[u8; 4], usize>) {
    let mut at = 12 + 16 * tables.len();
    let (mut out, mut data, mut places) = (vec![0, 1, 0, 0], Vec::new(), BTreeMap::new());
    out.extend(big([tables.len() as i32, 0, 0, 0]));
    for (name, table) in tables {
        out.extend(name);
        out.extend([sum(name, table), at as u32, table.len() as u32].map(u32::to_be_bytes).concat());
        places.insert(*name, at);
        data.extend(table);
        data.resize(data.len().next_multiple_of(4), 0);
        at = 12 + 16 * tables.len() + data.len();
    }
    out.extend(data);
    (out, places)
}

const LETTERS: [char; 5] = ['A', 'B', 'C', 'a', 'b'];

#[test]
fn e2e_every_broken_rule_of_a_typeface_is_named() {
    let good = plain();
    let (file, places) = in_a_row(&good);
    let found = typeface(&file, &LETTERS, ALL).expect("a typeface");
    let sizes: Vec<_> = found.letters().map(|letter| (letter.character, letter.advance, letter.outline.len())).collect();
    assert_eq!(sizes, [('A', 1200, 2), ('B', 1200, 8), ('C', 1200, 10), ('a', 1200, 10)]);

    // What is wrong in the file itself. (The list of tables begins at 12: name, sum, place, size.)
    let entry = |name: &[u8; 4]| 12 + 16 * good.iter().position(|table| table.0 == *name).expect("a table");
    let in_file = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut file = file.clone();
        change(&mut file);
        typeface(&file, &LETTERS, ALL).err()
    };
    let refused = |at: usize, why: Why| Some(Refused { at, why });
    let put = |at: usize, bytes: &'static [u8]| move |file: &mut Vec<u8>| file[at..at + bytes.len()].copy_from_slice(bytes);
    assert_eq!(in_file(&|_| ()), None);
    assert_eq!(in_file(&put(0, b"true")), None);
    assert_eq!(in_file(&put(0, b"OTTO")), refused(0, Why::Unsupported("outlines that are not TrueType's")));
    assert_eq!(in_file(&put(0, b"ttcf")), refused(0, Why::Unsupported("several typefaces in one file")));
    assert_eq!(in_file(&put(0, &[0, 2, 0, 0])), refused(0, Why::Malformed("something else than a typeface")));
    for name in [b"glyf", b"kern"] {
        let order = Why::Malformed("tables that are not in the order of their names");
        assert_eq!(in_file(&put(entry(name), b"cmaa")), refused(entry(name), order));
        let behind = entry(name) + 16;
        assert_eq!(in_file(&|file| file.copy_within(behind - 16..behind - 12, behind)), refused(behind, order));
        let directory = Why::Malformed("a table where the list of them is");
        assert_eq!(in_file(&put(entry(name) + 8, &[0, 0, 0, 139])), refused(entry(name) + 8, directory));
        assert_eq!(in_file(&put(entry(name) + 8, &[255; 8])), refused(file.len(), Why::Truncated));
    }
    let end = file.len();
    assert_eq!(in_file(&|file| file.truncate(end - 3)), refused(end - 3, Why::Truncated), "the last table is six bytes long");
    assert_eq!(in_file(&|file| file.truncate(end - 2)), None);
    for size in [0, 3, 11, 12, 27, 139] {
        assert_eq!(in_file(&|file| file.truncate(size)), refused(size, Why::Truncated));
    }
    for (name, table) in &good {
        let (is_read, here) = (name != b"kern", places[name]);
        assert_eq!(in_file(&|file| file[entry(name) + 7] ^= 1), refused(here, Why::Damaged).filter(|_| is_read));
        assert_eq!(in_file(&|file| file[here + table.len() - 1] ^= 1), refused(here, Why::Damaged).filter(|_| is_read));
        let without: Tables = good.iter().filter(|other| other.0 != *name).cloned().collect();
        let missing = refused(12 + 16 * without.len(), Why::Missing).filter(|_| is_read);
        assert_eq!(typeface(&in_a_row(&without).0, &LETTERS, ALL).err(), missing);
    }
    // (The sum over all of the file is for whoever reads all of it.)
    assert_eq!(in_file(&|file| file[places[b"head"] + 8] ^= 1), None);

    // What is wrong in a table: numbers of two bytes that begin somewhere in it.
    let with = |name: &[u8; 4], change: &dyn Fn(&mut Vec<u8>)| {
        let mut tables = good.clone();
        let i = tables.iter().position(|table| table.0 == *name).expect("a table");
        change(&mut tables[i].1);
        let (file, places) = in_a_row(&tables);
        typeface(&file, &LETTERS, ALL).err().map(|refused| (refused.at as i64 - places[name] as i64, refused.why))
    };
    let numbers = |name: &[u8; 4], at: usize, numbers: &[i32]| {
        let bytes = big(numbers.iter().copied());
        with(name, &|table| table[at..at + bytes.len()].copy_from_slice(&bytes))
    };
    let malformed = |at: i64, what: &'static str| Some((at, Why::Malformed(what)));
    let unsupported = |at: i64, what: &'static str| Some((at, Why::Unsupported(what)));
    for (name, least) in [(b"head", 54), (b"maxp", 6), (b"hhea", 36), (b"hmtx", 14), (b"loca", 12), (b"cmap", 26)] {
        let at = |size: usize| malformed(size as i64, "a table that is too short");
        assert_eq!(with(name, &|table| table.truncate(least - 1)), at(least - 1), "{}", String::from_utf8_lossy(name));
        assert_eq!(with(name, &|table| table.extend([1, 2, 3])), None);
    }
    assert_eq!(numbers(b"head", 0, &[2]), unsupported(0, "a typeface of another version than 1.0"));
    assert_eq!(numbers(b"head", 14, &[0x3cf4]), malformed(12, "a typeface without its mark"));
    for (em, right) in [(15, false), (16, true), (16384, true), (16385, false)] {
        assert_eq!(numbers(b"head", 18, &[em]), malformed(18, "a size that no type has").filter(|_| !right));
    }
    assert_eq!(numbers(b"head", 50, &[2]), malformed(50, "places of outlines in a third way"));
    assert_eq!(numbers(b"head", 52, &[1]), unsupported(52, "outlines in another way than the first one"));
    assert_eq!(numbers(b"maxp", 0, &[0, 0x5000]), unsupported(0, "limits of another version than 1.0"));
    assert_eq!(numbers(b"hhea", 0, &[1, 1]), unsupported(0, "widths of another version than 1.0"));
    assert_eq!(numbers(b"hhea", 32, &[1]), unsupported(32, "widths in another way than the first one"));
    for metrics in [0, 6] {
        assert_eq!(numbers(b"hhea", 34, &[metrics]), malformed(34, "widths of no glyph, or of more than there are"));
    }
    // Which characters there are.
    assert_eq!(numbers(b"cmap", 0, &[1]), unsupported(0, "characters of another version than 0"));
    for other in [[3, 0], [0, 1], [3, 10]] {
        assert_eq!(numbers(b"cmap", 4, &other), Some((0, Why::Missing)));
    }
    let twice = |table: &mut Vec<u8>| {
        table[3] = 2;
        table.splice(12..12, big([3, 1, 0, 12]));
    };
    assert_eq!(with(b"cmap", &twice), malformed(12, "the same characters twice"));
    assert_eq!(numbers(b"cmap", 8, &[0x7fff, -1]), malformed(58, "a table that is too short"));
    assert_eq!(numbers(b"cmap", 12, &[6]), unsupported(12, "characters in another way than in ranges"));
    let cut = with(b"cmap", &|table| table.truncate(57));
    assert_eq!(cut, malformed(14, "characters of a size that they cannot have"));
    for (at, number) in [(14, 27), (14, 47), (18, 5), (18, 16)] {
        assert_eq!(numbers(b"cmap", at, &[number]), malformed(14, "characters of a size that they cannot have"));
    }
    // (The ends of the ranges are at 26, their beginnings at 34, what to add at 40, and lists at 46.)
    let order = "characters that are not in their order";
    assert_eq!(numbers(b"cmap", 34, &[0x44]), malformed(26, order));
    assert_eq!(numbers(b"cmap", 36, &[0x43]), malformed(28, order));
    // (Right behind the first range is in order, but the list is not that long.)
    assert_eq!(numbers(b"cmap", 36, &[0x44]), malformed(48, "a character beyond the end of its list"));
    assert_eq!(numbers(b"cmap", 30, &[0xfffe]), malformed(30, order));
    assert_eq!(numbers(b"cmap", 30, &[0xfffe, 0, 0x41, 0x61, 0xfffe]), malformed(26, "characters without an end"));
    let beyond = "a character that is a glyph beyond the last one";
    assert_eq!(numbers(b"cmap", 40, &[2 - 0x41]), None);
    assert_eq!(numbers(b"cmap", 40, &[3 - 0x41]), malformed(34, beyond));
    assert_eq!(numbers(b"cmap", 52, &[4]), malformed(36, beyond));
    assert_eq!(numbers(b"cmap", 48, &[8]), malformed(48, "a character beyond the end of its list"));

    // Outlines: A begins at 0, B at 24, C at 64, and "a" at 92.
    let among = "an outline that is not among the outlines";
    assert_eq!(numbers(b"loca", 4, &[33]), malformed(4, among));
    assert_eq!(numbers(b"loca", 10, &[57]), malformed(8, among));
    let not_complete = "an outline that is not complete";
    let outline = |at: usize, wrong: &[i32]| numbers(b"glyf", at, wrong);
    assert_eq!(outline(0, &[-2]), malformed(0, "an outline of fewer rings than none"));
    assert_eq!(outline(24, &[3]), malformed(34, "a ring that ends before it begins"));
    assert_eq!(outline(34, &[7]), malformed(34, "a ring that ends before it begins"));
    // One ring of more places than there are, instructions without an end, and one ring too many.
    assert_eq!(outline(10, &[9]), malformed(24, not_complete));
    assert_eq!(outline(12, &[10]), malformed(24, not_complete));
    assert_eq!(outline(12, &[11]), malformed(24, not_complete));
    assert_eq!(outline(0, &[8]), malformed(24, not_complete));
    // What is said about the first place holds for so many more.
    assert_eq!(outline(14, &[0x3f02]), None);
    assert_eq!(outline(14, &[0x3f03]), malformed(15, "more is said about places than there are"));
    // The way to the right of the first place takes two bytes, and the others go no further.
    let too_far = "a letter that goes on for more than 16,383 steps";
    assert_eq!(outline(14, &[0x2537, 0x363f, 0xff00]), None);
    assert_eq!(outline(14, &[0x2537, 0x3640, 0]), unsupported(17, too_far));
    // C is A at 74 and B at 82, each with what is said about it first.
    assert_eq!(outline(76, &[5]), malformed(74, "a part that is a glyph beyond the last one"));
    assert_eq!(outline(84, &[5]), malformed(82, "a part that is a glyph beyond the last one"));
    assert_eq!(outline(82, &[1]), unsupported(82, "a part that is placed by a corner of it"));
    assert_eq!(outline(82, &[0x23]), malformed(92, not_complete));
    assert_eq!(outline(86, &[16283]), None);
    assert_eq!(outline(86, &[16284]), unsupported(24, too_far));
    for scaled in [0x0b | 0x40, 0x0b | 0x80, 3 | 0xc0] {
        assert_eq!(outline(102, &[scaled]), malformed(102, "a part that is scaled in two ways"));
    }
    assert_eq!(outline(102, &[0x80b]), unsupported(102, "a part whose place is scaled"));
    assert_eq!(outline(102, &[0x80b, 3, 0, 0, 16384]), None);
    // C is a part of itself.
    let too_deep = "parts of parts of parts, and so on";
    assert_eq!(outline(84, &[3]), unsupported(74, too_deep));
    // Letters that are a part of the next one: so many are allowed.
    let ring = Glyph::Rings(vec![vec![([0, 0], true), ([0, 9], true), ([9, 0], true)]]);
    let next = |glyph| Glyph::Parts(vec![Part { glyph, by: [1, 2], scale: vec![], as_wide: false }]);
    let glyphs: Vec<_> = [Glyph::Nothing, ring].into_iter().chain((1..10).map(next)).collect();
    let letters = BTreeMap::from([('8', 9), ('9', 10)]);
    let file = Face { em: 1000, widths: vec![(500, 0); glyphs.len()], glyphs, characters: letters }.write(&mut Random(8));
    let eight = typeface(&file, &['8'], ALL).expect("eight in each other");
    assert_eq!(eight.letter('8').map(|letter| letter.outline[0].from), Some([16, 32]));
    assert_eq!(typeface(&file, &['9'], ALL).map_err(|refused| refused.why), Err(Why::Unsupported(too_deep)));
}

/// What came of it, how often memory was asked for, and how much there was at most.
fn measured(file: &[u8], wanted: &[char], limit: u32) -> (Result<Typeface, Refused>, u64, usize) {
    let (all, held) = (AllocScope::begin(), HeldScope::begin());
    let read = typeface(file, wanted, limit);
    (read, all.allocs(), held.peak() as usize)
}

#[test]
fn e2e_a_typeface_costs_no_more_than_the_caller_allows() {
    let (file, places) = in_a_row(&plain());
    // A has three places and B eight, C is A and B, and "a" is C. Each of them and each part is one more.
    let (a, b) = (1 + 3, 1 + 8);
    let c = 1 + a + b;
    let all = a + b + c + (1 + c);
    let (read, times, peak) = measured(&file, &LETTERS, all);
    let curves: usize = read.expect("a typeface").letters().map(|letter| letter.outline.len()).sum();
    // A list of the characters, one of the letters and one of their glyphs. The first is gone when the
    // memory for the outlines is asked for, which is as much as they take.
    let (wanted, letters, glyphs) = (LETTERS.len() * 4, LETTERS.len() * 12, LETTERS.len() * 4);
    assert_eq!((curves, times, peak), (30, 4, letters + glyphs + 30 * size_of::<Curve>()));
    // One place too many, the last one of B in "a".
    let (read, times, peak) = measured(&file, &LETTERS, all - 1);
    assert_eq!(read, Err(Refused { at: places[b"glyf"] + 24 + 10, why: Why::TooLarge }));
    assert_eq!((times, peak), (3, wanted + letters + glyphs));

    // Eight times a letter of a thousand parts, each of which has a thousand parts: more than anyone has
    // time for in a file of 80 KB.
    let parts = |glyph| (0..1000).map(|_| Part { glyph, by: [1, 0], scale: vec![], as_wide: false }).collect();
    let mut glyphs = vec![Glyph::Nothing, Glyph::Rings(vec![vec![([0, 0], true), ([0, 9], true), ([9, 0], true)]])];
    glyphs.extend((1..9).map(|glyph| Glyph::Parts(parts(glyph))));
    let bomb = Face { em: 1000, widths: vec![(500, 0); glyphs.len()], glyphs, characters: BTreeMap::from([('b', 9)]) };
    let file = bomb.write(&mut Random(3));
    let (read, _, peak) = measured(&file, &['b'], 300_000);
    assert_eq!((read.map_err(|refused| refused.why), peak), (Err(Why::TooLarge), 4 + 12 + 4), "{} bytes", file.len());
}

/// One wrong bit anywhere is noticed, or it is in something that nobody reads.
#[test]
fn e2e_no_wrong_bit_in_a_typeface_changes_a_letter() {
    let (file, places) = in_a_row(&plain());
    let good = typeface(&file, &LETTERS, ALL);
    let mut unnoticed = BTreeSet::new();
    for bit in 0..8 * file.len() {
        let mut file = file.clone();
        file[bit / 8] ^= 1 << (bit % 8);
        let read = typeface(&file, &LETTERS, ALL);
        assert!(read.is_err() || read == good, "bit {bit}: {read:?}");
        if read.is_ok() {
            unnoticed.insert(bit / 8);
        }
    }
    // How to find a table by halving, what the list says of the table that nobody reads, and this table,
    // the sum over all of the file, and the zeros behind a table that does not fill its last four bytes:
    // it may also say that some of them belong to it.
    let (list, kern) = (12..12 + 16 * places.len(), 12 + 16 * 5);
    let nobody = |at: usize| {
        (6..12).contains(&at)
            || (kern..kern + 16).contains(&at)
            || list.contains(&at) && at % 16 == 11
            || (0..4).any(|i| at == places[b"kern"] + i || at == places[b"head"] + 8 + i)
            || plain().iter().any(|(name, table)| (table.len()..table.len().next_multiple_of(4)).any(|i| at == places[name] + i))
    };
    assert!(unnoticed.iter().all(|at| nobody(*at)), "{unnoticed:?}");
    assert!(unnoticed.len() > 20, "{unnoticed:?}");
}

#[test]
fn e2e_random_damage_to_a_typeface_does_no_harm() {
    let mut r = Random(77);
    let (mut let_in, mut refused) = (0, BTreeMap::new());
    for n in 0..30_000 {
        let face = random_face(&mut r);
        let mut tables = face.tables(&mut r);
        // The sums are those of the damaged tables.
        for _ in 0..1 + r.below(3) {
            let table = &mut tables[1 + r.below(7)].1;
            let at = r.below(table.len().max(1));
            match (r.below(5), table.len()) {
                (_, 0) => {}
                (0, _) => table.truncate(at),
                (1, _) => table.insert(at, r.next() as u8),
                (2, size) if at + 2 <= size => table[at..at + 2].copy_from_slice(&big([[0, 1, -1, 0x7fff, -0x8000][r.below(5)]])),
                (3, _) => table[at] ^= 1 << r.below(8),
                _ => table[at] = r.next() as u8,
            }
        }
        let mut file = file(&tables, &mut r);
        // And now and then the list of them is damaged, or the end is missing.
        if r.one_in(10) {
            let at = r.below(12 + 16 * tables.len());
            file[at] = r.next() as u8;
        }
        if r.one_in(20) {
            file.truncate(r.below(file.len()));
        }
        let wanted: Vec<char> = face.characters.keys().copied().chain(['B', 'x']).collect();
        let (read, times, peak) = measured(&file, &wanted, 500);
        let lists = wanted.len() * (4 + 12 + 4);
        match read {
            Ok(read) => {
                let_in += 1;
                let curves: usize = read.letters().map(|letter| letter.outline.len()).sum();
                assert!(curves <= 500 && read.letters().all(|letter| wanted.contains(&letter.character)), "typeface {n}");
                assert!(times <= 4 && peak <= lists + curves * size_of::<Curve>(), "typeface {n}: {times} times, {peak} bytes");
            }
            Err(why) => {
                assert!(why.at <= file.len(), "typeface {n}: {why}");
                assert!(times <= 4 && peak <= lists + 500 * size_of::<Curve>(), "typeface {n}: {times} times, {peak} bytes");
                *refused.entry(format!("{:?}", why.why)).or_insert(0) += 1;
            }
        }
    }
    println!("{let_in} let in, {refused:#?}");
    assert!(let_in > 5000 && refused.len() > 30, "{let_in} let in, {refused:#?}");
}
