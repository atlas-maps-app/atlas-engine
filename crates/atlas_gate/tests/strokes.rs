//! Lines in tiles, out of files that are written here after the description of the format
//! (`crates/atlas_gate/src/strokes.rs`), right and with one thing wrong.
//!
//! The format is at its second version. The first did not say which strokes are dashes, and the
//! engine has to know. So what is written here says 2 now, and 1 is an old file.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, strokes};
use atlas_geo::mosaic::{Corner, MAX_LEVELS, STEPS};
use atlas_geo::strokes::{LAST_RANK, Piece, Strokes};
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

/// Whether a piece has quarters, and its strokes: numbers and corners. The number is the rank, and
/// [`DASH`] more if it is a dash.
type Content = (bool, Vec<(u8, Vec<Corner>)>);
const DASH: u8 = 64;

fn number(out: &mut Vec<u8>, mut n: u32) {
    while n > 127 {
        out.push((n % 128 + 128) as u8);
        n /= 128;
    }
    out.push(n as u8);
}

fn difference(out: &mut Vec<u8>, steps: i64) {
    number(out, if steps < 0 { -2 * steps - 1 } else { 2 * steps } as u32);
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }))
}

fn head(levels: u8, pieces: &[Content]) -> Vec<u8> {
    let strokes = || pieces.iter().flat_map(|piece| &piece.1);
    let mut out = b"STROKES\x02".to_vec();
    out.push(levels);
    for n in [pieces.len(), strokes().count(), strokes().map(|(_, corners)| corners.len()).sum()] {
        out.extend((n as u32).to_le_bytes());
    }
    out
}

fn content((finer, strokes): &Content) -> Vec<u8> {
    let mut out = Vec::new();
    number(&mut out, 2 * strokes.len() as u32 + u32::from(*finer));
    let mut before = 0;
    for (rank, corners) in strokes {
        // (One that is lower than the one before cannot be written.)
        number(&mut out, u32::from(rank.wrapping_sub(before)));
        before = *rank;
        number(&mut out, corners.len() as u32);
        let mut last = [0; 2];
        for corner in corners {
            let corner = corner.map(i64::from);
            difference(&mut out, corner[0] - last[0]);
            difference(&mut out, corner[1] - last[1]);
            last = corner;
        }
    }
    out
}

fn sealed(mut out: Vec<u8>) -> Vec<u8> {
    let sum = crc32(&out);
    out.extend(sum.to_le_bytes());
    out
}

fn file(levels: u8, pieces: &[Content]) -> Vec<u8> {
    sealed([head(levels, pieces), pieces.iter().flat_map(content).collect()].concat())
}

fn random_pieces(r: &mut Random, levels: u8) -> Vec<Content> {
    let mut pieces: Vec<Content> = Vec::new();
    let mut of_level = 6;
    for level in 0..levels {
        let mut next = 0;
        for _ in 0..of_level {
            let finer = level + 1 < levels && r.below(3) == 0;
            next += if finer { 4 } else { 0 };
            // One of three is a dash.
            let any = |r: &mut Random| r.below(u64::from(LAST_RANK) + 1) as u8 + if r.below(3) == 0 { DASH } else { 0 };
            let mut numbers: Vec<u8> = (0..r.below(5)).map(|_| any(r)).collect();
            numbers.sort_unstable();
            let stroke = |number| {
                let mut corners: Vec<Corner> = Vec::new();
                for _ in 0..2 + r.below(12) {
                    // Now and then on a side, and anywhere else.
                    let corner = [0; 2].map(|_: u32| match r.below(20) {
                        0 => 0,
                        1 => STEPS,
                        _ => r.below(u64::from(STEPS)) as u16,
                    });
                    if corners.last() != Some(&corner) {
                        corners.push(corner);
                    }
                }
                if corners.len() < 2 {
                    corners = vec![[1, 2], [3, 4]];
                }
                (number, corners)
            };
            pieces.push((finer, numbers.into_iter().map(stroke).collect()));
        }
        of_level = next;
    }
    pieces
}

fn pieces_of(all: &Strokes) -> Vec<Content> {
    let strokes = |i| {
        let whole = all.of(i).len() - all.dashes(i);
        let number = |(n, rank)| if n < whole { rank } else { rank + DASH };
        all.of(i).enumerate().map(|(n, stroke)| (number((n, stroke.rank)), stroke.corners.to_vec())).collect()
    };
    all.pieces().iter().enumerate().map(|(i, piece)| (piece.quarters().is_some(), strokes(i))).collect()
}

#[test]
fn e2e_strokes_come_out_as_they_went_in() {
    let mut r = Random(2027);
    let mut most = 0;
    for n in 0..500 {
        let levels = 1 + r.below(u64::from(MAX_LEVELS)) as u8;
        let pieces = random_pieces(&mut r, levels);
        let read = strokes(&file(levels, &pieces), usize::MAX).unwrap_or_else(|refused| panic!("file {n}: {refused}"));
        assert_eq!(read.levels(), levels);
        assert_eq!(pieces_of(&read), pieces, "file {n}");
        most = most.max(pieces.len());
    }
    assert!(most > 50, "{most} pieces at most");
}

/// Which strokes are dashes is in the file, whatever their rank and their length are.
#[test]
fn e2e_dashes_are_told_from_other_lines() {
    let stroke = |number| (number, vec![[7, 7], [55, 7]]);
    let first = vec![stroke(9), stroke(DASH), stroke(DASH + 9), stroke(DASH + LAST_RANK)];
    let mut pieces = vec![(false, vec![]); 6];
    pieces[1] = (false, first);
    pieces[4] = (false, vec![stroke(LAST_RANK)]);
    pieces[5] = (false, vec![stroke(DASH + 1)]);
    let read = strokes(&file(1, &pieces), usize::MAX).unwrap();
    let ranks = |i| read.of(i).map(|stroke| stroke.rank).collect::<Vec<_>>();
    assert_eq!((ranks(1), ranks(4), ranks(5)), (vec![9, 0, 9, LAST_RANK], vec![LAST_RANK], vec![1]));
    assert_eq!([0, 1, 2, 3, 4, 5].map(|i| read.dashes(i)), [0, 3, 0, 0, 0, 1]);
    // Two that are the same but for that are not the same, nor are their files.
    let mut others = pieces.clone();
    others[5].1[0].0 = 1;
    assert_ne!(strokes(&file(1, &others), usize::MAX).unwrap(), read);
}

/// A face with quarters, two strokes of different ranks in it, and one in the last of the quarters.
fn example() -> Vec<Content> {
    let mut pieces = vec![(false, vec![]); 10];
    pieces[0] = (true, vec![(3, vec![[10, 10], [300, 10], [10, 300]]), (8, vec![[0, 2000], [STEPS, 2000]])]);
    pieces[9] = (false, vec![(LAST_RANK, vec![[0, 2000], [900, 2100]])]);
    pieces
}

#[test]
fn e2e_every_broken_rule_of_strokes_is_named() {
    let good = example();
    assert_eq!(pieces_of(&strokes(&file(2, &good), 1000).unwrap()), good);
    const HEAD: usize = 21;
    let bad = Why::Malformed;
    let refused = |levels, pieces: &[Content]| strokes(&file(levels, pieces), 1000).unwrap_err();
    // By what is said in the file. The first piece has one stroke only here.
    let with = |rank, corners: &[Corner]| {
        let mut pieces = good.clone();
        pieces[0].1 = vec![(rank, corners.to_vec())];
        refused(2, &pieces)
    };
    let stroke = HEAD + 1;
    assert_eq!(with(3, &[[10, 10]]), Refused { at: stroke, why: bad("a stroke of fewer than two corners") });
    assert_eq!(with(3, &[]), Refused { at: stroke, why: bad("a stroke of fewer than two corners") });
    // Its rank and the number of its corners take a byte each, and so do 10 steps; 4097 take two.
    assert_eq!(with(3, &[[10, 10], [10, 10], [300, 10]]), Refused { at: stroke + 4, why: bad("the same corner twice") });
    assert_eq!(with(3, &[[10, 10], [STEPS + 1, 10]]), Refused { at: stroke + 4, why: bad("a corner outside of its tile") });
    assert_eq!(with(3, &[[10, 10], [300, 10], [10, STEPS + 1]]), Refused { at: stroke + 7, why: bad("a corner outside of its tile") });
    // No rank is between those of lines that are drawn as a whole and those of dashes, nor behind them.
    for number in [LAST_RANK + 1, DASH + LAST_RANK + 1, DASH + DASH, 200, u8::MAX] {
        assert_eq!(with(number, &[[1, 1], [2, 2]]), Refused { at: stroke, why: bad("no such rank") }, "{number}");
    }
    assert_eq!(refused(1, &good), Refused { at: HEAD, why: bad("a finer piece than there are levels") });
    assert_eq!(refused(0, &good), Refused { at: 8, why: bad("no such number of levels") });
    assert_eq!(refused(MAX_LEVELS + 1, &good), Refused { at: 8, why: bad("no such number of levels") });
    assert_eq!(refused(2, &good[..5]), Refused { at: 8, why: bad("fewer pieces than faces") });
    assert_eq!(refused(2, &good[..6]), Refused { at: HEAD, why: bad("more pieces than announced") });
    // One piece too many: the reader is done before it.
    let mut more = good.clone();
    more.push((false, vec![]));
    assert_eq!(refused(2, &more), Refused { at: file(2, &good).len() - 4, why: bad("fewer pieces than announced") });

    // By the bytes: where, how many are there, and what instead.
    let [first, last] = [&good[0], &good[9]].map(|piece| content(piece).len());
    let good = file(2, &good);
    type Changes<'a> = Vec<(usize, usize, &'a [u8])>;
    // The second stroke of the first piece: behind the first one, of which 300 steps take two bytes, and
    // so do 290 back and 290 up.
    let second = stroke + 2 + 2 + 3 + 4;
    let end = good.len() - 4;
    let of_the_last = end - last + 1;
    let changes: Vec<(&str, usize, Changes, Why)> = vec![
        ("another name", 0, vec![(0, 1, b"T")], bad("something else than strokes")),
        ("another name's end", 0, vec![(6, 1, &[0])], bad("something else than strokes")),
        ("the version before", 7, vec![(7, 1, &[1])], Why::Unsupported("version 1, which has to be made again")),
        ("a later version", 7, vec![(7, 1, &[3])], Why::Unsupported("another version than 2")),
        ("a stroke more than announced", of_the_last, vec![(13, 1, &[2])], bad("more strokes than announced")),
        ("a stroke less than announced", end, vec![(13, 1, &[4])], bad("fewer strokes or corners than announced")),
        ("a corner more than announced", end - 4, vec![(17, 1, &[6])], bad("more corners than announced")),
        ("a corner less than announced", end, vec![(17, 1, &[8])], bad("fewer strokes or corners than announced")),
        ("a rank of 63 by what is added to 3", second, vec![(second, 1, &[60])], bad("no such rank")),
        ("a dash with a rank of 63 by what is added to 3", second, vec![(second, 1, &[124])], bad("no such rank")),
        // It is 259 less 256.
        ("a rank once around", second, vec![(second, 1, &[0x80, 0x02])], bad("no such rank")),
        ("a rank of four billion and three", second, vec![(second, 1, &[0xff, 0xff, 0xff, 0xff, 0x0f])], bad("no such rank")),
        ("a number in two bytes instead of one", HEAD, vec![(HEAD, 1, &[0x85, 0])], bad("a number in more bytes than it takes")),
        ("a number of 33 bits", stroke + 1, vec![(stroke + 1, 1, &[0xff, 0xff, 0xff, 0xff, 0x1f])], bad("a number of more than 32 bits")),
        ("a step of two billion", stroke + 2, vec![(stroke + 2, 1, &[0xfe, 0xff, 0xff, 0xff, 0x0f])], bad("a corner outside of its tile")),
        // 65,826 to the right is 290 again in 16 bits.
        ("a step once around", stroke + 4, vec![(stroke + 4, 2, &[0xc4, 0x84, 0x08])], bad("a corner outside of its tile")),
        ("a step back out of the tile", stroke + 2, vec![(stroke + 2, 1, &[1])], bad("a corner outside of its tile")),
        ("another byte after the end", good.len(), vec![(good.len(), 0, &[0])], bad("more after the end")),
    ];
    for (name, at, changes, why) in &changes {
        let mut file = good.clone();
        for (at, n, bytes) in changes {
            assert!(*n != bytes.len() || file[*at..at + n] != **bytes, "{name}: no change");
            file.splice(at..&(at + n), bytes.iter().copied());
        }
        // With a sum that fits, but where something is behind it.
        if *at < good.len() {
            file.truncate(file.len() - 4);
            file = sealed(file);
        }
        assert_eq!(strokes(&file, 1000), Err(Refused { at: *at, why: *why }), "{name}");
    }
    // Two billion strokes: those of the pieces behind it are taken for them, until one is none.
    let mut many = good[..good.len() - 4].to_vec();
    many.splice(HEAD..HEAD + 1, [0xff, 0xff, 0xff, 0xff, 0x0f]);
    let after = HEAD + 5 + (first - 1);
    assert_eq!(strokes(&sealed(many), 1000), Err(Refused { at: after, why: bad("a stroke of fewer than two corners") }));
    // Whatever is cut off, it is missed.
    for end in 0..good.len() {
        assert_eq!(strokes(&good[..end], 1000), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
}

/// A wrong bit is noticed, and if somebody makes the sum fit again, what is let in are still
/// strokes.
#[test]
fn e2e_damaged_strokes_are_refused() {
    let mut r = Random(8);
    let pieces = random_pieces(&mut r, 3);
    let good = file(3, &pieces);
    assert!(good.len() > 500, "{}", good.len());
    let mut file = good.clone();
    let mut other = 0;
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        let refused = strokes(&file, 1 << 20).expect_err("a wrong bit");
        assert!(refused.at <= file.len());
        let again = sealed(file[..file.len() - 4].to_vec());
        if let Ok(read) = strokes(&again, 1 << 20) {
            other += usize::from(pieces_of(&read) != pieces);
            // It is what is in the file now, written in the only way there is.
            assert_eq!(self::file(read.levels(), &pieces_of(&read)), again, "bit {bit}");
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    assert!(other > 1000, "one bit moves a corner: {other}");
    // Everything at random but the sum.
    for _ in 0..20_000 {
        let mut file = good[..good.len() - 4].to_vec();
        for _ in 0..1 + r.below(4) {
            let at = r.below(file.len() as u64) as usize;
            file[at] = r.next() as u8;
        }
        let _ = strokes(&sealed(file), 1 << 20);
    }
}

/// The memory that strokes take is reserved once, to the byte, if the caller allows it.
#[test]
fn e2e_memory_for_strokes_is_bounded_by_the_caller() {
    let measure = |file: &[u8], limit: usize| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        let read = strokes(file, limit);
        (read, all.allocs(), held.peak() as usize)
    };
    let pieces = example();
    let good = file(2, &pieces);
    // A stroke takes 8 bytes, a corner 4.
    let size = pieces.len() * size_of::<Piece>() + 3 * 8 + 7 * 4;
    let (read, times, peak) = measure(&good, size);
    assert_eq!(read.unwrap().size().bytes(), Some(size));
    assert_eq!((times, peak), (3, size), "three lists");
    let (read, times, peak) = measure(&good, size - 1);
    assert_eq!((read, times, peak), (Err(Refused { at: 9, why: Why::TooLarge }), 0, 0));
    // Nothing because a number asks for it.
    for (at, name) in [(9, "pieces"), (13, "strokes"), (17, "corners")] {
        let mut absurd = good.clone();
        absurd[at..at + 4].fill(0xff);
        let (read, times, _) = measure(&absurd, usize::MAX);
        assert_eq!((read, times), (Err(Refused { at: good.len(), why: Why::Truncated }), 0), "{name}");
        assert_eq!(measure(&absurd, 1 << 30).0, Err(Refused { at: 9, why: Why::TooLarge }), "{name}");
    }
}
