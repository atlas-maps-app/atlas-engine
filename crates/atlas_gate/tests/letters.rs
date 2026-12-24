//! Images of letters, out of files that are written here after the description of the format
//! (`crates/atlas_gate/src/letters.rs`), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, letters};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use atlas_text::Letters;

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

/// Its character, how far on the next one begins, where it begins, its size, and its samples.
type One = (u32, u16, [i8; 2], [u8; 2], Vec<u8>);

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }))
}

fn sealed(mut out: Vec<u8>) -> Vec<u8> {
    let sum = crc32(&out);
    out.extend(sum.to_le_bytes());
    out
}

fn file(letters: &[One]) -> Vec<u8> {
    let mut out = b"LETTERS\x01".to_vec();
    let samples: usize = letters.iter().map(|letter| letter.4.len()).sum();
    out.extend([letters.len() as u32, samples as u32].map(u32::to_le_bytes).concat());
    for (character, advance, from, size, _) in letters {
        out.extend(character.to_le_bytes());
        out.extend(advance.to_le_bytes());
        out.extend(from.map(|at| at as u8));
        out.extend(size);
    }
    letters.iter().for_each(|letter| out.extend(&letter.4));
    sealed(out)
}

fn all(letters: &Letters) -> Vec<One> {
    letters.iter().map(|l| (u32::from(l.character), l.advance, l.from, l.size, l.samples.to_vec())).collect()
}

fn random_letters(r: &mut Random, count: u64) -> Vec<One> {
    // (Every other file has a space.)
    let mut character = 31;
    let mut letter = |_| {
        character += 1 + if character == 31 && r.below(2) == 0 { 0 } else { r.below(0x400) as u32 };
        // (Between these two are none.)
        character = if (0xd800..0xe000).contains(&character) { 0xe000 } else { character };
        let [width, height] = if character == 32 { [0, 0] } else { [3 + r.below(20) as u8, 3 + r.below(20) as u8] };
        let [w, h] = [width, height].map(usize::from);
        let inside = |i: usize| i >= w && i < w * h - w && i % w != 0 && i % w != w - 1;
        let samples = (0..w * h).map(|i| if inside(i) { r.next() as u8 } else { 0 }).collect();
        let from = if character == 32 { [0, 0] } else { [r.next() as i8, r.next() as i8] };
        (character, r.next() as u16, from, [width, height], samples)
    };
    (0..count).map(&mut letter).collect()
}

#[test]
fn e2e_letters_come_out_as_they_went_in() {
    let mut r = Random(2029);
    for n in 0..300 {
        let count = r.below(40);
        let letters = random_letters(&mut r, count);
        let read = self::letters(&file(&letters), usize::MAX).unwrap_or_else(|refused| panic!("file {n}: {refused}"));
        assert_eq!(all(&read), letters, "file {n}");
        assert_eq!((read.len(), read.is_empty()), (letters.len(), letters.is_empty()));
        // Each is found by its character, and what is between two of them is not.
        for (i, letter) in letters.iter().enumerate() {
            assert_eq!(read.find(char::from_u32(letter.0).unwrap()), Some(i));
            let next = char::from_u32(letter.0 + 1);
            assert_eq!(next.and_then(|c| read.find(c)), letters.iter().position(|other| other.0 == letter.0 + 1));
        }
    }
}

/// A space, and two letters.
fn example() -> Vec<One> {
    let small = vec![0, 0, 0, 0, 200, 0, 0, 0, 0];
    let large = [[0; 4], [0, 1, 2, 0], [0, 255, 0, 0], [0; 4]].concat();
    vec![(32, 266, [0, 0], [0, 0], vec![]), (0x41, 648, [-3, -2], [3, 3], small), (0x1f30, 700, [5, 9], [4, 4], large)]
}

/// Where the first letter is.
const HEAD: usize = 16;
/// How many bytes each has beside its samples.
const LETTER: usize = 10;

#[test]
fn e2e_every_broken_rule_of_letters_is_named() {
    let good = example();
    assert_eq!(all(&letters(&file(&good), 1000).unwrap()), good);
    let bad = Why::Malformed;
    // The second letter with something else, and what is said to that.
    let with = |change: &dyn Fn(&mut One)| {
        let mut letters = good.clone();
        change(&mut letters[1]);
        let refused = self::letters(&file(&letters), 1000).unwrap_err();
        assert_eq!(refused.at, HEAD + LETTER, "{refused}");
        refused.why
    };
    for character in [0xd800, 0xdfff, 0x11_0000, u32::MAX] {
        assert_eq!(with(&|letter| letter.0 = character), bad("a letter that is no character"), "{character:x}");
    }
    for character in [0, 32] {
        assert_eq!(with(&|letter| letter.0 = character), bad("a letter that is there twice, or not in its place"), "{character:x}");
    }
    for size in [[2, 3], [3, 2], [1, 9], [0, 3]] {
        let change = |letter: &mut One| (letter.3, letter.4) = (size, vec![0; usize::from(size[0]) * usize::from(size[1])]);
        assert_eq!(with(&change), bad("a letter of a size that it cannot have"), "{size:?}");
    }
    let unseen = bad("a letter that nobody sees, or a space that one does");
    assert_eq!(with(&|letter| (letter.3, letter.4) = ([0; 2], vec![])), unseen);
    for i in (0..9).filter(|i| *i != 4) {
        assert_eq!(with(&|letter| letter.4[i] = 1), bad("a letter that reaches beyond its image"), "{i}");
    }

    // By the bytes: where, how many are there, and what instead.
    let good = file(&good);
    let end = good.len() - 4;
    let samples = end - 9 - 16;
    assert_eq!(samples, HEAD + 3 * LETTER);
    let second = HEAD + LETTER;
    type Change<'a> = (usize, usize, &'a [u8]);
    let changes: Vec<(&str, usize, Change, Why)> = vec![
        ("another name", 0, (0, 1, b"M"), bad("something else than letters")),
        ("another name's end", 0, (6, 1, b"R"), bad("something else than letters")),
        ("another version", 7, (7, 1, &[2]), Why::Unsupported("another version than 1")),
        ("a letter less than announced", end - 6, (8, 1, &[2]), bad("more after the end")),
        ("a letter more than announced", good.len(), (8, 1, &[4]), Why::Truncated),
        ("a sample less than announced", end + 3, (12, 1, &[24]), bad("more after the end")),
        ("a sample more than announced", good.len(), (12, 1, &[26]), Why::Truncated),
        (
            "an image that goes on after the end",
            second + LETTER,
            (second + LETTER + 9, 1, &[5]),
            bad("samples of a letter that are not there"),
        ),
        ("an image that ends too early", end - 4, (second + LETTER + 9, 1, &[3]), bad("a letter that reaches beyond its image")),
        ("no image, but its samples", second + LETTER, (second + LETTER + 8, 2, &[0, 0]), unseen),
        ("a space that begins somewhere", HEAD, (HEAD + 6, 1, &[1]), bad("a space whose first sample is somewhere")),
        ("a space that begins below the line", HEAD, (HEAD + 7, 1, &[0xff]), bad("a space whose first sample is somewhere")),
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
        // (An image that is cut off has something on its last row, and that is said of the letter.)
        let at = if why == bad("a letter that reaches beyond its image") { second + LETTER } else { at };
        assert_eq!(letters(&file, 1000), Err(Refused { at, why }), "{name}");
    }
    // One more than all images have, and counted.
    let mut more = good[..end].to_vec();
    more[12] += 1;
    more.push(0);
    assert_eq!(letters(&sealed(more), 1000), Err(Refused { at: end, why: bad("samples of no letter") }));
    let mut wrong = good.clone();
    wrong[end] ^= 1;
    assert_eq!(letters(&wrong, 1000), Err(Refused { at: end, why: Why::Damaged }));
    // Whatever is cut off, it is missed.
    for end in 0..good.len() {
        assert_eq!(letters(&good[..end], 1000), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
}

/// A wrong bit is noticed, and if somebody makes the sum fit again, what is let in are still letters.
#[test]
fn e2e_damaged_letters_are_refused() {
    let mut r = Random(10);
    let letters = random_letters(&mut r, 12);
    let good = file(&letters);
    assert!(good.len() > 1000, "{}", good.len());
    let mut file = good.clone();
    let mut other = 0;
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        let refused = self::letters(&file, 1 << 20).expect_err("a wrong bit");
        assert!(refused.at <= file.len());
        let again = sealed(file[..file.len() - 4].to_vec());
        if let Ok(read) = self::letters(&again, 1 << 20) {
            other += usize::from(all(&read) != letters);
            // It is what is in the file now, written in the only way there is.
            assert_eq!(self::file(&all(&read)), again, "bit {bit}");
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    assert!(other > 1000, "one bit changes a sample: {other}");
    // Everything at random but the sum.
    for _ in 0..20_000 {
        let mut file = good[..good.len() - 4].to_vec();
        for _ in 0..1 + r.below(4) {
            let at = r.below(file.len() as u64) as usize;
            file[at] = r.next() as u8;
        }
        let _ = self::letters(&sealed(file), 1 << 20);
    }
}

/// The memory that letters take is reserved once, to the byte, if the caller allows it.
#[test]
fn e2e_memory_for_letters_is_bounded_by_the_caller() {
    let measure = |file: &[u8], limit: usize| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        let read = letters(file, limit);
        (read, all.allocs(), held.peak() as usize)
    };
    let good = file(&example());
    // A letter takes 16 bytes beside its samples.
    let size = 3 * 16 + 25;
    assert_eq!(Letters::bytes(3, 25), Some(size));
    let (read, times, peak) = measure(&good, size);
    assert_eq!((read.map(|letters| letters.samples().len()), times, peak), (Ok(25), 2, size), "two lists");
    let (read, times, peak) = measure(&good, size - 1);
    assert_eq!((read, times, peak), (Err(Refused { at: 8, why: Why::TooLarge }), 0, 0));
    // Nothing because a number asks for it.
    for (at, name) in [(8, "letters"), (12, "samples")] {
        let mut absurd = good.clone();
        absurd[at..at + 4].fill(0xff);
        let (read, times, _) = measure(&absurd, usize::MAX);
        assert_eq!((read, times), (Err(Refused { at: good.len(), why: Why::Truncated }), 0), "{name}");
        assert_eq!(measure(&absurd, 1 << 30).0, Err(Refused { at: 8, why: Why::TooLarge }), "{name}");
    }
}
