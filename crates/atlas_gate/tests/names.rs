//! Names of places, out of files that are written here after the description of the format
//! (`crates/atlas_gate/src/names.rs`), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, names};
use atlas_geo::Place;
use atlas_geo::names::{Kind, LONGEST, Name, Names};
use atlas_geo::strokes::LAST_RANK;
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};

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
}

/// North and east in 1e-7 degrees, what it is the name of, its rank, that on which it fills a picture, and
/// its text.
type One = (i32, i32, Kind, [u8; 2], String);

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }))
}

fn sealed(mut out: Vec<u8>) -> Vec<u8> {
    let sum = crc32(&out);
    out.extend(sum.to_le_bytes());
    out
}

fn file(names: &[One]) -> Vec<u8> {
    let mut out = b"NAMES\0\0\x01".to_vec();
    let texts: usize = names.iter().map(|name| name.4.len()).sum();
    out.extend([names.len() as u32, texts as u32].map(u32::to_le_bytes).concat());
    for (lat, lon, kind, [rank, fills], text) in names {
        out.extend([*lat, *lon].map(i32::to_le_bytes).concat());
        let kind = match kind {
            Kind::Country => 0,
            Kind::Town => 1,
            Kind::Sea => 128,
        };
        out.extend([2 * rank + kind, *fills, text.len() as u8]);
    }
    names.iter().for_each(|name| out.extend(name.4.as_bytes()));
    sealed(out)
}

fn all(names: &Names) -> Vec<One> {
    names.iter().map(|n| (n.place.lat(), n.place.lon(), n.kind, [n.rank, n.fills], n.text.to_string())).collect()
}

fn random_names(r: &mut Random, count: u64) -> Vec<One> {
    let letters: Vec<char> = "abcdefghijklmnopqrstuvwxyzÅéßøŁğ’-.中".chars().collect();
    let mut ranks: Vec<u8> = (0..count).map(|_| r.below(u64::from(LAST_RANK) + 1) as u8).collect();
    ranks.sort_unstable();
    let word = |r: &mut Random| (0..1 + r.below(7)).map(|_| letters[r.below(letters.len() as u64) as usize]).collect::<String>();
    let mut name = |rank: u8| {
        let text = (0..1 + r.below(3)).map(|_| word(r)).collect::<Vec<_>>().join(" ");
        let text = if text.len() > LONGEST { "x".repeat(LONGEST) } else { text };
        let [lat, lon] = [90, 180].map(|end: i32| match r.below(20) {
            0 => end * Place::DEGREE,
            1 => -end * Place::DEGREE,
            _ => (r.below(2 * end as u64 * Place::DEGREE as u64) as i64 - i64::from(end) * i64::from(Place::DEGREE)) as i32,
        });
        let kind = [Kind::Country, Kind::Sea, Kind::Town][r.below(3) as usize];
        (lat, lon, kind, [rank, rank + 1 + r.below(u64::from(u8::MAX - rank)) as u8], text)
    };
    ranks.into_iter().map(&mut name).collect()
}

#[test]
fn e2e_names_come_out_as_they_went_in() {
    let mut r = Random(2028);
    for n in 0..300 {
        let count = r.below(60);
        let names = random_names(&mut r, count);
        let read = self::names(&file(&names), usize::MAX).unwrap_or_else(|refused| panic!("file {n}: {refused}"));
        assert_eq!(all(&read), names, "file {n}");
        assert_eq!((read.len(), read.is_empty()), (names.len(), names.is_empty()));
    }
}

/// Two countries and a town.
fn example() -> Vec<One> {
    let place = |lat: i32, lon: i32| (lat * Place::DEGREE, lon * Place::DEGREE);
    let [(a, b), (c, d), (e, f)] = [place(60, 100), place(-10, -55), place(34, 36)];
    let ranks = [[2, 19], [2, 3], [LAST_RANK, u8::MAX]];
    vec![
        (a, b, Kind::Country, ranks[0], "Russia".into()),
        (c, d, Kind::Country, ranks[1], "Côte d’Ivoire".into()),
        (e, f, Kind::Town, ranks[2], "St. John's".into()),
    ]
}

/// Where the first name is.
const HEAD: usize = 16;
/// How many bytes each has beside its text.
const NAME: usize = 11;

#[test]
fn e2e_every_broken_rule_of_names_is_named() {
    let good = example();
    assert_eq!(all(&names(&file(&good), 1000).unwrap()), good);
    let bad = Why::Malformed;
    // The second name with something else, and what is said to that.
    let with = |change: &dyn Fn(&mut One)| {
        let mut names = good.clone();
        change(&mut names[1]);
        let refused = self::names(&file(&names), 1000).unwrap_err();
        assert_eq!(refused.at, HEAD + NAME, "{refused}");
        refused.why
    };
    assert_eq!(with(&|name| name.0 = 90 * Place::DEGREE + 1), bad("a name that is not on the globe"));
    assert_eq!(with(&|name| name.1 = -180 * Place::DEGREE - 1), bad("a name that is not on the globe"));
    assert_eq!(with(&|name| name.3[0] = 1), bad("a name that is seen before one that matters more"));
    assert_eq!(with(&|name| name.3[0] = LAST_RANK + 1), bad("a name of a rank beyond the last one"));
    assert_eq!(with(&|name| name.3[1] = 2), bad("a name that is gone before it is seen"));
    assert_eq!(with(&|name| name.4.clear()), bad("a name without text, or with too much"));
    for (letter, times) in [("x", LONGEST + 1), ("é", LONGEST / 2 + 1), ("中", u8::MAX as usize / 3)] {
        assert_eq!(with(&|name| name.4 = letter.repeat(times)), bad("a name without text, or with too much"), "{times} times {letter}");
    }
    for text in [" Lagos", "Lagos ", "La  gos", "La\ngos", "La\u{a0}gos", "\0"] {
        assert_eq!(with(&|name| name.4 = text.into()), bad("a name with more than letters and single spaces"), "{text:?}");
    }

    // By the bytes: where, how many are there, and what instead.
    let good = file(&good);
    let end = good.len() - 4;
    let texts = end - "RussiaCôte d’IvoireSt. John's".len();
    assert_eq!((texts, end), (HEAD + 3 * NAME, texts + 32));
    let second = HEAD + NAME;
    type Change<'a> = (usize, usize, &'a [u8]);
    let changes: Vec<(&str, usize, Change, Why)> = vec![
        ("another name", 0, (0, 1, b"G"), bad("something else than names")),
        ("another name's end", 0, (6, 1, &[1]), bad("something else than names")),
        ("another version", 7, (7, 1, &[2]), Why::Unsupported("another version than 1")),
        // (Of rank 2, as it was.)
        ("the name of a sea and of a town at once", second, (second + 8, 1, &[128 + 4 + 1]), bad("a name of a kind that there is not")),
        // (What is a name less is a text more, and the other way round.)
        ("a name less than announced", end + 4 - NAME, (8, 1, &[2]), bad("more after the end")),
        ("a name more than announced", good.len(), (8, 1, &[4]), Why::Truncated),
        ("a text less than announced", end + 3, (12, 1, &[31]), bad("more after the end")),
        ("a text more than announced", good.len(), (12, 1, &[33]), Why::Truncated),
        (
            "a text that ends in the middle of a letter of the next one",
            HEAD,
            (HEAD + 10, 1, &[8]),
            bad("the text of a name that is not there"),
        ),
        (
            "a text that ends in the middle of its own second letter",
            second,
            (second + 10, 1, &[2]),
            bad("the text of a name that is not there"),
        ),
        ("a text that goes on after the end", second + NAME, (second + NAME + 10, 1, &[11]), bad("the text of a name that is not there")),
        ("a text that ends too early", end - 1, (second + NAME + 10, 1, &[9]), bad("a text of no name")),
        ("a letter that is none", texts + 7, (texts + 7, 1, &[0xff]), bad("a text that is none")),
        ("half a letter at the end", end - 1, (end - 1, 1, &[0xc3]), bad("a text that is none")),
        ("another byte after the end", good.len(), (good.len(), 0, &[0]), bad("more after the end")),
    ];
    for (name, at, (from, n, bytes), why) in changes {
        let mut file = good.clone();
        assert!(n != bytes.len() || file[from..from + n] != *bytes, "{name}: no change");
        file.splice(from..from + n, bytes.iter().copied());
        // With a sum that fits, but where something is behind it.
        if from < good.len() {
            file.truncate(file.len() - 4);
            file = sealed(file);
        }
        assert_eq!(names(&file, 1000), Err(Refused { at, why }), "{name}");
    }
    let mut wrong = good.clone();
    wrong[end] ^= 1;
    assert_eq!(names(&wrong, 1000), Err(Refused { at: end, why: Why::Damaged }));
    // Whatever is cut off, it is missed.
    for end in 0..good.len() {
        assert_eq!(names(&good[..end], 1000), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
}

/// A wrong bit is noticed, and if somebody makes the sum fit again, what is let in are still names.
#[test]
fn e2e_damaged_names_are_refused() {
    let mut r = Random(9);
    let names = random_names(&mut r, 40);
    let good = file(&names);
    let mut file = good.clone();
    let mut other = 0;
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        let refused = self::names(&file, 1 << 20).expect_err("a wrong bit");
        assert!(refused.at <= file.len());
        let again = sealed(file[..file.len() - 4].to_vec());
        if let Ok(read) = self::names(&again, 1 << 20) {
            other += usize::from(all(&read) != names);
            // It is what is in the file now, written in the only way there is.
            assert_eq!(self::file(&all(&read)), again, "bit {bit}");
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    assert!(other > 1000, "one bit moves a place, or changes a letter: {other}");
    // Everything at random but the sum.
    for _ in 0..20_000 {
        let mut file = good[..good.len() - 4].to_vec();
        for _ in 0..1 + r.below(4) {
            let at = r.below(file.len() as u64) as usize;
            file[at] = r.next() as u8;
        }
        let _ = self::names(&sealed(file), 1 << 20);
    }
}

/// The memory that names take is reserved once, to the byte, if the caller allows it.
#[test]
fn e2e_memory_for_names_is_bounded_by_the_caller() {
    let measure = |file: &[u8], limit: usize| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        let read = names(file, limit);
        (read, all.allocs(), held.peak() as usize)
    };
    let good = file(&example());
    let texts = "RussiaCôte d’IvoireSt. John's".len();
    // A name takes 16 bytes beside its text.
    let size = 3 * 16 + texts;
    assert_eq!(Names::bytes(3, texts), Some(size));
    let (read, times, peak) = measure(&good, size);
    assert_eq!((read.map(|names| names.texts()), times, peak), (Ok(texts), 2, size), "two lists");
    let (read, times, peak) = measure(&good, size - 1);
    assert_eq!((read, times, peak), (Err(Refused { at: 8, why: Why::TooLarge }), 0, 0));
    // Nothing because a number asks for it.
    for (at, name) in [(8, "names"), (12, "texts")] {
        let mut absurd = good.clone();
        absurd[at..at + 4].fill(0xff);
        let (read, times, _) = measure(&absurd, usize::MAX);
        assert_eq!((read, times), (Err(Refused { at: good.len(), why: Why::Truncated }), 0), "{name}");
        assert_eq!(measure(&absurd, 1 << 30).0, Err(Refused { at: 8, why: Why::TooLarge }), "{name}");
    }
}

/// What a name says is what is asked for.
#[test]
fn e2e_a_name_says_what_is_there_and_where() {
    let read = names(&file(&example()), 1000).unwrap();
    let place = Place::from_degrees(34.0, 36.0).unwrap();
    let last = Name { kind: Kind::Town, rank: LAST_RANK, fills: u8::MAX, place, text: "St. John's" };
    assert_eq!(read.iter().last(), Some(last));
    assert_eq!(read.iter().map(|name| name.kind).collect::<Vec<_>>(), [Kind::Country, Kind::Country, Kind::Town]);
    // The same places, the second one with the name of a sea of the last rank there is.
    let mut names = example();
    (names[1].2, names[1].3) = (Kind::Sea, [LAST_RANK, LAST_RANK + 1]);
    let read = self::names(&file(&names), 1000).unwrap();
    let kinds: Vec<_> = read.iter().map(|name| (name.kind, name.rank)).collect();
    assert_eq!(kinds, [(Kind::Country, 2), (Kind::Sea, LAST_RANK), (Kind::Town, LAST_RANK)]);
}
