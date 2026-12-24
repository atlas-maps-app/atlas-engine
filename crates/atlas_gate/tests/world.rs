//! The Earth in one file, out of files that are written here after the description of the format
//! (`crates/atlas_gate/src/world.rs`), right and with one thing wrong. Where that leaves a choice to
//! the writer, this one lets chance decide.
#![forbid(unsafe_code)]

use atlas_gate::{Below, Block, Content, Extent, Layer, Place, Refused, Room, Why, World, world};
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{self, Corner, Cover, MAX_LEVELS, STEPS};
use atlas_geo::strokes::{self, LAST_RANK};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use std::collections::HashSet;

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
    /// Once in `n` times.
    fn once_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
    /// From -`n` to `n`.
    fn about(&mut self, n: i32) -> i32 {
        self.below(2 * n as u64 + 1) as i32 - n
    }
}

// ----------------------------------------------------------------------------- what is written --

/// Steps to the right and up, in a tile or beyond it.
type P = [i32; 2];
const T: i32 = STEPS as i32;

fn inside(p: P) -> bool {
    p.iter().all(|at| (0..=T).contains(at))
}

fn less(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

/// A chain of corners, and its rank if it is a line: 64 more for a dash.
type Chain = (u8, Vec<P>);

/// One tile of a layer. `what` is in it: 0 nothing, 1 all, 2 or 3 a part, without its corner or with
/// it; of lines 0 none, 2 some.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    tile: Tile,
    what: usize,
    quarters: Option<usize>,
    chains: Vec<Chain>,
}

/// The chains of a piece as its quarter sees them.
fn seen(chains: &[Chain], quarter: usize) -> Vec<Chain> {
    let origin = [quarter as i32 % 2 * T, quarter as i32 / 2 * T];
    chains.iter().map(|(rank, corners)| (*rank, corners.iter().map(|p| less(p.map(|at| 2 * at), origin)).collect())).collect()
}

/// Any corner, now and then on the border.
fn anywhere(r: &mut Random) -> P {
    [0; 2].map(|_: u32| match r.below(20) {
        0 => 0,
        1 => T,
        _ => r.below(T as u64) as i32,
    })
}

/// Goes on with a corner, if it is another one than the last.
fn go_on(chain: &mut Vec<P>, p: P) {
    let p = p.map(|at| at.clamp(0, T));
    if chain.last() != Some(&p) {
        chain.push(p);
    }
}

/// Makes a chain go round, if it has enough corners for that.
fn close(mut chain: Vec<P>) -> Option<Vec<P>> {
    while chain.len() > 1 && chain.first() == chain.last() {
        chain.pop();
    }
    (chain.len() > 2).then(|| [&chain[..], &chain[..1]].concat())
}

/// What a piece could show of what the one above it has: some corners are gone, some new, and the
/// others moved a little.
fn finer(r: &mut Random, above: &[P]) -> Vec<Vec<P>> {
    let mut chains = vec![Vec::new()];
    for (i, p) in above.iter().enumerate() {
        let chain = chains.last_mut().expect("there is one");
        if !inside(*p) {
            chains.push(Vec::new());
            continue;
        }
        if !r.once_in(6) {
            go_on(chain, [p[0] + r.about(1), p[1] + r.about(1)]);
        }
        while r.once_in(3) {
            let next = above.get(i + 1).copied().unwrap_or(*p);
            let (part, aside) = (r.below(100) as i32, if r.once_in(5) { 99 } else { 9 });
            go_on(chain, [0, 1].map(|axis| p[axis] + (next[axis] - p[axis]) * part / 100 + r.about(aside)));
        }
    }
    chains
}

/// Any rank. A line in three is a dash.
fn some_rank(r: &mut Random) -> u8 {
    r.below(u64::from(LAST_RANK) + 1) as u8 + if r.once_in(3) { 64 } else { 0 }
}

/// Lines in the order of their ranks, and dashes behind them.
fn some_lines(r: &mut Random, above: &[Chain]) -> (usize, Vec<Chain>) {
    let mut lines: Vec<Chain> = Vec::new();
    for (rank, corners) in above {
        for chain in finer(r, corners) {
            let round = corners.first() == corners.last() && !r.once_in(3);
            let rank = if r.once_in(9) { some_rank(r) } else { *rank };
            lines.extend((if round { close(chain) } else { Some(chain) }).map(|chain| (rank, chain)));
        }
    }
    for _ in 0..r.below(4) {
        let mut chain = vec![anywhere(r)];
        for _ in 0..1 + r.below(12) {
            let last = chain[chain.len() - 1];
            // Steps of every size.
            let far = 1 << r.below(12);
            let p = if r.once_in(6) { anywhere(r) } else { [last[0] + r.about(far), last[1] + r.about(far)] };
            go_on(&mut chain, p);
        }
        let chain = if r.once_in(3) { close(chain) } else { Some(chain) };
        lines.extend(chain.map(|chain| (some_rank(r), chain)));
    }
    lines.retain(|(_, chain)| chain.len() > 1);
    lines.sort_by_key(|(rank, _)| *rank);
    (if lines.is_empty() { 0 } else { 2 }, lines)
}

/// A place on the border, so far from the lower left corner against the clock.
fn border(at: i32) -> P {
    let on = at % T;
    [[on, 0], [T, on], [T - on, T], [0, T - on]][(at / T % 4) as usize]
}

/// Outlines that go round, and others that take turns with each other on the border.
fn some_areas(r: &mut Random, above: &[Chain]) -> (usize, Vec<Chain>) {
    if r.once_in(5) {
        return (r.below(2) as usize, Vec::new());
    }
    let corner = r.below(2) as usize;
    let mut chains: Vec<Vec<P>> = above.iter().flat_map(|(_, corners)| finer(r, corners)).filter_map(close).collect();
    let mut ends: Vec<i32> = (0..2 * r.below(5)).map(|_| 1 + r.below(4 * T as u64 - 1) as i32).collect();
    ends.sort_unstable();
    ends.dedup();
    // On the left of a chain is the area: where one begins it ends.
    for two in ends.chunks_exact(2) {
        let [begin, end] = if corner == 1 { [two[0], two[1]] } else { [two[1], two[0]] }.map(border);
        let mut chain = vec![begin];
        for _ in 0..r.below(6) {
            go_on(&mut chain, [1 + r.below(T as u64 - 1) as i32, 1 + r.below(T as u64 - 1) as i32]);
        }
        go_on(&mut chain, end);
        chains.insert(r.below(chains.len() as u64 + 1) as usize, chain);
    }
    if chains.is_empty() {
        chains.push(vec![[500, 500], [600, 500], [500, 600], [500, 500]]);
    }
    (2 + corner, chains.into_iter().map(|chain| (0, chain)).collect())
}

/// What a layer consists of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Areas,
    Lines,
}

fn some_pieces(r: &mut Random, kind: Kind, levels: u8) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = (0..6).map(|face| empty(Tile::whole(face))).collect();
    let mut above: Vec<Vec<Chain>> = vec![Vec::new(); 6];
    let mut i = 0;
    while i < pieces.len() {
        (pieces[i].what, pieces[i].chains) = match kind {
            Kind::Areas => some_areas(r, &above[i]),
            Kind::Lines => some_lines(r, &above[i]),
        };
        let tile = pieces[i].tile;
        if tile.level + 1 < levels && (i < 6 && r.once_in(2) || r.once_in(4)) {
            pieces[i].quarters = Some(pieces.len());
            for quarter in 0..4 {
                above.push(seen(&pieces[i].chains, quarter));
                pieces.push(empty(tile.quarter(quarter as u32)));
            }
        }
        i += 1;
    }
    pieces
}

// --------------------------------------------------------------------------- how it is written --

/// How many symbols the tables have, and which of them are for what.
const TABLES: [usize; 14] = [12, 4, 8, 4, 38, 38, 38, 14, 14, 14, 14, 14, 16, 16];
const KIND: usize = 0;
const CHAIN: usize = 1;
const RANK: usize = 2;
const FREE: usize = 3;
const LAST: usize = 4;
const ON: usize = 5;
const SIZE: usize = 7;
const TURN: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Word {
    /// Which table, and which of its symbols.
    Symbol(usize, usize),
    /// A number, and in how many bits.
    Bits(i32, u32),
}
use Word::{Bits, Symbol};

fn even(n: i32, which: i32) -> Word {
    assert!((0..n).contains(&which), "{which} of {n}");
    let k = n.ilog2();
    let short = 2 * (1 << k) - n;
    if which < short { Bits(which, k) } else { Bits(which + short, k + 1) }
}

fn number(table: usize, n: i32) -> [Word; 2] {
    let bits = 32 - n.leading_zeros();
    [Symbol(table, bits as usize), Bits(n - (1 << bits >> 1), bits.saturating_sub(1))]
}

/// How large a step is, which of those of its size it is, and in which of their sixteen parts.
fn around([x, y]: P) -> (i32, i32, i32) {
    let size = x.abs().max(y.abs());
    let at = match () {
        _ if x == size && y < size => size + y,
        _ if y == size && x > -size => 3 * size - x,
        _ if x == -size && y > -size => 5 * size - y,
        _ => 7 * size + x,
    };
    (size, at, (0..16).rfind(|part| part * size <= 2 * at).expect("the first begins with 0"))
}

/// From the last corner of a chain, if it has one, to the next.
fn step(chain: &[P], follows_none: bool, step: P) -> Vec<Word> {
    let before = if let [.., a, b] = chain { less(*b, *a) } else { [0, 0] };
    let (was, _, from) = around(before);
    let table = if follows_none && chain.is_empty() { 4 } else { [1, 8, 32].iter().filter(|size| was >= **size).count() };
    let (size, at, part) = around(step);
    let mut words = number(SIZE + table, size).to_vec();
    if size > 0 {
        let first = |part: i32| (part * size + 1) / 2;
        words.push(if was > 0 { Symbol(TURN + 1, (part - from).rem_euclid(16) as usize) } else { Symbol(TURN, part as usize) });
        words.push(even(first(part + 1) - first(part), at - first(part)));
    }
    words
}

/// Which symbol tells a corner between two others, and where along the way it is; if one does.
fn between(last: P, next: P, corner: P) -> Option<(usize, Word)> {
    let (way, to) = (less(next, last), less(corner, last));
    let axis = usize::from(way[1].abs() > way[0].abs());
    let (long, u) = (way[axis].abs(), to[axis] * way[axis].signum());
    if !(1..long).contains(&u) {
        return None;
    }
    let straight = (f64::from(way[1 - axis]) * f64::from(u) / f64::from(long) + 0.5).floor() as i32;
    let symbol = to[1 - axis] - straight + 25;
    (13..=37).contains(&symbol).then(|| (symbol as usize, even(long - 1, u - 1)))
}

/// A chain of the piece above, and one of its corners.
type At = (usize, usize);

/// Where the next way begins, from there on.
fn next_way(above: &[Chain], (chain, corner): At) -> Option<At> {
    let begins = |(c, i): &At| inside(above[*c].1[*i]) && (*i == 0 || !inside(above[*c].1[*i - 1]));
    (chain..above.len()).flat_map(|c| (if c == chain { corner } else { 0 }..above[c].1.len()).map(move |i| (c, i))).find(begins)
}

/// A chain as it is looked at for ways.
fn turned(chain: &[P]) -> Vec<P> {
    match chain.iter().rposition(|p| !inside(*p)) {
        Some(i) if chain.first() == chain.last() && inside(chain[0]) => [&chain[i..], &chain[1..=i]].concat(),
        _ => chain.to_vec(),
    }
}

/// The corners of a chain, from the end of the one before on, or along a way. Up to which corner
/// that has been spoken of.
fn corners(r: &mut Random, words: &mut Vec<Word>, chain: &[P], mut last: P, way: Option<(&[P], usize)>) -> usize {
    let (above, mut t) = way.unwrap_or((&[], 0));
    let before_the_end = above.len() - usize::from(above.len() > 1 && above.first() == above.last());
    if way.is_some() {
        last = above[t.max(1) - 1];
    }
    let mut table = ON + 1;
    for (n, corner) in chain.iter().copied().enumerate() {
        if n > 0 && n + 1 == chain.len() && corner == chain[0] {
            words.push(Symbol(table, 2));
            return t;
        }
        // All that can tell it.
        let step = step(&chain[..n], way.is_none(), less(corner, last));
        let mut told = vec![if n == 0 && way.is_none() { step } else { [vec![Symbol(table, 0)], step].concat() }];
        for (gone, next) in above[t..].iter().enumerate() {
            let [x, y] = less(corner, *next);
            if x.abs().max(y.abs()) < 2 {
                told.push([vec![Symbol(table, 3); gone], vec![Symbol(table, (3 * x + y + 8) as usize)]].concat());
            }
        }
        if let Some((symbol, along)) = above.get(t).and_then(|next| between(last, *next, corner)) {
            told.push(vec![Symbol(table, symbol), along]);
        }
        let told = told.swap_remove(r.below(told.len() as u64) as usize);
        let spoken_of = told.iter().filter(|word| matches!(word, Symbol(LAST..=6, 3..=12))).count();
        t += spoken_of;
        words.extend(told);
        last = corner;
        table = if n > 0 && corner.iter().any(|at| [0, T].contains(at)) || way.is_some() && t >= before_the_end {
            LAST
        } else if way.is_none() {
            FREE
        } else {
            ON + usize::from(spoken_of > 0)
        };
    }
    words.push(Symbol(table, 1));
    t
}

/// The chains of a piece, and those of the one above it as this one sees them.
fn chains(r: &mut Random, words: &mut Vec<Word>, kind: Kind, chains: &[Chain], above: &[Chain]) {
    let above: Vec<Chain> = above.iter().map(|(rank, chain)| (*rank, turned(chain))).collect();
    let (mut from, mut last, mut before) = ((0, 0), [T / 2; 2], 0);
    for (rank, chain) in chains {
        let mut way = next_way(&above, from);
        while let Some((c, i)) = way.filter(|_| r.once_in(4)) {
            words.push(Symbol(CHAIN, 1));
            from = (c, i + 1);
            way = next_way(&above, from);
        }
        // No step can be as long as two tiles.
        let near = |(c, i): &At| around(less(chain[0], above[*c].1[i.max(&1) - 1])).0 < 2 * T;
        if let Some((c, i)) = way.filter(near).filter(|(c, _)| above[*c].0 == *rank && !r.once_in(4)) {
            words.push(Symbol(CHAIN, 0));
            from = (c, corners(r, words, chain, last, Some((&above[c].1, i))).max(i + 1));
        } else {
            words.push(Symbol(CHAIN, 2));
            if kind == Kind::Lines {
                words.extend(number(RANK, i32::from(rank - before)));
            }
            corners(r, words, chain, last, None);
        }
        (last, before) = (chain[chain.len() - 1], *rank);
    }
    while let Some((c, i)) = next_way(&above, from) {
        words.push(Symbol(CHAIN, 1));
        from = (c, i + 1);
    }
    words.push(Symbol(CHAIN, 3));
}

/// Codes for all symbols that occur, and for some more, as long as chance wants them.
fn some_lengths(r: &mut Random, words: &[Word]) -> Vec<u8> {
    let occur: HashSet<At> =
        words.iter().filter_map(|word| if let Symbol(table, symbol) = word { Some((*table, *symbol)) } else { None }).collect();
    let mut all = Vec::new();
    for (table, symbols) in TABLES.into_iter().enumerate() {
        // Those that occur, and then the others, in any order.
        let mut order: Vec<(bool, u64, usize)> = (0..symbols).map(|symbol| (!occur.contains(&(table, symbol)), r.next(), symbol)).collect();
        order.sort_unstable();
        let least = order.iter().filter(|(not, ..)| !not).count().max(2);
        let codes = least + r.below((symbols - least) as u64 + 1) as usize;
        // One is cut into two until there are enough.
        let mut lengths = vec![0];
        while lengths.len() < codes {
            let i = r.below(lengths.len() as u64) as usize;
            if lengths[i] < 9 {
                lengths[i] += 1;
                lengths.push(lengths[i]);
            }
        }
        let mut of = vec![0; symbols];
        order.iter().zip(lengths).for_each(|((_, _, symbol), length)| of[*symbol] = length);
        all.extend(of);
    }
    all
}

/// The code of a symbol, and in how many bits: how much of all codes is given out before it.
fn code(lengths: &[u8], symbol: usize) -> (i32, u32) {
    let own = lengths[symbol];
    assert!(own > 0, "a symbol without a code");
    let before = lengths.iter().enumerate().filter(|(other, length)| **length > 0 && (**length, *other) < (own, symbol));
    (before.map(|(_, length)| 1 << (own - length)).sum(), u32::from(own))
}

/// All of a block behind the places in it, and how many bits come before each word (and behind the
/// last).
fn text(lengths: &[u8], words: &[Word]) -> (Vec<u8>, Vec<usize>) {
    let mut first = 0;
    let of_table = TABLES.map(|symbols| {
        first += symbols;
        &lengths[first - symbols..first]
    });
    let codes = of_table.map(|lengths| {
        (0..lengths.len()).map(|symbol| if lengths[symbol] > 0 { code(lengths, symbol) } else { (0, 0) }).collect::<Vec<_>>()
    });
    let (mut bits, mut starts) = (Vec::new(), Vec::new());
    for word in words {
        starts.push(bits.len());
        let (value, count) = match *word {
            Symbol(table, symbol) => codes[table][symbol],
            Bits(value, count) => (value, count),
        };
        assert!(count > 0 || matches!(word, Bits(..)), "{word:?} has no code");
        bits.extend((0..count).rev().map(|bit| (value >> bit & 1) as u8));
    }
    starts.push(bits.len());
    let mut out: Vec<u8> = lengths.chunks(2).map(|two| two[0] | two[1] << 4).collect();
    out.extend(bits.chunks(8).map(|eight| eight.iter().enumerate().map(|(i, bit)| bit << (7 - i)).sum::<u8>()));
    out.extend([0; 8]);
    (out, starts)
}

// ------------------------------------------------------------------------------------ the file --

/// A block, but for the places of those below it.
#[derive(Clone)]
struct Draft {
    /// Which piece has its quarters in it. The first has the faces.
    above: Option<usize>,
    /// Which pieces are in it.
    pieces: Vec<usize>,
    /// Which drafts are below it.
    below: Vec<usize>,
    words: Vec<Word>,
}

/// Cuts the pieces of a layer into blocks, and says in words what is in each.
fn drafts(r: &mut Random, kind: Kind, pieces: &[Piece]) -> Vec<Draft> {
    let quarters = |piece: &Piece| (0..4).map(|quarter| seen(&piece.chains, quarter)).collect::<Vec<_>>();
    let mut all = vec![Draft { above: None, pieces: (0..6).collect(), below: Vec::new(), words: Vec::new() }];
    let mut n = 0;
    while n < all.len() {
        let mut above = all[n].above.map_or(vec![Vec::new(); 6], |piece| quarters(&pieces[piece]));
        let mut i = 0;
        while i < all[n].pieces.len() {
            let which = all[n].pieces[i];
            let piece = &pieces[which];
            let mut what = piece.what;
            if let Some(first) = piece.quarters {
                if r.once_in(3) {
                    what += 8;
                    let below = all.len();
                    all[n].below.push(below);
                    all.push(Draft { above: Some(which), pieces: (first..first + 4).collect(), below: Vec::new(), words: Vec::new() });
                } else {
                    what += 4;
                    all[n].pieces.extend(first..first + 4);
                    above.extend(quarters(piece));
                }
            }
            let words = &mut all[n].words;
            words.push(Symbol(KIND, what));
            if piece.what > 1 {
                chains(r, words, kind, &piece.chains, &above[i]);
            }
            i += 1;
        }
        n += 1;
    }
    all
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }))
}

/// What the sum of a block has that is below this piece, in a layer with this name, or the first there.
fn number_of(name: &[u8; 8], piece: Option<&Piece>) -> u32 {
    let four = |at: usize| (0..4).map(|i| u32::from(name[at + i]) << (8 * i)).sum();
    let mut all = vec![four(0), four(4)];
    if let Some(Piece { tile: Tile { level, face, x, y }, chains, .. }) = piece {
        all.extend([u32::from(*level), u32::from(*face), *x, *y]);
        for (rank, corners) in chains {
            all.extend([u32::from(*rank), corners.len() as u32]);
            all.extend(corners.iter().map(|[x, y]| (x + 65536 * y) as u32));
        }
    }
    // (128 bits have room for all of a product.)
    let turned = |n: u128| n * (1 << 23) % (1 << 64) + n / (1 << 41);
    let n = all.into_iter().fold(0, |n, k| (turned(n) ^ u128::from(k)) * 0x9e37_79b9_7f4a_7c15 % (1 << 64));
    (n / (1 << 32)) as u32
}

#[derive(Clone)]
struct Placed {
    at: u64,
    bytes: Vec<u8>,
    /// Pieces, chains, corners, blocks below, and words of the pieces above these.
    numbers: [u32; 5],
    /// The block that has its place, and as which of the places in it. The head has that of the first.
    above: Option<At>,
    /// That of the piece above it. (The first of a layer has that of the layer, whatever is here.)
    number: u32,
}

/// Bytes of the head but for its layers, of each of these, and of a place.
const HEAD: usize = 27 + 4;
const LAYER: usize = 11 + 24 + PLACE;
const PLACE: usize = 12 + 24;

impl Placed {
    fn below(&self) -> usize {
        self.numbers[3] as usize
    }

    fn place(&self) -> Vec<u8> {
        let mut out = self.at.to_le_bytes().to_vec();
        out.extend((crc32(&self.bytes) ^ self.number).to_le_bytes());
        out.extend((self.bytes.len() as u32).to_le_bytes());
        out.extend(self.numbers.iter().flat_map(|n| n.to_le_bytes()));
        out
    }
}

/// What the head says of a layer.
#[derive(Clone)]
struct Named {
    name: [u8; 8],
    kind: u8,
    version: u8,
    levels: u8,
    largest: [u32; 6],
    first: usize,
}

/// A file, but for what is between its blocks. That may be more than there is memory.
#[derive(Clone)]
struct File {
    /// What it is about: only zeros for the whole Earth.
    about: [u8; 10],
    end: u64,
    layers: Vec<Named>,
    blocks: Vec<Placed>,
}

impl File {
    /// Puts the places of all blocks and their sums where they belong, and gives the head.
    fn sealed(&mut self) -> Vec<u8> {
        for i in (0..self.blocks.len()).rev() {
            let place = self.blocks[i].place();
            if let Some((above, n)) = self.blocks[i].above {
                self.blocks[above].bytes[PLACE * n..PLACE * (n + 1)].copy_from_slice(&place);
            }
        }
        let mut head = b"WORLD\0\0\x01".to_vec();
        head.extend(self.about);
        head.extend(self.end.to_le_bytes());
        head.push(self.layers.len() as u8);
        for layer in &self.layers {
            head.extend(layer.name);
            head.extend([layer.kind, layer.version, layer.levels]);
            head.extend(layer.largest.iter().flat_map(|n| n.to_le_bytes()));
            head.extend(Placed { number: number_of(&layer.name, None), ..self.blocks[layer.first].clone() }.place());
        }
        let sum = crc32(&head);
        head.extend(sum.to_le_bytes());
        head
    }

    /// Which one is there.
    fn which(&self, block: &Block) -> usize {
        self.blocks.iter().position(|placed| placed.at == block.range().start).expect("no block begins there")
    }

    fn read(&self, block: &Block) -> &[u8] {
        let bytes = &self.blocks[self.which(block)].bytes;
        assert_eq!(bytes.len() as u64, block.range().end - block.range().start);
        bytes
    }
}

/// One layer: what is in it, and in which blocks.
struct Written {
    name: String,
    kind: Kind,
    levels: u8,
    pieces: Vec<Piece>,
    drafts: Vec<Draft>,
}

fn some_layer(r: &mut Random, name: &str) -> Written {
    let kind = if r.once_in(2) { Kind::Areas } else { Kind::Lines };
    let levels = 1 + r.below(u64::from(MAX_LEVELS)) as u8;
    let pieces = some_pieces(r, kind, levels);
    let drafts = drafts(r, kind, &pieces);
    Written { name: name.to_string(), kind, levels, pieces, drafts }
}

/// Puts the blocks of all layers into a file, in any order, and now and then far behind the one before.
/// With it: of which layer each is, and which of its drafts. (Of these each comes behind the one that
/// has its place, wherever they are in the file.)
fn some_file(r: &mut Random, layers: &[Written]) -> (File, Vec<(usize, usize)>) {
    let mut file = File { about: [0; 10], end: (HEAD + LAYER * layers.len()) as u64, layers: Vec::new(), blocks: Vec::new() };
    let mut which = Vec::new();
    // Which could come next: the draft of a layer, and where its place stands.
    let mut next: Vec<(usize, usize, Option<At>)> = (0..layers.len()).map(|layer| (layer, 0, None)).collect();
    let mut first = vec![0; layers.len()];
    let mut largest = vec![[0; 6]; layers.len()];
    while let Some((layer, draft, place)) = next.pop() {
        let Written { name, pieces: all, drafts, .. } = &layers[layer];
        let Draft { above, pieces, below, words } = &drafts[draft];
        let sizes = |pieces: &mut dyn Iterator<Item = usize>| {
            let chains: Vec<usize> = pieces.flat_map(|piece| &all[piece].chains).map(|(_, corners)| corners.len()).collect();
            [chains.len(), chains.iter().sum()]
        };
        let [chains, corners] = sizes(&mut pieces.iter().copied());
        let [chains_above, corners_above] = sizes(&mut below.iter().filter_map(|below| drafts[*below].above));
        let numbers = [pieces.len(), chains, corners, below.len(), 2 * chains_above + corners_above].map(|n| n as u32);
        let bytes = [vec![0; PLACE * below.len()], text(&some_lengths(r, words), words).0].concat();
        if place.is_none() {
            first[layer] = file.blocks.len();
        }
        next.extend(below.iter().enumerate().map(|(n, below)| (layer, *below, Some((file.blocks.len(), n)))));
        largest[layer][0] = largest[layer][0].max(bytes.len() as u32);
        largest[layer][1..].iter_mut().zip(numbers).for_each(|(most, n)| *most = n.max(*most));
        let number = number_of(&eight(name), above.map(|piece| &all[piece]));
        file.blocks.push(Placed { at: 0, bytes, numbers, above: place, number });
        which.push((layer, draft));
    }
    let mut rest: Vec<usize> = (0..file.blocks.len()).collect();
    while !rest.is_empty() {
        let block = &mut file.blocks[rest.swap_remove(r.below(rest.len() as u64) as usize)];
        let most = 1 << r.below(50);
        block.at = file.end + if r.once_in(4) { r.below(most) } else { 0 };
        file.end = block.at + block.bytes.len() as u64;
    }
    for ((layer, first), largest) in layers.iter().zip(first).zip(largest) {
        let kind = if layer.kind == Kind::Areas { 1 } else { 2 };
        file.layers.push(Named { name: eight(&layer.name), kind, version: 1, levels: layer.levels, largest, first });
    }
    (file, which)
}

/// A name, and zeros behind it.
fn eight(name: &str) -> [u8; 8] {
    let mut eight = [0; 8];
    eight[..name.len()].copy_from_slice(name.as_bytes());
    eight
}

/// Memory for this block, and no more.
fn room_for(block: &Block) -> Room {
    let mut layer = *block.layer;
    layer.largest = block.extent();
    Room::of(&[layer], Room::memory(&[layer]) as usize).expect("as much as is allowed")
}

/// Reads a block in a room of its own.
fn read(block: &Block, bytes: &[u8]) -> Result<(Vec<Piece>, Below), Refused> {
    read_in(&mut room_for(block), block, bytes)
}

fn read_in(room: &mut Room, block: &Block, bytes: &[u8]) -> Result<(Vec<Piece>, Below), Refused> {
    let layer = block.layer;
    let chain = |corners: &[Corner]| corners.iter().map(|corner| corner.map(i32::from)).collect();
    let (read, below) = block.read(bytes, room)?;
    let pieces = match read {
        Content::Areas(read) => {
            assert_eq!((layer.kind, read.tile(), read.levels()), (Layer::AREAS, block.tile(), layer.levels));
            let what = |cover| match cover {
                Cover::None => 0,
                Cover::All => 1,
                Cover::Part { corner } => 2 + usize::from(corner),
            };
            let piece = |(i, piece): (usize, &mosaic::Piece)| Piece {
                tile: piece.tile,
                what: what(piece.cover),
                quarters: piece.quarters(),
                chains: read.chains(i).map(|c| (0, chain(c))).collect(),
            };
            read.pieces().iter().enumerate().map(piece).collect()
        }
        Content::Lines(read) => {
            assert_eq!((layer.kind, read.tile(), read.levels()), (Layer::LINES, block.tile(), layer.levels));
            let piece = |(i, piece): (usize, &strokes::Piece)| {
                // (Dashes are the last ones.)
                let whole = read.of(i).len() - read.dashes(i);
                let rank = |n: usize, rank: u8| if n < whole { rank } else { rank + 64 };
                let lines = read.of(i).enumerate();
                let chains: Vec<Chain> = lines.map(|(n, stroke)| (rank(n, stroke.rank), chain(stroke.corners))).collect();
                Piece { tile: piece.tile, what: if chains.is_empty() { 0 } else { 2 }, quarters: piece.quarters(), chains }
            };
            read.pieces().iter().enumerate().map(piece).collect()
        }
    };
    Ok((pieces, below.clone()))
}

/// What comes out of a block, and which piece is above it.
type Out = (Option<Piece>, Result<Vec<Piece>, Refused>);

/// Reads all of a file. Of a block that has its place in one that is refused nothing comes out.
fn read_all(file: &File, head: &World) -> Vec<Option<Out>> {
    fn go_down(file: &File, block: &Block, above: Option<Piece>, outs: &mut [Option<Out>]) {
        let out = read(block, file.read(block)).map(|(pieces, below)| {
            assert_eq!(below.places.len(), block.extent().below as usize);
            for block in below.blocks(block.layer) {
                let above = pieces.iter().find(|piece| Some(piece.tile) == block.tile()).expect("no piece is above it");
                go_down(file, &block, Some(above.clone()), outs);
            }
            pieces
        });
        let before = outs[file.which(block)].replace((above, out));
        assert_eq!(before, None, "one block has two places");
    }
    let mut outs = vec![None; file.blocks.len()];
    head.layers.iter().for_each(|layer| go_down(file, &layer.first(), None, &mut outs));
    outs
}

/// What should come out of a block.
fn expected(layer: &Written, draft: &Draft) -> Vec<Piece> {
    let piece = |i: &usize| {
        let piece = layer.pieces[*i].clone();
        Piece { quarters: piece.quarters.and_then(|first| draft.pieces.iter().position(|i| *i == first)), ..piece }
    };
    draft.pieces.iter().map(piece).collect()
}

#[test]
fn e2e_the_world_comes_out_as_it_went_in() {
    let mut r = Random(2028);
    // How often each symbol occurs, how many blocks there are, how many have pieces above them that say
    // something, and how many stand before the one that has their place.
    let mut symbols = TABLES.map(|symbols| vec![0; symbols]);
    let (mut most, mut far, mut guided, mut before) = (0, 0, 0, 0);
    for n in 0..200 {
        let mut names: Vec<String> =
            (0..1 + r.below(4)).map(|_| (0..1 + r.below(8)).map(|_| (b'a' + r.below(3) as u8) as char).collect()).collect();
        names.sort_unstable();
        names.dedup();
        let layers: Vec<Written> = names.iter().map(|name| some_layer(&mut r, name)).collect();
        let (mut file, which) = some_file(&mut r, &layers);
        let head = file.sealed();
        let read_head = world(&head).unwrap_or_else(|refused| panic!("file {n}: {refused}"));
        assert_eq!(read_head.bytes, file.end);
        assert_eq!(read_head.layers.len(), layers.len());
        for (written, layer) in layers.iter().zip(&read_head.layers) {
            assert_eq!((layer.name(), layer.levels, layer.version), (&*written.name, written.levels, 1));
            assert_eq!(read_head.layer(&written.name), Some(layer));
        }
        let outs = read_all(&file, &read_head);
        for ((out, block), (layer, draft)) in outs.into_iter().zip(&file.blocks).zip(which) {
            let (written, draft) = (&layers[layer], &layers[layer].drafts[draft]);
            let (above, out) = out.expect("nobody has its place");
            let out = out.unwrap_or_else(|refused| panic!("file {n}: {refused}"));
            assert!(out == expected(written, draft), "file {n}, a block of {}", written.name);
            assert_eq!(above.map(|piece| piece.tile), draft.above.map(|piece| written.pieces[piece].tile));
            far += usize::from(block.at >> 32 > 0);
            before += usize::from(block.above.is_some_and(|(above, _)| block.at < file.blocks[above].at));
            guided += usize::from(draft.above.is_some_and(|piece| !written.pieces[piece].chains.is_empty()));
            draft.words.iter().for_each(|word| {
                if let Symbol(table, symbol) = word {
                    symbols[*table][*symbol] += 1
                }
            });
        }
        most = most.max(file.blocks.len());
    }
    assert!(most > 20 && far > 100 && guided > 100, "{most} blocks at most, {far} are beyond 4 GB, {guided} have a guide");
    assert!(before > 100, "{before} stand before the one that has their place");
    // All that can be said has been said. (No corner is gone where there is no way, and none but the
    // first is no step away from the one before it.)
    for (table, symbols) in symbols.iter().enumerate() {
        let never: Vec<usize> = (0..symbols.len()).filter(|symbol| symbols[*symbol] == 0).collect();
        let expected: &[usize] = match table {
            FREE => &[3],
            8..=10 => &[0],
            _ => &[],
        };
        assert_eq!(never, expected, "table {table}: {symbols:?}");
    }
}

// ------------------------------------------------------------------------------- broken rules --

/// Codes for all symbols, as long as each other or one bit longer.
fn even_lengths() -> Vec<u8> {
    let of = |symbols: usize| {
        let k = symbols.ilog2();
        let short = (2 << k) - symbols;
        (0..symbols).map(move |symbol| (k + u32::from(symbol >= short)) as u8)
    };
    TABLES.into_iter().flat_map(of).collect()
}

/// A layer that is one block with these words, which has so many pieces, chains, corners and blocks
/// below as it says, and nothing in the pieces above those. `below` are their places.
fn one_block(kind: Kind, levels: u8, numbers: [u32; 4], below: &[u8], words: &[Word]) -> File {
    let bytes = [below, &text(&even_lengths(), words).0].concat();
    let kind = if kind == Kind::Areas { 1 } else { 2 };
    let layer = Named { name: *b"layer\0\0\0", kind, version: 1, levels, largest: [u32::MAX; 6], first: 0 };
    let [pieces, chains, corners, below] = numbers;
    let numbers = [pieces, chains, corners, below, 0];
    let at = (HEAD + LAYER) as u64;
    let end = at + bytes.len() as u64;
    let blocks = vec![Placed { at, bytes, numbers, above: None, number: 0 }];
    File { about: [0; 10], end, layers: vec![layer], blocks }
}

/// Reads the head and the first block of a file. What comes out, or why nothing does, is the same if
/// there is room for more.
fn first_block(file: &mut File) -> Result<Vec<Piece>, Refused> {
    let head = file.sealed();
    let mut layer = world(&head).expect("the head is right").layers[0];
    let out = read(&layer.first(), file.read(&layer.first()));
    layer.largest = Extent::new(layer.first().extent().numbers().map(|n| n + 20));
    let mut room = Room::of(&[layer], 1 << 30).expect("as much as is allowed");
    assert_eq!(read_in(&mut room, &layer.first(), file.read(&layer.first())), out);
    out.map(|(out, _)| out)
}

/// A piece with nothing in it.
fn empty(tile: Tile) -> Piece {
    Piece { tile, what: 0, quarters: None, chains: Vec::new() }
}

/// A chain that follows none, told by steps. `more`: how much higher its rank is, if it is a line.
fn alone(more: Option<i32>, last: P, chain: &[P]) -> Vec<Word> {
    let mut words = vec![Symbol(CHAIN, 2)];
    words.extend(more.iter().flat_map(|more| number(RANK, *more)));
    corners(&mut Random(0), &mut words, chain, last, None);
    words
}

const ACROSS: [P; 3] = [[0, 2000], [1000, 1800], [T, 2000]];
const ROUND: [P; 4] = [[100, 100], [200, 100], [200, 200], [100, 100]];

/// The first face has a line of rank 3 across it, one of rank 5 that goes round, and quarters. In
/// the lower left one are the chains given, and nothing in all others.
fn with_quarter(chains: &[Word]) -> Vec<Word> {
    let empty = vec![Symbol(KIND, 0); 5];
    let face = [vec![Symbol(KIND, 6)], alone(Some(3), [T / 2; 2], &ACROSS), alone(Some(2), ACROSS[2], &ROUND), vec![Symbol(CHAIN, 3)]];
    [face.concat(), empty.clone(), vec![Symbol(KIND, 2)], chains.to_vec(), empty[..3].to_vec()].concat()
}

/// What the lower left quarter says of the two: the first turns off a little, the second is as it was.
fn both() -> [Vec<Word>; 2] {
    let begins = ON + 1;
    let across = [Symbol(CHAIN, 0), Symbol(begins, 8), Symbol(begins, 5), Symbol(begins, 25), even(6192, 2096), Symbol(LAST, 1)];
    let round = [Symbol(CHAIN, 0), Symbol(begins, 8), Symbol(begins, 8), Symbol(begins, 8), Symbol(LAST, 2)];
    [across.to_vec(), round.to_vec()]
}

/// The face with the two lines, and what is in its quarters.
fn face(face: u8) -> Piece {
    Piece { what: 2, chains: vec![(3, ACROSS.to_vec()), (5, ROUND.to_vec())], ..empty(Tile::whole(face)) }
}

fn quarters(face: u8) -> [Piece; 4] {
    let lines = vec![(3, vec![[0, 4000], [1999, 3600], [T, 3735]]), (5, vec![[200, 200], [400, 200], [400, 400], [200, 200]])];
    let mut quarters = [0, 1, 2, 3].map(|quarter| empty(Tile::whole(face).quarter(quarter)));
    (quarters[0].what, quarters[0].chains) = (2, lines);
    quarters
}

/// The same on the second face, but the quarters are in a block of their own. With it: up to which
/// word the first block is read until the place of that is looked at, and all its words.
fn two_blocks() -> (File, usize, Vec<Word>) {
    let [across, round] = both();
    let (none, end) = (Symbol(KIND, 0), Symbol(CHAIN, 3));
    let mut words = vec![none, Symbol(KIND, 10)];
    words.extend([alone(Some(3), [T / 2; 2], &ACROSS), alone(Some(2), ACROSS[2], &ROUND), vec![end]].concat());
    let read = words.len();
    words.extend([none; 4]);
    let mut file = one_block(Kind::Lines, 2, [6, 2, 7, 1], &[0; PLACE], &words);
    file.blocks[0].numbers[4] = 2 * 2 + 7;
    let bytes = text(&even_lengths(), &[&[Symbol(KIND, 2)][..], &across, &round, &[end, none, none, none]].concat()).0;
    let number = number_of(&file.layers[0].name, Some(&face(1)));
    file.blocks.push(Placed { at: file.end, bytes, numbers: [4, 2, 7, 0, 0], above: Some((0, 0)), number });
    file.end += file.blocks[1].bytes.len() as u64;
    let [first, second] = [0, 1].map(|i| file.blocks[i].bytes.len() as u32);
    file.layers[0].largest = [first.max(second), 6, 2, 7, 1, 11];
    (file, read, words)
}

/// Two blocks, but the first has these words, and so much is in it. How large one may be is left open.
fn with_first(mut file: File, words: &[Word], numbers: [u32; 5]) -> File {
    file.blocks[0].bytes = [vec![0; PLACE], text(&even_lengths(), words).0].concat();
    file.blocks[0].numbers = numbers;
    file.blocks[1].at = file.blocks[0].at + file.blocks[0].bytes.len() as u64;
    file.end = file.blocks[1].at + file.blocks[1].bytes.len() as u64;
    file.layers[0].largest = [u32::MAX; 6];
    file
}

/// At which byte of a block with a place and these words a reader is that has read so many of them.
fn behind(words: &[Word], read: usize) -> usize {
    PLACE + 122 + text(&even_lengths(), words).1[read] / 8
}

#[test]
fn e2e_every_broken_rule_of_a_block_is_named() {
    let [across, round] = both();
    let end = [Symbol(CHAIN, 3)];
    let numbers = [10, 4, 14, 0];
    let good = with_quarter(&[&across[..], &round, &end].concat());
    let out = first_block(&mut one_block(Kind::Lines, 2, numbers, &[], &good)).unwrap();
    let mut expected: Vec<Piece> = (0..6).map(|face| empty(Tile::whole(face))).collect();
    expected[0] = Piece { quarters: Some(6), ..face(0) };
    expected.extend(quarters(0));
    assert_eq!(out, expected);

    // What is said in the quarter, up to which word it is read, and what is wrong with it.
    let nothing = "bits that mean nothing";
    let outside = "a corner outside of its tile";
    let before = with_quarter(&[]).len() - 3;
    let refused = |name: &str, chains: &[&[Word]], read: usize, why: &'static str| {
        let words = with_quarter(&chains.concat());
        let refused = first_block(&mut one_block(Kind::Lines, 2, [10, 9, 99, 0], &[], &words)).expect_err(name);
        let at = 122 + text(&even_lengths(), &words).1[before + read] / 8;
        assert_eq!(refused, Refused { at, why: Why::Malformed(why) }, "{name}");
    };
    let (along, after) = (ON + 1, across.len() + 1);
    let follow = |words: &[Word]| [&[Symbol(CHAIN, 0)], words].concat();
    let as_it_was = Symbol(along, 8);
    let gone = Symbol(along, 3);
    refused("a third way", &[&across, &round, &[Symbol(CHAIN, 0)]], after + round.len(), nothing);
    refused("a third way left out", &[&across, &round, &[Symbol(CHAIN, 1)]], after + round.len(), nothing);
    refused("a way that is forgotten", &[&across, &end], after, nothing);
    refused("lines, but none", &[&[Symbol(CHAIN, 1); 2], &end], 3, nothing);
    refused("a step after what is gone", &[&follow(&[gone]), &[Symbol(along, 0)], &step(&[], false, [9, 9])], 1, nothing);
    refused("the end after what is gone", &[&follow(&[as_it_was, as_it_was, gone, Symbol(along, 1)])], 1, nothing);
    refused("a new one after what is gone", &[&follow(&[gone, Symbol(along, 25), even(1999, 9)])], 1, nothing);
    let last = [as_it_was, as_it_was, as_it_was, Symbol(LAST, 3), Symbol(LAST, 2)];
    refused("the first once more after what is gone", &[&across, &follow(&last)], after, nothing);
    refused("more gone than there are", &[&follow(&[gone; 5])], 1, nothing);
    // Its last corner is another one than the first by a step.
    let whole = [as_it_was, as_it_was, as_it_was, Symbol(LAST, 11)];
    refused("a known one behind the end", &[&across, &follow(&whole), &[Symbol(LAST, 8)]], after, nothing);
    refused("a new one behind the end", &[&across, &follow(&whole), &[Symbol(LAST, 25)]], after, nothing);
    for to in [199, 200] {
        let words = [vec![as_it_was, Symbol(along, 0)], step(&[[200, 200]], false, [to, 0]), vec![Symbol(ON, 25)]].concat();
        refused("a new one where there is no room", &[&across, &follow(&words)], after, nothing);
    }
    refused("an end instead of going round", &[&across, &follow(&whole[..3]), &[Symbol(LAST, 8), Symbol(LAST, 1)]], after, nothing);
    refused("the first once more, but there is none", &[&across, &follow(&[Symbol(along, 2)])], after, nothing);
    // Of the eight steps of size 1 none begins in the second part of sixteen.
    let no_step = [as_it_was, Symbol(along, 0), Symbol(SIZE, 1), Symbol(TURN, 1)];
    refused("a step where there is none", &[&across, &follow(&no_step)], after, nothing);
    refused("a known one outside", &[&follow(&[Symbol(along, 5)])], 1, outside);
    for to in [[-201, 0], [0, -201], [T - 199, 0], [0, T - 199]] {
        let words = [vec![as_it_was, Symbol(along, 0)], step(&[[200, 200]], false, to)].concat();
        refused("a step to outside", &[&across, &follow(&words)], after, outside);
    }
    let twice = [vec![as_it_was, Symbol(along, 0)], step(&[[200, 200]], false, [0, 0]), vec![Symbol(ON, 8), Symbol(along, 1)]].concat();
    refused("no step", &[&across, &follow(&twice)], after + twice.len(), "the same corner twice");
    refused("one corner", &[&follow(&[as_it_was, Symbol(along, 1)])], 3, "a stroke of fewer than two corners");
    let line = |more| alone(Some(more), [T / 2; 2], &[[5, 5], [9, 9]]);
    // Behind that one: a corner is told from the last one before it.
    let next = |more| alone(Some(more), [9, 9], &[[5, 5], [9, 9]]);
    refused("a lower rank", &[&line(4), &across], line(4).len() + across.len(), "strokes that are not in the order of their ranks");
    refused(
        "a line behind a dash",
        &[&line(64), &across],
        line(64).len() + across.len(),
        "strokes that are not in the order of their ranks",
    );
    refused("a rank that there is not", &[&line(63)], line(63).len(), "no such rank");
    refused("nor for a dash", &[&line(126), &next(1)], line(126).len() + next(1).len(), "no such rank");
    refused("a dash behind the last one", &[&line(126), &next(127)], line(126).len() + next(127).len(), "no such rank");
    refused("more ranks than there are numbers", &[&line(127), &line(127), &line(127)], line(127).len(), "no such rank");

    // Marks: of lines there are none that cover something.
    let ends = "a finer piece than there are levels";
    let no_block = "a block where none can be";
    for (mark, why) in [(1, nothing), (3, nothing), (5, nothing), (4, ends), (7, nothing), (8, no_block), (9, nothing)] {
        let mut words = with_quarter(&[&across[..], &round, &end].concat());
        words[before - 1] = Symbol(KIND, mark);
        if mark & 2 == 0 {
            words.drain(before..before + across.len() + round.len() + 1);
        }
        let at = 122 + text(&even_lengths(), &words).1[if mark & 2 == 0 { before } else { words.len() - 3 }] / 8;
        let refused = first_block(&mut one_block(Kind::Lines, 2, numbers, &[], &words));
        assert_eq!(refused, Err(Refused { at, why: Why::Malformed(why) }), "mark {mark}");
    }
    // Those that are in a block below would be finer, too.
    let (mut file, read, words) = two_blocks();
    file.layers[0].levels = 1;
    assert_eq!(first_block(&mut file), Err(Refused { at: behind(&words, read), why: Why::Malformed(ends) }));

    // More or less than announced. How much of it is read before that is noticed?
    let (bytes, starts) = text(&even_lengths(), &good);
    let words_of = |chains: &[Vec<Word>]| 1 + chains.concat().len();
    let first = [alone(Some(3), [T / 2; 2], &ACROSS), alone(Some(2), ACROSS[2], &ROUND)];
    let mut all = Vec::new();
    let more = "more corners than announced";
    all.push(([10, 4, 2, 0], Some(words_of(&first[..1])), more));
    all.push(([10, 4, 3, 0], Some(words_of(&first)), more));
    all.push(([10, 4, 6, 0], Some(words_of(&first)), more));
    all.push(([10, 4, 15, 0], None, "fewer strokes or corners than announced"));
    all.push(([10, 3, 20, 0], Some(before + words_of(&[across.clone(), round.clone()]) - 1), "more strokes than announced"));
    all.push(([10, 5, 14, 0], None, "fewer strokes or corners than announced"));
    // No room is left for a chain, or for one of its corners: where the corners of it begin is the
    // last place that is known.
    let no_room = "more chains or corners than announced";
    all.push(([10, 0, 0, 0], Some(4), no_room));
    all.push(([10, 1, 1, 0], Some(4), no_room));
    for numbers in [[10, 4, 13, 0], [10, 3, 14, 0]] {
        all.push((numbers, Some(before + across.len() + 1), no_room));
    }
    all.push(([5, 4, 14, 0], Some(0), "fewer pieces than faces"));
    all.push(([9, 4, 14, 0], Some(words_of(&first) + 1), "more pieces than announced"));
    all.push(([11, 4, 14, 0], None, "fewer pieces than announced"));
    for (numbers, words, why) in all {
        let at = match words {
            Some(0) => 0,
            Some(words) => 122 + starts[words] / 8,
            None => bytes.len(),
        };
        let refused = first_block(&mut one_block(Kind::Lines, 2, numbers, &[], &good));
        assert_eq!(refused, Err(Refused { at, why: Why::Malformed(why) }), "{numbers:?}");
    }
}

/// Outlines on the same grounds: what the types refuse is refused here.
#[test]
fn e2e_a_block_with_areas_that_are_none_is_refused() {
    let half: &[P] = &[[0, 2000], [1000, 1800], [T, 2000]];
    let island: &[P] = &ROUND;
    let refused = |what: usize, chains: &[&[P]], numbers: [u32; 2]| {
        let mut last = [T / 2; 2];
        let mut words = vec![Symbol(KIND, what)];
        for chain in chains {
            words.extend(alone(None, last, chain));
            last = chain[chain.len() - 1];
        }
        if what & 2 != 0 {
            words.push(Symbol(CHAIN, 3));
        }
        words.extend([Symbol(KIND, 0); 5]);
        first_block(&mut one_block(Kind::Areas, 1, [6, numbers[0], numbers[1], 0], &[], &words))
            .map(|out| out[0].chains.len())
            .map_err(|refused| refused.why)
    };
    let bad = |why| Err(Why::Malformed(why));
    assert_eq!(refused(2, &[island, half], [2, 7]), Ok(2));
    assert_eq!(refused(2, &[half], [1, 3]), Ok(1));
    assert_eq!(refused(3, &[half], [1, 3]), bad("outlines that do not fit together"));
    assert_eq!(refused(2, &[&half[..2]], [1, 2]), bad("a chain that ends inside of its tile"));
    assert_eq!(refused(2, &[&[[1, 1], [5, 5], [1, 1]]], [1, 3]), bad("a closed chain of fewer than three corners"));
    assert_eq!(refused(2, &[], [0, 0]), bad("bits that mean nothing"));
    assert_eq!(refused(4, &[], [0, 0]), bad("a finer piece than there are levels"));
    assert_eq!(refused(2, &[half, island], [1, 7]), bad("more chains or corners than announced"));
    assert_eq!(refused(2, &[half], [1, 4]), bad("fewer chains or corners than announced"));
}

#[test]
fn e2e_codes_that_do_not_fit_together_are_refused() {
    let words = [Symbol(KIND, 0); 6];
    let with = |lengths: &[u8]| {
        let mut file = one_block(Kind::Lines, 1, [6, 0, 0, 0], &[], &words);
        file.blocks[0].bytes.splice(..122, lengths.chunks(2).map(|two| two[0] | two[1] << 4));
        first_block(&mut file)
    };
    let good = even_lengths();
    assert_eq!(with(&good).unwrap().len(), 6);
    let refused = Err(Refused { at: 122, why: Why::Malformed("codes that do not fit together") });
    let mut first = 0;
    for symbols in TABLES {
        // One code is shorter: there are more than there can be. One is longer or not there: something
        // is left over. This holds for the tables that are not used, too.
        for symbol in [first, first + symbols - 1] {
            for change in [good[symbol] - 1, good[symbol] + 1, 0, 10, 15] {
                let mut lengths = good.clone();
                lengths[symbol] = change;
                assert_eq!(with(&lengths), refused, "symbol {symbol}: {change} bits");
            }
        }
        // All that is there is used up, but by codes that are too long. (The first table is in use.)
        if symbols > 11 && first > 0 {
            for longest in [9, 10] {
                let mut lengths = good.clone();
                lengths[first..first + symbols].fill(0);
                (0..longest).for_each(|i| lengths[first + i] = i as u8 + 1);
                lengths[first + longest] = longest as u8;
                assert_eq!(with(&lengths).is_ok(), longest == 9, "{longest} bits, from symbol {first} on");
                // Nothing is left over for one more.
                for more in 9..16 {
                    lengths[first + longest + 1] = more;
                    assert_eq!(with(&lengths), refused, "one more of {more} bits, from symbol {first} on");
                }
            }
        }
        first += symbols;
    }
    assert_eq!(with(&[0; 244]), refused);
    // A block that is too short for them.
    for bytes in [0, 1, 121] {
        let mut file = one_block(Kind::Lines, 1, [6, 0, 0, 0], &[], &words);
        file.blocks[0].bytes.truncate(bytes);
        let why = if bytes == 0 { Why::Truncated } else { Why::Malformed("codes that do not fit together") };
        assert_eq!(first_block(&mut file), Err(Refused { at: bytes, why }));
    }
}

#[test]
fn e2e_nothing_is_left_over_behind_a_block() {
    let [across, round] = both();
    let words = with_quarter(&[&across[..], &round, &[Symbol(CHAIN, 3)]].concat());
    let good = one_block(Kind::Lines, 2, [10, 4, 14, 0], &[], &words);
    let bytes = good.blocks[0].bytes.len();
    let with = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut file = good.clone();
        change(&mut file.blocks[0].bytes);
        file.end = (HEAD + LAYER + file.blocks[0].bytes.len()) as u64;
        first_block(&mut file).map(|out| out.len()).map_err(|refused| refused.why)
    };
    assert_eq!(with(&|_| {}), Ok(10));
    let more = Err(Why::Malformed("more after the end"));
    // Behind the last bit there are others in its byte.
    let last = bytes - 9;
    let bits = text(&even_lengths(), &words).1[words.len()] % 8;
    assert!(bits > 0, "none is left");
    for bit in 0..8 - bits {
        assert_eq!(with(&|bytes| bytes[last] |= 1 << bit), more, "bit {bit}");
    }
    for i in 1..=8 {
        assert_eq!(with(&|bytes| bytes[last + i] = 1), more, "zero {i}");
        // (What is read where a zero is missing is not what was written.)
        assert!(with(&|bytes| bytes.truncate(last + i)).is_err(), "{i} bytes less");
    }
    assert_eq!(with(&|bytes| bytes.push(0)), more);
    // The place of a block that nothing needs.
    let mut file = one_block(Kind::Lines, 1, [6, 0, 0, 1], &[0; PLACE], &[Symbol(KIND, 0); 6]);
    assert_eq!(first_block(&mut file).unwrap_err().why, Why::Malformed("more after the end"));
}

#[test]
fn e2e_a_block_is_where_one_can_be() {
    let (good, behind_the_piece, words) = two_blocks();
    let below = |file: &mut File| {
        let head = file.sealed();
        let layer = world(&head).expect("the head is right").layers[0];
        read(&layer.first(), file.read(&layer.first())).map(|(_, below)| below)
    };
    let kept = below(&mut good.clone()).unwrap();
    let head = world(&good.clone().sealed()).unwrap();
    let blocks: Vec<Block> = kept.blocks(&head.layers[0]).collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].tile(), Some(Tile::whole(1)));
    let bytes = good.blocks[1].bytes.len() as u32;
    let extent = Extent { bytes, pieces: 4, chains: 2, corners: 7, below: 0, words: 0 };
    assert_eq!(blocks[0].extent(), extent);
    assert_eq!(read(&blocks[0], good.read(&blocks[0])).unwrap().0, quarters(1));

    // (Its place is looked at when the lines of the second piece have been read.)
    let refused = Err(Refused { at: behind(&words, behind_the_piece), why: Why::Malformed("a block where none can be") });
    let with = |change: &dyn Fn(&mut File)| {
        let mut file = good.clone();
        change(&mut file);
        below(&mut file).map(|below| below.places.len())
    };
    let end = good.end;
    // Anywhere behind the head, also before the one that has its place: so a file can be added to.
    let mut turned = good.clone();
    (turned.blocks[1].at, turned.blocks[0].at) = (102, 102 + u64::from(bytes));
    let turned_head = world(&turned.sealed()).unwrap();
    let kept = below(&mut turned).unwrap();
    let block = kept.blocks(&turned_head.layers[0]).next().unwrap();
    assert_eq!(block.range(), 102..102 + u64::from(bytes));
    assert_eq!(read(&block, turned.read(&block)).unwrap().0, quarters(1));
    assert_eq!(with(&|file| file.blocks[1].at = 101), refused, "it begins in the head");
    assert_eq!(with(&|file| file.blocks[1].at = 0), refused);
    assert_eq!(with(&|file| file.blocks[1].at += 1), refused, "it ends behind the file");
    assert_eq!(with(&|file| file.blocks[1].at = u64::MAX - 5), refused, "it ends where no number is");
    assert_eq!(with(&|file| (file.blocks[1].at, file.end) = (u64::MAX - 1000, u64::MAX)), Ok(1), "as far as there are numbers");
    assert_eq!(with(&|file| (file.blocks[1].at, file.end) = (end + 7, end + 1000)), Ok(1), "it may be farther on");
    // It has not more of anything than the head says that a block has.
    for n in 0..6 {
        for (more, expected) in [(0, Ok(1)), (1, refused)] {
            let out = with(&|file| {
                // (With a corner more it could have a word more.)
                file.layers[0].largest[3] += 1;
                file.blocks[1].numbers[2] += 1;
                let size = file.layers[0].largest[n] + more;
                if n == 0 {
                    file.blocks[1].bytes.resize(size as usize, 0)
                } else {
                    file.blocks[1].numbers[n - 1] = size
                }
                file.end += 1000;
            });
            assert_eq!(out, expected, "number {n}, {more} more than the largest");
        }
    }
    // Nor have the pieces above others more in them than all.
    for (more, expected) in [(0, Ok(1)), (1, refused)] {
        let out = with(&|file| {
            file.layers[0].largest = [u32::MAX; 6];
            file.blocks[1].numbers[4] = 2 * 2 + 7 + more;
        });
        assert_eq!(out, expected, "{more} words more than there are");
    }
    // Two blocks where only one has a place.
    let mut words = words;
    words[behind_the_piece + 1] = Symbol(KIND, 8);
    let at = behind(&words, behind_the_piece + 2);
    let two = below(&mut with_first(good.clone(), &words, good.blocks[0].numbers)).map(|below| below.places.len());
    assert_eq!(two, Err(Refused { at, why: Why::Malformed("a block where none can be") }));
}

/// What is kept of a block for those below it is as much as its place says.
#[test]
fn e2e_a_block_keeps_what_it_has_announced() {
    let (good, read, mut words) = two_blocks();
    // The last face has a line, too, but nothing is below that.
    words.pop();
    words.extend([vec![Symbol(KIND, 2)], alone(Some(9), [T / 2; 2], &[[5, 5], [9, 9]]), vec![Symbol(CHAIN, 3)]].concat());
    let keeps = |kept: u32| first_block(&mut with_first(good.clone(), &words, [6, 3, 9, 1, kept])).map(|out| out.len());
    let refused =
        |read| Err(Refused { at: behind(&words, read), why: Why::Malformed("other words above the blocks below than announced") });
    assert_eq!(keeps(2 * 2 + 7), Ok(6));
    // Less: that is noticed when it is too much. More: at the end.
    for less in [0, 1, 10] {
        assert_eq!(keeps(less), refused(read), "{less} words");
    }
    for more in [12, 15] {
        assert_eq!(keeps(more), refused(words.len()), "{more} words");
    }
    // If all lines are in pieces that are above others in the block, it has to remember all of them, and
    // how much there is of each.
    let line = [vec![Symbol(KIND, 6)], alone(Some(3), [T / 2; 2], &ACROSS), vec![Symbol(CHAIN, 3)]].concat();
    let words = [line.repeat(6), vec![Symbol(KIND, 0); 24]].concat();
    let out = first_block(&mut one_block(Kind::Lines, 2, [30, 6, 18, 0], &[], &words)).unwrap();
    assert!(out.len() == 30 && out[..6].iter().all(|piece| piece.chains == [(3, ACROSS.to_vec())]));
}

/// A block says only what the piece above it does not. With another one something else would come out,
/// so it is not read with that, wherever it comes from.
#[test]
fn e2e_a_block_belongs_to_the_piece_above_it() {
    let good = two_blocks().0;
    let below = |file: &mut File| {
        let head = world(&file.sealed()).expect("the head is right");
        let (_, out) = read_all(file, &head).pop().flatten().expect("nobody has its place");
        out
    };
    let damaged = Err(Refused { at: good.blocks[1].bytes.len(), why: Why::Damaged });
    assert_eq!(below(&mut good.clone()), Ok(quarters(1).to_vec()));

    // The first block of another file: there is another line above this one, though only by a step, or
    // of another rank, or a dash, or cut into two; or the same lines are on another face.
    let first = |face: u8, lines: &[Chain]| {
        let mut words = vec![Symbol(KIND, 0); usize::from(face)];
        words.push(Symbol(KIND, if lines.is_empty() { 8 } else { 10 }));
        let (mut last, mut rank) = ([T / 2; 2], 0);
        for (its, line) in lines {
            words.extend(alone(Some(i32::from(its - rank)), last, line));
            (last, rank) = (line[line.len() - 1], *its);
        }
        words.extend((!lines.is_empty()).then_some(Symbol(CHAIN, 3)));
        words.extend(vec![Symbol(KIND, 0); 5 - usize::from(face)]);
        let [chains, corners] = [lines.len(), lines.iter().map(|(_, line)| line.len()).sum()].map(|n| n as u32);
        with_first(good.clone(), &words, [6, chains, corners, 1, 2 * chains + corners])
    };
    let lines = face(1).chains;
    assert_eq!(below(&mut first(1, &lines)), Ok(quarters(1).to_vec()));
    let mut others =
        vec![first(0, &lines), first(2, &lines), first(5, &lines), first(1, &lines[..1]), first(1, &lines[1..]), first(1, &[])];
    for (line, corner) in [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2)] {
        for axis in 0..2 {
            let mut lines = lines.clone();
            let at = &mut lines[line].1[corner][axis];
            *at = if *at == T { T - 1 } else { *at + 1 };
            others.push(first(1, &lines));
        }
    }
    for more in [[1, 0], [0, 1], [0, 64], [64, 64]] {
        let mut lines = lines.clone();
        lines.iter_mut().zip(more).for_each(|(line, more)| line.0 += more);
        others.push(first(1, &lines));
    }
    let two = [vec![(3, ACROSS[..2].to_vec()), (3, vec![ACROSS[2], [0, 0]])], lines[1..].to_vec()].concat();
    let other_two = [vec![(3, [&ACROSS[..], &[[0, 0]]].concat())], lines[1..].to_vec()].concat();
    others.extend([first(1, &two), first(1, &other_two)]);
    // The sum has to mix well: made with 32 bits throughout it would let two of these lines through,
    // which differ in the highest bits of one corner and a little in the next.
    let line = |y: i32, x: i32| vec![(3, vec![[602, y], [800 ^ x, 1000], [900, 1900]])];
    let its = Piece { what: 2, chains: line(0, 0), ..empty(Tile::whole(1)) };
    for (y, x) in [2048, 4096].into_iter().flat_map(|y| (0..32).map(move |x| (y, x))) {
        let mut file = first(1, &line(y, x));
        file.blocks[1].number = number_of(&file.layers[0].name, Some(&its));
        assert_eq!(below(&mut file), damaged, "{y} steps higher, and then {x}");
    }
    let mut read_anyway = 0;
    for (n, mut file) in others.into_iter().enumerate() {
        assert_eq!(below(&mut file), damaged, "first block {n}");
        // Whoever makes the sum fit reads something else, or what is no tile at all.
        let head = world(&file.sealed()).unwrap();
        let (above, _) = read_all(&file, &head).pop().flatten().unwrap();
        file.blocks[1].number = number_of(&file.layers[0].name, above.as_ref());
        let out = below(&mut file);
        assert!(out != Ok(quarters(1).to_vec()) && out != damaged, "first block {n}: {out:?}");
        read_anyway += usize::from(out.is_ok());
    }
    assert!(read_anyway > 9, "only {read_anyway} would be read");

    // Another layer of the same file: that has the same first block, and so the same lines there.
    let mut file = good.clone();
    let more = LAYER as u64;
    file.layers.push(Named { name: *b"layers\0\0", ..file.layers[0].clone() });
    file.blocks.iter_mut().for_each(|block| block.at += more);
    file.end += more;
    let head = world(&file.sealed()).unwrap();
    for (layer, expected) in head.layers.iter().zip([Ok(quarters(1).to_vec()), damaged.clone()]) {
        let (_, kept) = read(&layer.first(), &file.blocks[0].bytes).unwrap();
        let block = kept.blocks(layer).next().unwrap();
        assert_eq!(read(&block, &file.blocks[1].bytes).map(|(out, _)| out), expected, "{}", layer.name());
    }

    // The block below another tile, out of the same block. There is no line in either tile, so only
    // which tile it is tells them apart.
    let none = Symbol(KIND, 0);
    let words = [none, Symbol(KIND, 8), none, Symbol(KIND, 8), none, none];
    let mut file = one_block(Kind::Lines, 2, [6, 0, 0, 2], &[0; 2 * PLACE], &words);
    for (n, face) in [1, 3].into_iter().enumerate() {
        let line = [vec![Symbol(KIND, 2)], alone(Some(0), [T / 2; 2], &[[5, 5], [n as i32, 9]]), vec![Symbol(CHAIN, 3), none, none, none]];
        let number = number_of(&file.layers[0].name, Some(&empty(Tile::whole(face))));
        let bytes = text(&even_lengths(), &line.concat()).0;
        file.blocks.push(Placed { at: file.end, bytes, numbers: [4, 1, 2, 0, 0], above: Some((0, n)), number });
        file.end += file.blocks[n + 1].bytes.len() as u64;
    }
    let read_both = |file: &mut File| {
        let head = world(&file.sealed()).unwrap();
        [1, 2].map(|i| read_all(file, &head)[i].clone().map(|(_, out)| out.map(|out| out[0].chains.len())))
    };
    assert_eq!(read_both(&mut file), [Some(Ok(1)), Some(Ok(1))]);
    let damaged = |i: usize| Some(Err(Refused { at: file.blocks[i].bytes.len(), why: Why::Damaged }));
    let mut exchanged = file.clone();
    (exchanged.blocks[1].above, exchanged.blocks[2].above) = (Some((0, 1)), Some((0, 0)));
    assert_eq!(read_both(&mut exchanged), [damaged(1), damaged(2)]);
    let mut no_tile = file.clone();
    no_tile.blocks[1].number = number_of(&file.layers[0].name, None);
    assert_eq!(read_both(&mut no_tile), [damaged(1), Some(Ok(1))]);
}

/// Who keeps the places and words of many blocks can take the wrong ones. Then nothing comes out.
#[test]
fn e2e_a_block_is_put_together_of_what_belongs_together() {
    let mut r = Random(9);
    let (mut good, mut bad, mut the_same) = (0, 0, 0);
    while bad < 20_000 {
        let layers: Vec<Written> = ["first", "second", "third"].map(|name| some_layer(&mut r, name)).into();
        if layers.iter().any(|layer| !(2..8).contains(&layer.drafts.len())) {
            continue;
        }
        let (mut file, _) = some_file(&mut r, &layers);
        let head = world(&file.sealed()).unwrap();
        // Of all blocks: which layer it is of, its place, and the words of the piece above.
        let mut all: Vec<(usize, Place, Option<Vec<Corner>>)> = Vec::new();
        all.extend(head.layers.iter().enumerate().map(|(i, layer)| (i, *layer.first().place, None)));
        let mut n = 0;
        while n < all.len() {
            let (i, place, above) = all[n].clone();
            let block = Block { layer: &head.layers[i], place: &place, above: above.as_deref() };
            let (_, below) = read(&block, file.read(&block)).unwrap();
            all.extend(below.places.iter().map(|place| (i, *place, Some(below.words[place.words()].to_vec()))));
            n += 1;
        }
        for (i, place, right) in &all {
            for (j, layer) in head.layers.iter().enumerate() {
                for (_, _, above) in &all {
                    let block = Block { layer, place, above: above.as_deref() };
                    let bytes = file.read(&block);
                    let out = read(&block, bytes);
                    if *i == j && above == right {
                        assert!(out.is_ok());
                        good += 1;
                        the_same += usize::from(above.as_ref().is_some_and(|words| words.is_empty()));
                    } else {
                        assert_eq!(out.err(), Some(Refused { at: bytes.len(), why: Why::Damaged }), "{i} {j} {above:?} {right:?}");
                        bad += 1;
                    }
                }
            }
        }
    }
    println!("{good} good, {the_same} of them below pieces with nothing in them, and {bad} bad ones");
}

#[test]
fn e2e_every_broken_rule_of_the_head_is_named() {
    let good = two_blocks().0;
    let refused = |change: &dyn Fn(&mut File)| {
        let mut file = good.clone();
        change(&mut file);
        world(&file.sealed())
    };
    let bad = |at, why| Err(Refused { at, why: Why::Malformed(why) });
    let head = good.clone().sealed();
    assert_eq!((head.len(), HEAD + LAYER), (102, 102));
    let read_head = world(&head).unwrap();
    assert_eq!((read_head.bytes, read_head.layers.len()), (good.end, 1));
    assert_eq!(read_head.layer("layer"), Some(&read_head.layers[0]));
    assert_eq!((read_head.layer("laye"), read_head.layer("layers"), read_head.layer("")), (None, None, None));
    // What stands behind the head does not matter, if it is more than a head may have or less.
    for more in [1, 4096 - 102, 5000] {
        assert_eq!(world(&[head.clone(), vec![7; more]].concat()), Ok(read_head.clone()));
    }
    for end in 0..head.len() {
        assert_eq!(world(&head[..end]), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
    let mut other = head.clone();
    other[3] = b'M';
    assert_eq!(world(&other), bad(0, "something else than a world"));
    for (byte, value) in [(5, b'S'), (6, 1)] {
        let mut other = head.clone();
        other[byte] = value;
        assert_eq!(world(&other), bad(0, "something else than a world"));
    }
    for version in [0, 2, 255] {
        let mut other = head.clone();
        other[7] = version;
        assert_eq!(world(&other), Err(Refused { at: 7, why: Why::Unsupported("another version than 1") }));
    }
    // Each bit counts, of the sum as well.
    for bit in 8 * 8..8 * head.len() {
        let mut other = head.clone();
        other[bit / 8] ^= 1 << (bit % 8);
        let why = world(&other).expect_err("a wrong bit").why;
        // (There may be more layers than fit, or than there are bytes.)
        let layers = [Why::Truncated, Why::Malformed("more layers than there is room for")];
        assert!(why == Why::Damaged || bit / 8 == 26 && layers.contains(&why), "bit {bit}: {why:?}");
    }

    let no_name = "a name that is not one";
    for name in [b"\0\0\0\0\0\0\0\0", b"Layer\0\0\0", b"lay r\0\0\0", b"layer1\0\0", b"la\0er\0\0\0", b"layer\0\0z", b"\0layer\0\0"] {
        assert_eq!(refused(&|file| file.layers[0].name = *name), bad(27, no_name), "{name:?}");
    }
    assert_eq!(refused(&|file| file.layers[0].name = *b"abcdwxyz").unwrap().layers[0].name(), "abcdwxyz");
    for levels in [0, MAX_LEVELS + 1, 255] {
        assert_eq!(refused(&|file| file.layers[0].levels = levels), bad(37, "no such number of levels"));
    }
    let named = |names: &[&[u8; 8]]| {
        refused(&|file| {
            let layer = &file.layers[0];
            file.layers = names.iter().map(|name| Named { name: **name, ..layer.clone() }).collect();
            // (The blocks have to stand behind the head.)
            file.blocks[0].at = 4096;
            file.end = 9000;
        })
    };
    let order = "layers that are not in the order of their names";
    assert_eq!(named(&[b"land\0\0\0\0", b"landmark", b"m\0\0\0\0\0\0\0"]).unwrap().layers.len(), 3);
    assert_eq!(named(&[b"land\0\0\0\0", b"lake\0\0\0\0"]), bad(27 + LAYER, order));
    assert_eq!(named(&[b"ice\0\0\0\0\0", b"land\0\0\0\0", b"land\0\0\0\0"]), bad(27 + 2 * LAYER, order));
    assert_eq!(named(&[b"landmark", b"land\0\0\0\0"]), bad(27 + LAYER, order));
    // 57 layers fit into the head, and not one more.
    let names: Vec<[u8; 8]> = (0..58).map(|i| [b'a' + i / 26, b'a' + i % 26, 0, 0, 0, 0, 0, 0]).collect();
    let names: Vec<&[u8; 8]> = names.iter().collect();
    assert_eq!(named(&names[..57]).unwrap().layers.len(), 57);
    assert_eq!(named(&names), bad(26, "more layers than there is room for"));
    assert_eq!(named(&[]).unwrap().layers, []);

    let no_block = bad(27 + 11 + 24, "a block where none can be");
    let first = good.blocks[0].bytes.len() as u64;
    assert_eq!(refused(&|file| file.blocks[0].at = 101), no_block, "it begins in the head");
    assert_eq!(refused(&|file| file.end = 102 + first - 1), no_block, "it ends behind the file");
    assert!(refused(&|file| file.end = 102 + first).is_ok(), "it ends with the file");
    assert_eq!(refused(&|file| file.blocks[0].at = u64::MAX), no_block, "it ends where no number is");
    assert_eq!(refused(&|file| file.layers[0].largest[0] = first as u32 - 1), no_block);
    for n in 1..6 {
        assert_eq!(refused(&|file| file.blocks[0].numbers[n - 1] = file.layers[0].largest[n] + 1), no_block, "number {n}");
    }
}

/// There is room in the head to say that a file is about one tile. Nothing here can read such a file, and
/// none is taken for one of the whole Earth: not if a single of these bytes is another one, whichever that
/// is, nor with any tile in them.
#[test]
fn e2e_only_a_file_about_the_whole_earth_is_read() {
    let good = two_blocks().0;
    let with = |about: [u8; 10]| world(&File { about, ..good.clone() }.sealed());
    assert_eq!(with([0; 10]).unwrap().layers.len(), 1);
    let refused = Err(Refused { at: 8, why: Why::Unsupported("a part of the Earth, and not all of it") });
    for (byte, value) in (0..10).flat_map(|byte| (1..=255).map(move |value| (byte, value))) {
        let mut about = [0; 10];
        about[byte] = value;
        assert_eq!(with(about), refused, "{value} in byte {byte}");
    }
    let mut r = Random(10);
    for level in 0..MAX_LEVELS {
        for face in 0..6 {
            let mut about = [level + 1, face, 0, 0, 0, 0, 0, 0, 0, 0];
            about[2..6].copy_from_slice(&(r.below(1 << level) as u32).to_le_bytes());
            about[6..].copy_from_slice(&(r.below(1 << level) as u32).to_le_bytes());
            assert_eq!(with(about), refused, "{about:?}");
        }
    }
}

/// Whoever knows only areas and lines can read these, whatever else is in the file: more levels than
/// they may have, or none, and numbers that mean something else.
#[test]
fn e2e_a_layer_of_another_kind_keeps_nobody_from_the_others() {
    let mut words = [Symbol(KIND, 0); 6];
    words[1] = Symbol(KIND, 8);
    let mut file = with_first(two_blocks().0, &words, [6, 0, 0, 1, 0]);
    let bytes = file.blocks.iter().map(|block| block.bytes.len() as u32).max().unwrap();
    file.blocks.push(Placed { at: file.end, bytes: b"else".to_vec(), numbers: [0, 0, 0, 0, u32::MAX], above: None, number: 0 });
    file.end += 4;
    let known = (2, [bytes, 6, 2, 7, 1, 0], 0);
    let other = |levels| (levels, [u32::MAX; 6], 2);
    let kinds = [
        (1, 1, known),
        (2, 1, known),
        (1, 2, other(MAX_LEVELS + 1)),
        (2, 0, other(0)),
        (2, 2, other(2)),
        (0, 1, other(0)),
        (3, 1, other(0)),
        (3, 1, other(MAX_LEVELS + 1)),
        (255, 255, other(255)),
    ];
    let layer = |((kind, version, (levels, largest, first)), name): ((u8, u8, _), u8)| {
        let name = [name, 0, 0, 0, 0, 0, 0, 0];
        Named { name, kind, version, levels, largest, first }
    };
    file.layers = kinds.into_iter().zip(b'a'..).map(layer).collect();
    let more = (kinds.len() - 1) * LAYER;
    file.blocks.iter_mut().for_each(|block| block.at += more as u64);
    file.end += more as u64;
    let read_head = world(&file.sealed()).unwrap();
    let expected = kinds.map(|(kind, version, (levels, ..))| (kind, version, levels, kind < 3 && kind > 0 && version == 1));
    let said: Vec<_> = read_head.layers.iter().map(|layer| (layer.kind, layer.version, layer.levels, layer.is_known())).collect();
    assert_eq!(said, expected);
    // Nor does anybody have to make room for them, whatever they say about their blocks.
    let mut room = Room::of(&read_head.layers, 1000).unwrap();
    for (i, layer) in read_head.layers.iter().enumerate() {
        let bytes = file.read(&layer.first());
        let out = layer.first().read(bytes, &mut room).map(|(content, _)| match content {
            Content::Areas(areas) => (1, areas.pieces().len()),
            Content::Lines(lines) => (2, lines.pieces().len()),
        });
        let unsupported = Refused { at: bytes.len(), why: Why::Unsupported("a layer of another kind or version") };
        // (Of what these bytes say nothing is wrong with areas, or with lines.)
        assert_eq!(out, [Ok((1, 6)), Ok((2, 6))].get(i).copied().unwrap_or(Err(unsupported)));
    }
    // But where its first block is has to be so, and that no block is larger than the largest: whoever
    // copies layers that it does not know goes by that.
    let refused = Some(Refused { at: 27 + 2 * LAYER + 35, why: Why::Malformed("a block where none can be") });
    let with = |change: &dyn Fn(&mut File)| {
        let mut file = file.clone();
        change(&mut file);
        world(&file.sealed()).err()
    };
    assert_eq!(with(&|_| {}), None);
    assert_eq!(with(&|file| file.blocks[2].at = 102 + more as u64 - 1), refused);
    assert_eq!(with(&|file| file.blocks[2].at += 1), refused);
    assert_eq!(with(&|file| file.layers[2].largest[5] -= 1), refused);
}

// ------------------------------------------------------------------ damage, memory and time --

/// Makes the sums of a file fit, and reads all of it.
fn sealed_and_read(file: &mut File) -> Vec<Option<Out>> {
    let head = world(&file.sealed()).expect("the head is right");
    read_all(file, &head)
}

/// One layer in a few blocks, of which the first has lines or outlines above others.
fn small_file(r: &mut Random, kind: Kind) -> File {
    loop {
        let pieces = some_pieces(r, kind, 4);
        let layer = Written { name: "small".to_string(), kind, levels: 4, drafts: drafts(r, kind, &pieces), pieces };
        let (file, _) = some_file(r, &[layer]);
        let bytes: usize = file.blocks.iter().map(|block| block.bytes.len()).sum();
        if (3..7).contains(&file.blocks.len()) && (800..2500).contains(&bytes) && file.blocks[0].numbers[4] > 0 {
            return file;
        }
    }
}

/// A wrong bit is noticed. If somebody makes the sums fit again, what is let in is something else,
/// and nothing that these types do not allow. A block below is let in if, and only if, the piece
/// above it is still the same.
#[test]
fn e2e_a_damaged_block_is_refused() {
    let mut r = Random(8);
    for kind in [Kind::Areas, Kind::Lines] {
        let mut good = small_file(&mut r, kind);
        let outs = sealed_and_read(&mut good);
        assert!(outs.iter().all(|out| matches!(out, Some((_, Ok(_))))));
        let layer = world(&good.sealed()).unwrap().layers[0];
        let mut file = good.clone();
        let (mut others, mut cut_off) = (0, 0);
        for i in 0..good.blocks.len() {
            for bit in 0..8 * good.blocks[i].bytes.len() {
                file.blocks[i].bytes[bit / 8] ^= 1 << (bit % 8);
                if i == 0 {
                    let damaged = Err(Refused { at: file.blocks[0].bytes.len(), why: Why::Damaged });
                    assert_eq!(read(&layer.first(), &file.blocks[0].bytes).map(|_| ()), damaged);
                }
                let now = sealed_and_read(&mut file);
                // (The places of blocks are put right with the sums.)
                let in_places = bit / 8 < PLACE * good.blocks[i].below();
                assert_eq!(now == outs, in_places, "block {i}, bit {bit}");
                let read_anyway = matches!(now[i], Some((_, Ok(_))));
                others += usize::from(!in_places && read_anyway);
                for (n, _) in
                    good.blocks.iter().enumerate().filter(|(_, block)| read_anyway && block.above.is_some_and(|(above, _)| above == i))
                {
                    let says = |outs: &[Option<Out>]| outs[n].clone().and_then(|(above, _)| above).map(|above| (above.tile, above.chains));
                    let damaged = Err(Refused { at: good.blocks[n].bytes.len(), why: Why::Damaged });
                    let (_, out) = now[n].clone().expect("the one above it is read");
                    if says(&now) == says(&outs) {
                        assert!(out.is_ok(), "block {n} below {i}, bit {bit}");
                    } else {
                        assert_eq!(out, damaged, "block {n} below {i}, bit {bit}");
                        cut_off += 1;
                    }
                }
                file.blocks[i].bytes.copy_from_slice(&good.blocks[i].bytes);
            }
        }
        println!("one bit moves a corner: {others}, and one above a block: {cut_off}");
        assert!(others > 100 && cut_off > 30, "one bit moves a corner: {others}, and one above a block: {cut_off}");
        // Anything anywhere, but for the sums and the places.
        for _ in 0..5000 {
            let mut file = good.clone();
            for _ in 0..1 + r.below(4) {
                let i = r.below(file.blocks.len() as u64) as usize;
                let at = r.below(file.blocks[i].bytes.len() as u64) as usize;
                file.blocks[i].bytes[at] = r.next() as u8;
            }
            sealed_and_read(&mut file);
        }
    }
}

/// Bits by chance, and codes for them that fit together: whatever they say, it is refused, unless it
/// is what the types allow. So it is below a piece that says something about them.
#[test]
fn e2e_whatever_the_bits_say_nothing_breaks() {
    let mut r = Random(9);
    let below = [Kind::Areas, Kind::Lines].map(|kind| {
        let mut file = small_file(&mut r, kind);
        file.layers[0].largest = [u32::MAX; 6];
        // The block with the most above it.
        let corners = |out: Option<Out>| out?.0.map(|above| above.chains.iter().map(|(_, corners)| corners.len()).sum::<usize>());
        let most = sealed_and_read(&mut file).into_iter().map(corners).enumerate().max_by_key(|(_, corners)| *corners);
        (file, most.expect("there are blocks").0)
    });
    let mut reasons: [Vec<Why>; 2] = [Vec::new(), Vec::new()];
    let mut right = [0; 2];
    for n in 0..40_000 {
        let kind = n % 2;
        let mut bytes: Vec<u8> = some_lengths(&mut r, &[]).chunks(2).map(|two| two[0] | two[1] << 4).collect();
        let most = 1 << r.below(12);
        bytes.extend((0..r.below(most)).map(|_| r.next() as u8));
        bytes.extend([0; 8]);
        let places = r.below(3) as u32;
        bytes.splice(..0, vec![0; PLACE * places as usize]);
        let numbers = [6 + r.below(100) as u32, r.below(100) as u32, r.below(1000) as u32, places];
        let guided = n / 2 % 2;
        let out = if guided == 0 {
            let mut file = one_block([Kind::Areas, Kind::Lines][kind], 1 + r.below(6) as u8, numbers, &[], &[]);
            file.end = (HEAD + LAYER + bytes.len()) as u64;
            file.blocks[0].bytes = bytes;
            first_block(&mut file).map(|_| ())
        } else {
            let (file, i) = &below[kind];
            let mut file = file.clone();
            file.end = file.end.max(file.blocks[*i].at + bytes.len() as u64);
            file.blocks[*i].bytes = bytes;
            file.blocks[*i].numbers[..4].copy_from_slice(&numbers);
            file.blocks[*i].numbers[4] = 0;
            sealed_and_read(&mut file)[*i].clone().expect("nobody has its place").1.map(|_| ())
        };
        match out {
            Ok(_) => right[guided] += 1,
            Err(refused) if !reasons[guided].contains(&refused.why) => reasons[guided].push(refused.why),
            Err(_) => {}
        }
    }
    for (right, reasons) in right.iter().zip(reasons) {
        assert!(reasons.len() > 9, "{right} are right, and the others are refused for these reasons: {reasons:?}");
    }
}

/// Memory is taken once, to the byte, if the caller allows it. After that no block takes any, whatever
/// is in it, and what the next one needs is used again.
#[test]
fn e2e_memory_for_a_block_is_bounded_by_the_caller() {
    let mut r = Random(10);
    let measure = |layers: &[Layer], limit: u64| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        let room = Room::of(layers, limit as usize);
        (all.allocs(), held.peak() as u64, room)
    };
    for kind in [Kind::Areas, Kind::Lines] {
        let mut file = small_file(&mut r, kind);
        let head = world(&file.sealed()).unwrap();
        let layer = head.layers[0];
        let size = Room::memory(&head.layers);
        let (times, peak, room) = measure(&head.layers, size - 1);
        assert_eq!((times, peak, room.err()), (0, 0, Some(Refused { at: 0, why: Why::TooLarge })));
        let (times, peak, room) = measure(&head.layers, size);
        // Three lists come out, one is for what is above others, and two are for the blocks below. With
        // areas one more is to check borders with.
        assert_eq!((times, peak), (if kind == Kind::Lines { 6 } else { 7 }, size));
        let mut room = room.unwrap();

        // All blocks, as they are, too short, and with another bit wrong each time. (The one above
        // each has to be there as well.)
        let (_, first) = read(&layer.first(), &file.blocks[0].bytes).unwrap();
        let mut kept = vec![first];
        let mut n = 0;
        while n < kept.len() {
            let below: Vec<Below> = kept[n].blocks(&layer).map(|block| read(&block, file.read(&block)).unwrap().1).collect();
            kept.extend(below);
            n += 1;
        }
        assert_eq!(kept.len(), file.blocks.len());
        let mut blocks = vec![layer.first()];
        blocks.extend(kept.iter().flat_map(|below| below.blocks(&layer)));
        let mut wrong: Vec<Vec<u8>> = blocks.iter().map(|block| file.read(block).to_vec()).collect();
        wrong.iter_mut().for_each(|bytes| {
            let bit = r.below(8 * bytes.len() as u64) as usize;
            bytes[bit / 8] ^= 1 << (bit % 8);
        });
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        for _ in 0..3 {
            for (block, wrong) in blocks.iter().zip(&wrong) {
                let bytes = file.read(block);
                let (_, below) = block.read(bytes, &mut room).unwrap();
                assert_eq!(size_of_val(&below.places[..]) as u64 + size_of_val(&below.words[..]) as u64, block.extent().kept());
                assert_eq!(block.read(&bytes[1..], &mut room).unwrap_err().why, Why::Truncated);
                assert_eq!(block.read(wrong, &mut room).unwrap_err().why, Why::Damaged);
            }
        }
        assert_eq!((all.allocs(), held.peak()), (0, 0));
        // What comes out does not depend on what was there before.
        for block in &blocks {
            assert_eq!(read_in(&mut room, block, file.read(block)), read(block, file.read(block)));
        }

        // Where one has more of anything than there is room for, it stays outside.
        let bytes = file.read(&layer.first());
        for n in 0..6 {
            let mut numbers = layer.first().extent().numbers();
            assert!(numbers[n] > 0, "number {n}");
            numbers[n] -= 1;
            let mut smaller = layer;
            smaller.largest = Extent::new(numbers);
            let mut room = Room::of(&[smaller], 1 << 20).unwrap();
            assert_eq!(layer.first().read(bytes, &mut room), Err(Refused { at: bytes.len(), why: Why::TooLarge }), "number {n}");
        }
    }
    // Two kinds have what comes out twice, and the rest once.
    let layers = [Kind::Areas, Kind::Lines].map(|kind| world(&small_file(&mut r, kind).sealed()).unwrap().layers[0]);
    let size = Room::memory(&layers);
    let one: Vec<u64> = layers.iter().map(|layer| Room::memory(&[*layer])).collect();
    assert!(size < one[0] + one[1] && size > one[0].max(one[1]), "{size} for both, {one:?} for one");
    let (times, peak, room) = measure(&layers, size);
    assert_eq!((times, peak, room.is_ok()), (10, size, true));
    assert_eq!(measure(&[], 0).0, 0);

    // Nothing because a number asks for it, whoever has it: the head ...
    for n in 0..6 {
        let mut file = one_block(Kind::Lines, 1, [6, 0, 0, 0], &[], &[Symbol(KIND, 0); 6]);
        file.layers[0].largest = [1000; 6];
        file.layers[0].largest[n] = u32::MAX;
        let (times, peak, room) = measure(&world(&file.sealed()).unwrap().layers, 1 << 30);
        // (How many bytes it has in the file does not matter.)
        assert_eq!((times, peak, room.is_ok()), if n == 0 { (6, peak, true) } else { (0, 0, false) }, "number {n}");
    }
    // ... or a block. (No block is said to have more words than it has.)
    for n in 0..4 {
        let mut file = one_block(Kind::Lines, 1, [6, 0, 0, 0], &[], &[Symbol(KIND, 0); 6]);
        let bits = 8 * file.blocks[0].bytes.len();
        // Each has to have a bit at least, and a block as many as its place.
        file.blocks[0].numbers[n] = if n == 3 { bits / (8 * PLACE) + 1 } else { bits + 1 } as u32;
        let layer = world(&file.sealed()).unwrap().layers[0];
        let refused = read(&layer.first(), &file.blocks[0].bytes);
        assert_eq!(refused, Err(Refused { at: bits / 8, why: Why::Truncated }), "number {n}");
    }
}

/// Memory for areas is none for lines: how much one kind has says nothing about the other.
#[test]
fn e2e_a_room_is_for_what_it_was_made_for() {
    let mut r = Random(11);
    let mut files = [Kind::Areas, Kind::Lines].map(|kind| small_file(&mut r, kind));
    let layers = files.each_mut().map(|file| world(&file.sealed()).unwrap().layers[0]);
    let bytes = [0, 1].map(|i| files[i].read(&layers[i].first()));
    for (own, other) in [(0, 1), (1, 0)] {
        // Of its own kind it would take blocks as large as the others are.
        let mut layer = layers[own];
        layer.largest = Extent::new(layer.largest.numbers().map(|n| n.max(3000)));
        let mut room = Room::of(&[layer], 1 << 20).unwrap();
        let all = AllocScope::begin();
        assert!(layers[own].first().read(bytes[own], &mut room).is_ok());
        let refused = Refused { at: bytes[other].len(), why: Why::TooLarge };
        assert_eq!(layers[other].first().read(bytes[other], &mut room), Err(refused), "layer {other} in a room for {own}");
        assert_eq!(all.allocs(), 0);
    }
}

/// One outline more than announced is refused before anything of it is kept: there is no room for that,
/// and nobody has allowed more.
#[test]
fn e2e_an_outline_too_many_takes_no_memory() {
    for announced in [1, 100, 5000] {
        let mut words = vec![Symbol(KIND, 2)];
        let mut last = [T / 2; 2];
        // From border to border, and back above it: what is between two of them is inside.
        for n in 0..=announced {
            let y = n * 4096 / 5001;
            let chain = if n % 2 == 0 { [[0, y], [T, y]] } else { [[T, y], [0, y]] };
            words.extend(alone(None, last, &chain));
            last = chain[1];
        }
        words.push(Symbol(CHAIN, 3));
        words.extend([Symbol(KIND, 0); 5]);
        let mut file = one_block(Kind::Areas, 1, [6, announced as u32, 2 * announced as u32 + 9, 0], &[], &words);
        let layer = world(&file.sealed()).unwrap().layers[0];
        let mut room = room_for(&layer.first());
        let all = AllocScope::begin();
        let refused = layer.first().read(&file.blocks[0].bytes, &mut room).err();
        assert_eq!((all.allocs(), refused.map(|refused| refused.why)), (0, Some(Why::Malformed("more chains than announced"))));
    }
}

/// The ends of outlines are put in order to check a border. For that there is no more room than for two
/// at each of its places, however many outlines there are.
#[test]
fn e2e_more_outlines_than_places_on_a_border_need_no_room_for_all_ends() {
    let mut layer = world(&two_blocks().0.sealed()).unwrap().layers[0];
    layer.kind = Layer::AREAS;
    let mut memory = |chains: u32| {
        layer.largest = Extent { bytes: 0, pieces: 6, chains, corners: 0, below: 0, words: 0 };
        let size = Room::memory(&[layer]);
        let held = HeldScope::begin();
        let room = Room::of(&[layer], size as usize);
        assert_eq!((held.peak() as u64, room.is_ok()), (size, true), "{chains} outlines");
        size
    };
    // Where each ends, with how many corners, and of which rank: 4 bytes each. And 8 for each of two
    // ends, of which 4 * 4096 outlines have as many as there is room for.
    let most = 4 * u32::from(STEPS);
    assert_eq!(memory(1000) - memory(0), 1000 * (3 * 4 + 2 * 8));
    assert_eq!(memory(most) - memory(0), u64::from(most) * (3 * 4 + 2 * 8));
    for more in [1, 1000, 1 << 20] {
        assert_eq!(memory(most + more) - memory(most), u64::from(more) * 3 * 4, "{more} more");
    }
}

/// How long it takes is bounded by how much there is. The pieces look for those above them, and
/// these for the ways that go through them: neither may begin again and again.
#[test]
fn e2e_much_more_takes_much_longer_but_not_very_much() {
    let time = |file: &mut File| {
        let layer = world(&file.sealed()).unwrap().layers[0];
        let (bytes, mut room) = (&file.blocks[0].bytes, room_for(&layer.first()));
        let mut once = || {
            let start = std::time::Instant::now();
            assert!(layer.first().read(bytes, &mut room).is_ok());
            start.elapsed()
        };
        (0..7).map(|_| once()).min().unwrap()
    };
    // Nothing but quarters. (One that looks from the beginning takes 256 times as long for 16 times
    // as many.)
    let deep = |levels: u32| {
        let pieces: usize = (0..levels).map(|level| 6 << (2 * level)).sum();
        let last = 6 << (2 * (levels - 1));
        let words = [vec![Symbol(KIND, 4); pieces - last], vec![Symbol(KIND, 0); last]].concat();
        time(&mut one_block(Kind::Lines, levels as u8, [pieces as u32, 0, 0, 0], &[], &words))
    };
    let (few, many) = (deep(5), deep(7));
    assert!(many < few * 16 * 4, "16 times as many pieces: {few:?}, {many:?}");
    // A line that goes from one quarter to another all the time, so that each has as many ways, and
    // none is followed.
    let zigzag = |corners: usize| {
        let line: Vec<P> = (0..corners).map(|i| [1000 + 2000 * (i as i32 % 2), 1000 + i as i32 / 2 % 2]).collect();
        let quarter = [
            &[Symbol(KIND, 2)][..],
            &vec![Symbol(CHAIN, 1); corners / 2],
            &alone(Some(0), [T / 2; 2], &[[0, 0], [9, 9]]),
            &[Symbol(CHAIN, 3)],
        ];
        let face = [&[Symbol(KIND, 6)][..], &alone(Some(0), [T / 2; 2], &line), &[Symbol(CHAIN, 3)], &[Symbol(KIND, 0); 5]];
        let words = [face.concat(), quarter.concat(), quarter.concat(), vec![Symbol(KIND, 0); 2]].concat();
        time(&mut one_block(Kind::Lines, 2, [10, 3, corners as u32 + 4, 0], &[], &words))
    };
    let (few, many) = (zigzag(1 << 11), zigzag(1 << 15));
    assert!(many < few * 16 * 4, "16 times as many corners: {few:?}, {many:?}");
}
