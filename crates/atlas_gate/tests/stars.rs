//! Stars, out of files that are written here after the description of the format
//! (`crates/atlas_gate/src/stars.rs`), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, stars};
use atlas_geo::planets::Light;
use atlas_geo::stars::{MAX_STARS, Stars};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use std::f64::consts::PI;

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

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }))
}

fn sealed(mut out: Vec<u8>) -> Vec<u8> {
    let sum = crc32(&out);
    out.extend(sum.to_le_bytes());
    out
}

/// What the file says of a star: right ascension, declination, magnitude, red and blue, in its steps.
type One = (u32, u32, u32, u32, u32);

fn file(stars: &[One]) -> Vec<u8> {
    let mut out = b"STARS\0\0\x01".to_vec();
    out.extend((stars.len() as u32).to_le_bytes());
    for (ascension, declination, magnitude, red, blue) in stars {
        // Written as one row of 64 digits, the highest first.
        let digits = format!("{blue:06b}{red:05b}{magnitude:010b}{declination:021b}{ascension:022b}");
        assert_eq!(digits.len(), 64);
        out.extend(u64::from_str_radix(&digits, 2).unwrap().to_le_bytes());
    }
    sealed(out)
}

/// What there is to see of it, by the description: where, how bright, and of which colour.
fn seen((ascension, declination, magnitude, red, blue): One) -> ([f64; 3], f64, [f64; 3]) {
    let around = ascension as f64 / 2f64.powi(22) * 2.0 * PI;
    let from_the_pole = (1.0 - declination as f64 / 2f64.powi(21)) * PI; // the north one
    let place = [from_the_pole.sin() * around.cos(), from_the_pole.sin() * around.sin(), from_the_pole.cos()];
    let light = 10f64.powf(-0.4 * (magnitude as f64 / 100.0 - 2.0 + 26.74));
    let (red, blue) = (52.0 + 6.0 * red as f64, 4.0 * blue as f64);
    // White with this red and this blue is as bright as white is.
    (place, light, [red, (100.0 - 0.2126 * red - 0.0722 * blue) / 0.7152, blue])
}

/// How far a star is from there, in radians.
fn off(light: &Light, [x, y, z]: [f64; 3]) -> f64 {
    let at = light.direction;
    ((at.x - x).powi(2) + (at.y - y).powi(2) + (at.z - z).powi(2)).sqrt()
}

fn check(read: &Stars, made: &[One], what: &str) {
    assert_eq!(read.count(), made.len(), "{what}");
    for (n, one) in made.iter().enumerate() {
        let (light, (place, bright, color)) = (read.light(n), seen(*one));
        assert!(off(&light, place) < 1.0e-7, "{what}: star {n} {one:?} is at {:?}", light.direction);
        assert!((light.light / bright - 1.0).abs() < 1.0e-6, "{what}: star {n} {one:?} has {}", light.light);
        for (read, color) in light.color.into_iter().zip(color) {
            assert!((read as f64 - color).abs() < 1.0, "{what}: star {n} {one:?} is {:?}, not {color:?}", light.color);
        }
    }
}

/// The brightest first.
fn random_stars(r: &mut Random, count: u64) -> Vec<One> {
    let mut below = |n: u64| r.below(n) as u32;
    let mut stars: Vec<One> = (0..count).map(|_| (below(1 << 22), below(1 << 21), below(1 << 10), below(32), below(64))).collect();
    stars.sort_by_key(|star| star.2);
    stars
}

#[test]
fn e2e_stars_come_out_as_they_went_in() {
    let mut r = Random(5);
    for n in 0..200 {
        let count = 1 + r.below(60);
        let made = random_stars(&mut r, count);
        let read = stars(&file(&made), usize::MAX).unwrap_or_else(|refused| panic!("file {n}: {refused}"));
        check(&read, &made, &format!("file {n}"));
    }
    // Where the numbers end, and some that are known: the poles, where right ascension begins, the brightness
    // of Sirius, white.
    let ends = [(0, 0, 0, 0, 0), (0, 1 << 20, 54, 8, 25), (1 << 20, 1 << 20, 54, 8, 25), ((1 << 22) - 1, (1 << 21) - 1, 1023, 31, 63)];
    let read = stars(&file(&ends), usize::MAX).unwrap();
    check(&read, &ends, "the ends");
    let known = [([0.0, 0.0, -1.0], 1.0e-7), ([1.0, 0.0, 0.0], 1.0e-7), ([0.0, 1.0, 0.0], 1.0e-7), ([0.0, 0.0, 1.0], 2.0e-6)];
    assert!(known.into_iter().enumerate().all(|(n, (place, least))| off(&read.light(n), place) < least));
    assert_eq!(read.light(1).color, [100; 3]);
}

/// Three of them.
const EXAMPLE: [One; 3] = [(1000, 2000, 54, 8, 25), (2000, 1000, 54, 0, 55), (3_000_000, 1_500_000, 800, 30, 1)];
/// Where the first star is, how many bytes each has, and how many it takes in memory.
const HEAD: usize = 12;
const STAR: usize = 8;
const IN_MEMORY: usize = 16;

#[test]
fn e2e_every_broken_rule_of_stars_is_named() {
    check(&stars(&file(&EXAMPLE), 1000).unwrap(), &EXAMPLE, "the example");
    let bad = Why::Malformed;
    let order = bad("a star that is no light in the sky, or brighter than the one before");
    for (n, magnitude) in [(1, 53), (2, 53), (1, 0)] {
        let mut stars = EXAMPLE;
        stars[n].2 = magnitude;
        assert_eq!(self::stars(&file(&stars), 1000), Err(Refused { at: HEAD + STAR * n, why: order }));
    }
    assert_eq!(stars(&file(&[]), 1000), Err(Refused { at: HEAD, why: bad("no star at all") }));

    // By the bytes: where, how many are there, and what instead.
    let good = file(&EXAMPLE);
    let end = good.len() - 4;
    assert_eq!(end, HEAD + 3 * STAR);
    type Change<'a> = (usize, usize, &'a [u8]);
    let changes: Vec<(&str, usize, Change, Why)> = vec![
        ("another name", 0, (0, 1, b"M"), bad("something else than stars")),
        ("another name's end", 0, (6, 1, b"X"), bad("something else than stars")),
        ("another version", 7, (7, 1, &[2]), Why::Unsupported("another version than 1")),
        ("a star more than announced", good.len(), (8, 1, &[4]), Why::Truncated),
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
        assert_eq!(stars(&file, 1000), Err(Refused { at, why }), "{name}");
    }
    // One less than there are: what follows is no sum. With one there, there is more after it.
    let mut less = good.clone();
    less[8] = 2;
    assert_eq!(stars(&less, 1000), Err(Refused { at: end - STAR, why: Why::Damaged }));
    let sum = crc32(&less[..end - STAR]).to_le_bytes();
    less[end - STAR..][..4].copy_from_slice(&sum);
    assert_eq!(stars(&less, 1000), Err(Refused { at: end - STAR + 4, why: bad("more after the end") }));
    let mut wrong = good.clone();
    wrong[end] ^= 1;
    assert_eq!(stars(&wrong, 1000), Err(Refused { at: end, why: Why::Damaged }));
    // Whatever is cut off, it is missed.
    for end in 0..good.len() {
        assert_eq!(stars(&good[..end], 1000), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
}

/// A wrong bit is noticed, and if somebody makes the sum fit again, what is let in are still stars.
#[test]
fn e2e_damaged_stars_are_refused() {
    let mut r = Random(20);
    let made = random_stars(&mut r, 40);
    let good = file(&made);
    let before = stars(&good, 1 << 20).unwrap();
    let mut file = good.clone();
    let mut other = 0;
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        let refused = stars(&file, 1 << 20).expect_err("a wrong bit");
        assert!(refused.at <= file.len());
        if let Ok(read) = stars(&sealed(file[..file.len() - 4].to_vec()), 1 << 20) {
            // There is no bit that says nothing.
            assert_eq!(
                (bit / 8 < HEAD || bit / 8 >= good.len() - 4, read != before),
                (bit / 8 >= good.len() - 4, bit / 8 < good.len() - 4),
                "bit {bit}"
            );
            other += usize::from(read != before);
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    assert!(other > 2000, "one bit moves a star, or gives it another colour: {other}");
    // Everything at random but the sum.
    for _ in 0..20_000 {
        let mut file = good[..good.len() - 4].to_vec();
        for _ in 0..1 + r.below(4) {
            let at = r.below(file.len() as u64) as usize;
            file[at] = r.next() as u8;
        }
        let _ = stars(&sealed(file), 1 << 20);
    }
}

/// The memory that stars take is reserved once, to the byte, if the caller allows it.
#[test]
fn e2e_memory_for_stars_is_bounded_by_the_caller() {
    let measure = |file: &[u8], limit: usize| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        let read = stars(file, limit);
        (read.map(|stars| stars.count()), all.allocs(), held.peak() as usize)
    };
    let good = file(&EXAMPLE);
    assert_eq!(measure(&good, 3 * IN_MEMORY), (Ok(3), 1, 3 * IN_MEMORY));
    assert_eq!(measure(&good, 3 * IN_MEMORY - 1), (Err(Refused { at: 8, why: Why::TooLarge }), 0, 0));
    // Nothing because a number asks for it.
    let mut absurd = good.clone();
    absurd[8..12].fill(0xff);
    assert_eq!(measure(&absurd, usize::MAX), (Err(Refused { at: good.len(), why: Why::Truncated }), 0, 0));
    assert_eq!(measure(&absurd, 1 << 30), (Err(Refused { at: 8, why: Why::TooLarge }), 0, 0));
    // There may be so many, and no more, however large the file and the limit are.
    assert_eq!(measure(&file(&all_around(MAX_STARS, 1023)), usize::MAX), (Ok(MAX_STARS), 1, MAX_STARS * IN_MEMORY));
    let refused = measure(&file(&all_around(MAX_STARS + 1, 1023)), usize::MAX);
    assert_eq!(refused, (Err(Refused { at: HEAD + STAR * MAX_STARS, why: Why::Malformed("more stars than there may be") }), 0, 0));
}

/// So many in all directions, evenly, and all as bright.
fn all_around(count: usize, magnitude: u32) -> Vec<One> {
    let star = |n: usize| {
        let around = (n as f64 * 0.618_033_988_75).fract();
        let up = (1.0 - (2 * n + 1) as f64 / count as f64).asin();
        ((around * 2f64.powi(22)) as u32, ((up / PI + 0.5) * 2f64.powi(21)) as u32, magnitude, 8, 25)
    };
    (0..count).map(star).collect()
}

/// What is brighter than white has a glare around it, up to 92 pixels on an ordinary screen. If a file were allowed to
/// have as many such stars in one place as there may be, a picture would be filled a thousand times. So it is
/// refused if all of its stars together have more light than 175 of magnitude 0, twice what the sky has, or if
/// more than 64 of them are in one place, three times what the sky has.
#[test]
fn e2e_stars_that_no_sky_has_are_refused() {
    let refused = |n: usize| {
        let why = Why::Malformed("more light, or more stars in one place, than a sky has");
        Err(Refused { at: HEAD + STAR * n, why })
    };
    let read = |made: &[One]| stars(&file(made), 1 << 20).map(|stars| stars.count());
    // Sirius again and again, or something that is still brighter: that is what the glare of would take longest.
    let sirius = (1_180_000, 1_242_000, 54, 8, 25);
    assert_eq!(read(&vec![sirius; MAX_STARS]), refused(45));
    assert_eq!(read(&vec![(sirius.0, sirius.1, 0, 8, 25); MAX_STARS]), refused(27));
    // It is the light of all of them, wherever they are.
    assert_eq!(read(&all_around(174, 200)), Ok(174));
    assert_eq!(read(&all_around(1000, 200)), refused(174));
    // And how many are close to each other, however faint they are.
    let faint = |count: usize| vec![(1_180_000, 1_242_000, 1023, 8, 25); count];
    assert_eq!(read(&faint(64)), Ok(64));
    assert_eq!(read(&faint(65)), refused(64));
    // (Beside them others are allowed: a place is a tenth of a radius wide.)
    assert_eq!(read(&[faint(60), all_around(1000, 1023)].concat()), Ok(1060));
}
