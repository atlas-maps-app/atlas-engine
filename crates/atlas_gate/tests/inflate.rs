//! The decompressor before three judges: the original zlib, for what it wrote
//! and for what it says about the same with one bit wrong (`data/zlib.txt`);
//! streams of every shape the format has, written here bit by bit, most of which
//! no compressor would write; and the rules of RFC 1951, broken one at a time.
#![forbid(unsafe_code)]

use atlas_gate::{Inflated, Refused, Why, inflate, zlib};
use atlas_measure::{AllocScope, CountingAlloc};
use std::collections::BTreeSet;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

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
    fn of(&mut self, all: &BTreeSet<usize>) -> usize {
        *all.iter().nth(self.below(all.len())).unwrap()
    }
}

// ----------------------------------------------------------- the original --

/// One line of `data/zlib.txt`; `data/ask_zlib.py` says what is in it.
struct Case {
    wrapped: bool,
    name: &'static str,
    stream: Vec<u8>,
    size: usize,
    sum: u64,
    /// With one bit wrong: how many are accepted, and the sum of all verdicts.
    damaged: Option<(usize, u64)>,
}

fn cases() -> Vec<Case> {
    let hex = |text: &str| u64::from_str_radix(text, 16).unwrap();
    let case = |line: &'static str| {
        let [wrapping, name, stream, size, sum, accepted, verdicts] = line.split(' ').collect::<Vec<_>>()[..] else { panic!("{line}") };
        Case {
            wrapped: wrapping == "zlib",
            name,
            stream: (0..stream.len()).step_by(2).map(|i| hex(&stream[i..i + 2]) as u8).collect(),
            size: size.parse().unwrap(),
            sum: hex(sum),
            damaged: (accepted != "-").then(|| (accepted.parse().unwrap(), hex(verdicts))),
        }
    };
    include_str!("data/zlib.txt").lines().filter(|l| !l.starts_with('#')).map(case).collect()
}

/// `(bytes read, bytes written)`.
fn decompress(case: &Case, stream: &[u8], out: &mut [u8]) -> Result<(usize, usize), Refused> {
    if case.wrapped { zlib(stream, out).map(|written| (stream.len(), written)) } else { inflate(stream, out).map(|d| (d.read, d.written)) }
}

#[test]
fn e2e_what_the_original_wrote_comes_back() {
    let cases = cases();
    assert_eq!((cases.len(), cases.iter().filter(|c| c.wrapped).count()), (20, 5));
    for case in &cases {
        // The room is as large as what comes out, and no larger.
        let mut out = vec![0; case.size];
        assert_eq!(decompress(case, &case.stream, &mut out), Ok((case.stream.len(), case.size)), "{}", case.name);
        assert_eq!(fnv(&out), case.sum, "{}", case.name);
        if let Some(less) = case.size.checked_sub(1) {
            let refused = decompress(case, &case.stream, &mut out[..less]).unwrap_err();
            assert_eq!(refused.why, Why::TooLarge, "{}", case.name);
        }
    }
}

/// Whatever single bit is wrong, the original and this one say the same: both
/// refuse, or both read the same bytes and write the same.
#[test]
fn e2e_the_original_and_this_one_agree_about_damage() {
    // More than anything here can become.
    let mut out = vec![0; 1 << 20];
    let mut streams = 0;
    for case in cases() {
        let Some(theirs) = case.damaged else { continue };
        let (mut accepted, mut said) = (0, Vec::new());
        let mut stream = case.stream.clone();
        for bit in 0..8 * stream.len() {
            stream[bit / 8] ^= 1 << (bit % 8);
            let verdict = match decompress(&case, &stream, &mut out) {
                Ok((read, written)) => fnv(&out[..written]).wrapping_add(read as u64),
                Err(refused) => {
                    assert!(refused.at <= stream.len() && refused.why != Why::TooLarge, "{}, bit {bit}: {refused}", case.name);
                    0
                }
            };
            stream[bit / 8] ^= 1 << (bit % 8);
            accepted += usize::from(verdict != 0);
            said.extend(verdict.to_le_bytes());
        }
        assert_eq!((accepted, fnv(&said)), theirs, "{}", case.name);
        streams += 8 * stream.len();
    }
    assert!(streams > 20_000, "only {streams} damaged streams");
}

/// A stream that ends too early is never taken for a complete one.
#[test]
fn e2e_a_stream_that_was_cut_off_is_refused() {
    for case in cases() {
        let mut out = vec![0; case.size];
        for end in (0..case.stream.len()).step_by(1 + case.stream.len() / 500) {
            let refused = decompress(&case, &case.stream[..end], &mut out);
            assert_eq!(refused, Err(Refused { at: end, why: Why::Truncated }), "{}, {end} bytes of it", case.name);
        }
    }
}

// -------------------------------------------------------- written by hand --

/// Writes a stream bit by bit, right or wrong.
#[derive(Clone, Default)]
struct Writer {
    bytes: Vec<u8>,
    bits: usize,
}

impl Writer {
    fn bit(&mut self, bit: usize) {
        if self.bits % 8 == 0 {
            self.bytes.push(0);
        }
        *self.bytes.last_mut().unwrap() |= (bit as u8) << (self.bits % 8);
        self.bits += 1;
    }
    /// A number of `n` bits, the lowest first.
    fn number(&mut self, value: usize, n: usize) {
        (0..n).for_each(|i| self.bit(value >> i & 1));
    }
    /// A code, the highest bit first.
    fn code(&mut self, (code, n): (usize, usize)) {
        assert_ne!(n, 0, "a symbol without a code");
        (0..n).rev().for_each(|i| self.bit(code >> i & 1));
    }
    fn block(&mut self, last: bool, kind: usize) {
        self.number(usize::from(last), 1);
        self.number(kind, 2);
    }
    fn stored(&mut self, last: bool, bytes: &[u8]) {
        self.block(last, 0);
        self.bits = 8 * self.bytes.len();
        self.bytes.extend((bytes.len() as u16).to_le_bytes());
        self.bytes.extend((!(bytes.len() as u16)).to_le_bytes());
        self.bytes.extend(bytes);
        self.bits = 8 * self.bytes.len();
    }

    /// The head of a block with codes of its own, for codes of these lengths,
    /// whether or not they make sense. `runs` decides at each place whether
    /// lengths that repeat are written as a repetition, and of how many.
    fn codes(&mut self, last: bool, symbols: &[u8], distances: &[u8], mut runs: impl FnMut(usize, usize) -> usize) {
        self.head(last, symbols.len(), distances.len(), &OF_LENGTHS);
        let code = codes(&OF_LENGTHS);
        let all = [symbols, distances].concat();
        let mut at = 0;
        while at < all.len() {
            let same = all[at..].iter().take_while(|l| **l == all[at]).count();
            let before = at > 0 && all[at - 1] == all[at];
            let (symbol, n) = match runs(18, if all[at] == 0 { same.min(138) } else { 0 }) {
                n if n >= 11 => (18, n),
                n if n >= 3 => (17, n.min(10)),
                _ => match runs(16, if before { same.min(6) } else { 0 }) {
                    n if n >= 3 => (16, n),
                    _ => (usize::from(all[at]), 1),
                },
            };
            self.code(code[symbol]);
            match symbol {
                16 => self.number(n - 3, 2),
                17 => self.number(n - 3, 3),
                18 => self.number(n - 11, 7),
                _ => {}
            }
            at += n;
        }
    }

    /// How many codes there are, and the codes their lengths are written in.
    fn head(&mut self, last: bool, symbols: usize, distances: usize, of_lengths: &[u8; 19]) {
        self.block(last, 2);
        self.number(symbols - 257, 5);
        self.number(distances - 1, 5);
        self.number(15, 4);
        for symbol in [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15] {
            self.number(usize::from(of_lengths[symbol]), 3);
        }
    }

    fn items(&mut self, items: &[Item], symbols: &[u8], distances: &[u8]) {
        let (symbols, distances) = (codes(symbols), codes(distances));
        for item in items {
            match *item {
                Item::Byte(b) => self.code(symbols[usize::from(b)]),
                Item::Repeat { length, distance } => {
                    self.code(symbols[length.0]);
                    self.number(length.1, length_of(length.0).1);
                    self.code(distances[distance.0]);
                    self.number(distance.1, distance_of(distance.0).1);
                }
            }
        }
        self.code(symbols[256]);
    }
}

/// Lengths of codes for all 19 lengths of codes.
const OF_LENGTHS: [u8; 19] = [4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 5, 5];

/// The codes that belong to these lengths, as `(code, bits)`: the shorter one
/// comes first, then the lower symbol; each is the last one plus one, with
/// zeros appended if it is longer.
fn codes(lengths: &[u8]) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (0..lengths.len()).filter(|s| lengths[*s] != 0).collect();
    order.sort_by_key(|s| (lengths[*s], *s));
    let mut out = vec![(0, 0); lengths.len()];
    let (mut code, mut bits) = (0, 0);
    for symbol in order {
        let n = usize::from(lengths[symbol]);
        code <<= n - bits;
        bits = n;
        out[symbol] = (code, n);
        code += 1;
    }
    out
}

/// `(shortest, bits that add to it)`, worked out from how the symbols follow
/// each other: every one begins where the last one ends.
fn length_of(symbol: usize) -> (usize, usize) {
    if symbol == 285 {
        return (258, 0);
    }
    let bits = |s: usize| (s - 257).max(4) / 4 - 1;
    ((257..symbol).map(|s| 1 << bits(s)).sum::<usize>() + 3, bits(symbol))
}

fn distance_of(symbol: usize) -> (usize, usize) {
    let bits = |s: usize| s.max(2) / 2 - 1;
    ((0..symbol).map(|s| 1 << bits(s)).sum::<usize>() + 1, bits(symbol))
}

#[derive(Clone, Copy)]
enum Item {
    Byte(u8),
    /// Of each: the symbol, and what its additional bits say.
    Repeat {
        length: (usize, usize),
        distance: (usize, usize),
    },
}

/// What the items stand for, in the plainest way.
fn unfold(items: &[Item], out: &mut Vec<u8>) {
    for item in items {
        match *item {
            Item::Byte(b) => out.push(b),
            Item::Repeat { length, distance } => {
                for _ in 0..length_of(length.0).0 + length.1 {
                    out.push(out[out.len() - distance_of(distance.0).0 - distance.1]);
                }
            }
        }
    }
}

/// Lengths of a complete set of codes for these symbols, of up to 15 bits; for
/// one alone, 1 bit.
fn complete(r: &mut Random, symbols: &BTreeSet<usize>, size: usize) -> Vec<u8> {
    let mut lengths = vec![u8::from(symbols.len() == 1)];
    while lengths.len() < symbols.len() {
        // Dividing the last one again and again makes long codes.
        let i = if r.one_in(3) { r.below(lengths.len()) } else { lengths.len() - 1 };
        if lengths[i] < 15 {
            lengths[i] += 1;
            lengths.push(lengths[i]);
        }
    }
    let mut out = vec![0; size];
    for symbol in symbols {
        out[*symbol] = lengths.swap_remove(r.below(lengths.len()));
    }
    out
}

/// What the streams below consisted of, to be sure that nothing was left out.
#[derive(Default)]
struct Seen {
    kinds: BTreeSet<usize>,
    symbols: BTreeSet<usize>,
    distances: BTreeSet<usize>,
    bits: BTreeSet<u8>,
    runs: BTreeSet<(usize, usize)>,
    overlaps: usize,
    lonely_distance: usize,
    no_distance: usize,
}

/// A stream of a few blocks, and what it stands for.
fn random_stream(r: &mut Random, seen: &mut Seen) -> (Writer, Vec<u8>) {
    let (mut w, mut plain) = (Writer::default(), Vec::new());
    if r.one_in(8) {
        // So that the largest distances reach something.
        let far: Vec<u8> = (0..32_768 + r.below(300)).map(|_| r.next() as u8).collect();
        w.stored(false, &far);
        plain = far;
    }
    let blocks = 1 + r.below(4);
    for block in 1..=blocks {
        let (last, kind) = (block == blocks, r.below(4).min(2));
        seen.kinds.insert(kind);
        if kind == 0 {
            let bytes: Vec<u8> = (0..r.below(80)).map(|_| r.next() as u8).collect();
            w.stored(last, &bytes);
            plain.extend(bytes);
            continue;
        }
        let some = |r: &mut Random, from: usize, to: usize| -> BTreeSet<usize> {
            let most = 1 + r.below(to - from);
            (0..=r.below(most)).map(|_| from + r.below(to - from)).collect()
        };
        let (bytes, lengths, distances) = (some(r, 0, 256), some(r, 257, 286), some(r, 0, 30));
        let mut items = Vec::new();
        let mut size = plain.len();
        for _ in 0..r.below(120) {
            let (length, distance) = (r.of(&lengths), r.of(&distances));
            let [(least, more), (nearest, further)] = [length_of(length), distance_of(distance)];
            let (length, distance) = ((length, r.below(1 << more)), (distance, r.below(1 << further)));
            let (long, back) = (least + length.1, nearest + distance.1);
            if r.one_in(2) && back <= size {
                items.push(Item::Repeat { length, distance });
                seen.overlaps += usize::from(back < long);
                size += long;
            } else {
                items.push(Item::Byte(r.of(&bytes) as u8));
                size += 1;
            }
        }
        // What has a code: what is used, the end, and some that are not used.
        let mut symbols = BTreeSet::from([256]);
        let mut backs = BTreeSet::new();
        for item in &items {
            match *item {
                Item::Byte(b) => _ = symbols.insert(usize::from(b)),
                Item::Repeat { length, distance } => {
                    symbols.insert(length.0);
                    backs.insert(distance.0);
                }
            }
        }
        seen.symbols.extend(&symbols);
        seen.distances.extend(&backs);
        if kind == 1 {
            w.block(last, kind);
            let fixed: Vec<u8> = (0..288).map(|s| [8, 9, 7, 8][[144, 256, 280, 288].iter().position(|e| s < *e).unwrap()]).collect();
            w.items(&items, &fixed, &[5; 32]);
        } else {
            for _ in 0..r.below(4) {
                symbols.insert(r.below(286));
                backs.insert(r.below(30));
            }
            seen.lonely_distance += usize::from(backs.len() == 1);
            seen.no_distance += usize::from(backs.is_empty());
            let size = 257 + r.below(30).max(symbols.last().unwrap() - 256);
            let symbols = complete(r, &symbols, size);
            let size = 1 + r.below(30).max(backs.last().copied().unwrap_or(0));
            let distances = if backs.is_empty() { vec![0; size] } else { complete(r, &backs, size) };
            seen.bits.extend(symbols.iter().chain(&distances));
            w.codes(last, &symbols, &distances, |kind, most| {
                let n = if r.one_in(4) { 0 } else { most - r.below(1 + most / 2) };
                if n >= 3 {
                    seen.runs.insert((kind, n));
                }
                n
            });
            w.items(&items, &symbols, &distances);
        }
        unfold(&items, &mut plain);
    }
    (w, plain)
}

#[test]
fn e2e_every_shape_of_stream_is_understood() {
    let (mut r, mut seen) = (Random(1951), Seen::default());
    let mut out = vec![0; 1 << 17];
    for n in 0..4000 {
        let (w, plain) = random_stream(&mut r, &mut seen);
        let mut stream = w.bytes;
        let read = stream.len();
        // What follows a stream is not its business.
        stream.extend((0..r.below(12)).map(|_| r.next() as u8));
        let written = plain.len();
        assert_eq!(inflate(&stream, &mut out[..written]), Ok(Inflated { read, written }), "stream {n}");
        assert!(out[..written] == plain, "stream {n}");
        if written > 0 {
            assert_eq!(inflate(&stream, &mut out[..written - 1]).unwrap_err().why, Why::TooLarge, "stream {n}");
        }
        let end = r.below(read);
        assert_eq!(inflate(&stream[..end], &mut out), Err(Refused { at: end, why: Why::Truncated }), "stream {n}, {end} bytes of it");
    }
    assert_eq!(seen.kinds.len(), 3);
    assert_eq!(seen.symbols.len(), 286, "every byte, the end, every length");
    assert_eq!(seen.distances.len(), 30);
    assert_eq!(seen.bits, (0..=15).collect(), "codes of every length");
    let runs = |kind| seen.runs.iter().filter(|(k, _)| *k == kind).map(|(_, n)| *n).collect::<BTreeSet<_>>();
    assert_eq!((runs(16), runs(18)), ((3..=6).collect(), (3..=138).collect()));
    assert!(seen.overlaps > 1000 && seen.lonely_distance > 100 && seen.no_distance > 100);
}

/// Near its end a stream is fetched byte by byte. The last three codes may need
/// 45 bits, and nothing has to follow them.
#[test]
fn e2e_the_last_codes_may_be_the_longest_ones() {
    let mut symbols: Vec<u8> = (0..257).map(|s| if s < 15 { s as u8 } else { 0 }).collect();
    (symbols[97], symbols[256]) = (15, 15);
    let code = codes(&symbols);
    for n in 0..60 {
        let mut w = Writer::default();
        w.codes(true, &symbols, &[0], PLAIN);
        (0..n).for_each(|_| w.code(code[97]));
        w.code(code[256]);
        let mut out = vec![0; n];
        assert_eq!(inflate(&w.bytes, &mut out), Ok(Inflated { read: w.bytes.len(), written: n }), "{n} bytes");
        assert!(out.iter().all(|byte| *byte == 97), "{n} bytes");
    }
}

// --------------------------------------------------------- broken rules --

/// Lengths of 257 codes and more, zero but for these.
fn lengths(size: usize, given: &[(usize, u8)]) -> Vec<u8> {
    let mut out = vec![0; size];
    given.iter().for_each(|(symbol, bits)| out[*symbol] = *bits);
    out
}

const PLAIN: fn(usize, usize) -> usize = |_, _| 0;

#[test]
fn e2e_every_broken_rule_is_named() {
    let codes_of = |symbols: &[u8], distances: &[u8]| {
        let mut w = Writer::default();
        w.codes(true, symbols, distances, PLAIN);
        w
    };
    let fixed = |bits: &[(usize, usize)]| {
        let mut w = Writer::default();
        w.block(true, 1);
        bits.iter().for_each(|code| w.code(*code));
        w
    };
    let headed = |symbols: usize, distances: usize, of_lengths: [u8; 19], bits: &[(usize, usize)]| {
        let mut w = Writer::default();
        w.head(true, symbols, distances, &of_lengths);
        bits.iter().for_each(|code| w.code(*code));
        w
    };
    let mut contradiction = Writer::default();
    contradiction.stored(true, b"abc");
    contradiction.bytes[3] ^= 0x10;
    let mut unknown = Writer::default();
    unknown.block(true, 3);
    // `a`, the end, and one length; nothing else has a code.
    let small = lengths(258, &[(97, 1), (256, 2), (257, 2)]);
    let with_items = |distances: &[u8], bits: &[(usize, usize)]| {
        let mut w = codes_of(&small, distances);
        bits.iter().for_each(|code| w.code(*code));
        w
    };
    let run = codes(&OF_LENGTHS);
    let full = [4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 5, 5];
    assert_eq!(full, OF_LENGTHS);
    let with = |i: usize, bits: u8| {
        let mut l = OF_LENGTHS;
        l[i] = bits;
        l
    };
    let (more, fewer) = ("more codes than bit patterns", "bit patterns without a meaning");
    let a = (0x91, 8); // In the fixed code: 0x30 + 97.
    let wrong: Vec<(&str, Writer, &str)> = vec![
        ("the fourth kind of block", unknown, "a block of no known kind"),
        ("a size and not its complement", contradiction, "a size that contradicts itself"),
        ("287 symbols", headed(287, 1, OF_LENGTHS, &[]), "codes for symbols that do not exist"),
        ("288 symbols", headed(288, 1, OF_LENGTHS, &[]), "codes for symbols that do not exist"),
        ("31 distances", headed(257, 31, OF_LENGTHS, &[]), "codes for symbols that do not exist"),
        ("32 distances", headed(257, 32, OF_LENGTHS, &[]), "codes for symbols that do not exist"),
        ("lengths in too many codes", headed(257, 1, with(18, 4), &[]), more),
        ("lengths in too few codes", headed(257, 1, with(18, 6), &[]), fewer),
        ("lengths in one code alone", headed(257, 1, core::array::from_fn(|i| u8::from(i == 1)), &[]), fewer),
        ("lengths in no codes", headed(257, 1, [0; 19], &[(0, 15)]), "a bit pattern without a meaning"),
        ("a repetition at the beginning", headed(257, 1, OF_LENGTHS, &[run[16], (0, 2)]), "a repetition of nothing"),
        (
            "a repetition beyond the end",
            headed(257, 1, OF_LENGTHS, &[run[18], (0x7f, 7), run[18], (0x3f, 7), run[1], run[1], run[16], (0, 2)]),
            "more lengths than codes",
        ),
        ("no code for the end", codes_of(&lengths(257, &[(97, 1), (98, 1)]), &[0]), "a block that cannot end"),
        ("too many symbols", codes_of(&lengths(257, &[(97, 1), (98, 1), (256, 15)]), &[0]), more),
        ("too few symbols", codes_of(&lengths(257, &[(97, 1), (256, 2)]), &[0]), fewer),
        ("the end alone, in 2 bits", codes_of(&lengths(257, &[(256, 2)]), &[0]), fewer),
        ("too many distances", codes_of(&small, &[1, 1, 15]), more),
        ("too few distances", codes_of(&small, &[1, 2]), fewer),
        ("a distance alone, in 2 bits", codes_of(&small, &[2]), fewer),
        ("symbol 286", fixed(&[a, (0xc6, 8), (0, 5)]), "a length that does not exist"),
        ("symbol 287", fixed(&[a, (0xc7, 8), (0, 5)]), "a length that does not exist"),
        ("distance 30", fixed(&[a, (1, 7), (30, 5)]), "a distance that does not exist"),
        ("distance 31", fixed(&[a, (1, 7), (31, 5)]), "a distance that does not exist"),
        ("the other bit of a distance alone", with_items(&[1], &[(0, 1), (3, 2), (1, 1), (0, 14)]), "a bit pattern without a meaning"),
        ("a distance, and there are none", with_items(&[0], &[(0, 1), (3, 2), (0, 15)]), "a bit pattern without a meaning"),
        // One bit is enough to say so. Nothing that could follow would help.
        ("the same at the end", with_items(&[0], &[(0, 1), (3, 2), (0, 1)]), "a bit pattern without a meaning"),
        ("the other bit at the end", with_items(&[1], &[(0, 1), (3, 2), (1, 1)]), "a bit pattern without a meaning"),
        ("two back, after one", fixed(&[a, (1, 7), (1, 5)]), "a repetition of what was before the beginning"),
        ("one back, at the beginning", fixed(&[(1, 7), (0, 5)]), "a repetition of what was before the beginning"),
    ];
    let mut out = [0; 300];
    let mut said = BTreeSet::new();
    for (name, w, rule) in &wrong {
        let refused = inflate(&w.bytes, &mut out).expect_err(name);
        assert_eq!(refused.why, Why::Malformed(rule), "{name}");
        assert!(refused.at <= w.bytes.len(), "{name}: {refused}");
        said.insert(*rule);
    }
    assert_eq!(said.len(), 12, "every rule: {said:?}");

    // As close to those as is allowed.
    for (name, w, plain) in [
        ("the end alone, in 1 bit", codes_of(&lengths(257, &[(256, 1)]), &[0]), &b""[..]),
        ("one distance alone, in 1 bit", with_items(&[1], &[(0, 1), (3, 2), (0, 1), (2, 2)]), b"aaaa"),
        ("no distances, and none wanted", with_items(&[0], &[(0, 1), (0, 1), (2, 2)]), b"aa"),
        ("one back, after one", fixed(&[a, (1, 7), (0, 5), (0, 7)]), b"aaaa"),
        ("30 distances", codes_of(&lengths(286, &[(256, 1)]), &lengths(30, &[(29, 1)])), b""),
        // Length 258 has a symbol of its own, and can be said in another way.
        ("258 as 227 + 31", fixed(&[a, (0xc4, 8), (31, 5), (0, 5), (0, 7)]), &[b'a'; 259]),
    ] {
        let mut w = w;
        if name.contains("the end alone") || name == "30 distances" {
            w.code((0, 1));
        }
        assert_eq!(inflate(&w.bytes, &mut out), Ok(Inflated { read: w.bytes.len(), written: plain.len() }), "{name}");
        assert_eq!(&out[..plain.len()], plain, "{name}");
    }
}

/// The wrapping: what zlib puts around a stream, and what else is refused.
#[test]
fn e2e_a_zlib_stream_is_checked_as_a_whole() {
    let case = cases().into_iter().find(|c| c.wrapped && c.name == "text").unwrap();
    let good = case.stream;
    let mut out = vec![0; case.size];
    let mut changed = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut stream = good.clone();
        change(&mut stream);
        zlib(&stream, &mut out).map_err(|refused| (refused.at, refused.why))
    };
    let end = good.len();
    let not_zlib = Err((0, Why::Malformed("not a zlib stream")));
    assert_eq!(changed(&|_| ()), Ok(case.size));
    // The two bytes are a multiple of 31, the method is 8, the window 32 KB at
    // most. (Each of these keeps the other two rules.)
    assert_eq!(good[..2], [0x78, 0x9c]);
    assert_eq!(changed(&|s| s[1] = 0x9d), not_zlib);
    assert_eq!(changed(&|s| (s[0], s[1]) = (0x79, 0x18)), not_zlib);
    assert_eq!(changed(&|s| (s[0], s[1]) = (0x88, 0x1c)), not_zlib);
    assert_eq!(changed(&|s| s[1] = 0x20), Err((1, Why::Unsupported("a dictionary that is not in the stream"))));
    assert_eq!(changed(&|s| s[end - 1] ^= 1), Err((end - 4, Why::Damaged)));
    assert_eq!(changed(&|s| s.push(0)), Err((end, Why::Malformed("more after the end"))));
    assert_eq!(changed(&|s| s.truncate(end - 1)), Err((end - 1, Why::Truncated)));
    // Inside the stream, places count from the beginning of the whole.
    assert_eq!(changed(&|s| s[2] |= 6), Err((2, Why::Malformed("a block of no known kind"))));
}

/// A few bytes can stand for a thousand times as many. The room decides how
/// many come out, and nothing else is ever reserved.
#[test]
fn e2e_nothing_is_allocated_and_the_room_is_the_limit() {
    let zeros = cases().into_iter().find(|c| c.name == "zeros").unwrap();
    assert!(zeros.stream.len() < 120 && zeros.size == 100_000);
    let mut out = vec![7; 100_000];
    let scope = AllocScope::begin();
    for room in [0, 1, 999, 99_999] {
        let refused = inflate(&zeros.stream, &mut out[..room]).unwrap_err();
        assert_eq!(refused.why, Why::TooLarge);
    }
    assert_eq!(out[99_999], 7, "written beyond the room");
    let whole = inflate(&zeros.stream, &mut out);
    let allocations = scope.allocs();
    assert_eq!(whole, Ok(Inflated { read: zeros.stream.len(), written: 100_000 }));
    assert_eq!(allocations, 0);
}

/// The time is bounded by the size of the input. The most a few bits can ask
/// for is a block with codes of its own, whose tables have to be made. Blocks in
/// the codes that everybody knows are shorter still, and must not cost as much.
#[test]
fn e2e_the_shortest_blocks_are_not_the_most_expensive() {
    const BLOCKS: usize = 5000;
    let time = |block: &dyn Fn(&mut Writer)| {
        let mut w = Writer::default();
        (0..BLOCKS).for_each(|_| block(&mut w));
        w.stored(true, b"");
        let once = || {
            let start = std::time::Instant::now();
            assert_eq!(inflate(&w.bytes, &mut []), Ok(Inflated { read: w.bytes.len(), written: 0 }));
            start.elapsed()
        };
        (0..7).map(|_| once()).min().unwrap()
    };
    let own = time(&|w| {
        w.codes(false, &lengths(257, &[(256, 1)]), &[0], |_, most| most);
        w.code((0, 1));
    });
    let known = time(&|w| {
        w.block(false, 1);
        w.code((0, 7));
    });
    assert!(known * 10 < own, "{BLOCKS} blocks in known codes: {known:?}, in codes of their own: {own:?}");
}

#[test]
fn a_refusal_says_where_and_why() {
    let said = |why| Refused { at: 12, why }.to_string();
    assert_eq!(said(Why::Truncated), "incomplete: it ends at byte 12");
    assert_eq!(said(Why::TooLarge), "larger than allowed: noticed at byte 12");
    assert_eq!(said(Why::Malformed("a")), "malformed: a at byte 12");
    assert_eq!(said(Why::Unsupported("b")), "not supported: b at byte 12");
    assert_eq!(said(Why::Damaged), "damaged: a checksum does not fit at byte 12");
}
