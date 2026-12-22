//! Areas in tiles, out of files that are written here after the description of the format
//! (`crates/atlas_gate/src/mosaic.rs`), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, mosaic};
use atlas_geo::mosaic::{Corner, Cover, MAX_LEVELS, Mosaic, Piece, STEPS};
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

/// What is in a piece, whether it has quarters, and its chains.
type Content = (Cover, bool, Vec<Vec<Corner>>);

const PART: Cover = Cover::Part { corner: false };
const PART_CORNER: Cover = Cover::Part { corner: true };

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
    let chains = || pieces.iter().flat_map(|piece| &piece.2);
    let mut out = b"MOSAIC\0\x01".to_vec();
    out.push(levels);
    for n in [pieces.len(), chains().count(), chains().map(Vec::len).sum()] {
        out.extend((n as u32).to_le_bytes());
    }
    out
}

fn content((cover, finer, chains): &Content) -> Vec<u8> {
    let what = match cover {
        Cover::None => 0,
        Cover::All => 1,
        Cover::Part { corner: false } => 2,
        Cover::Part { corner: true } => 3,
    };
    let mut out = vec![if *finer { what + 4 } else { what }];
    if what > 1 {
        number(&mut out, chains.len() as u32);
    }
    for chain in chains {
        number(&mut out, chain.len() as u32);
        let mut last = [0; 2];
        for corner in chain {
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

/// A place on the border, so far from the lower left corner against the clock.
fn border(at: u64) -> Corner {
    let side = u64::from(STEPS);
    let on = (at % side) as u16;
    match at / side {
        0 => [on, 0],
        1 => [STEPS, on],
        2 => [STEPS - on, STEPS],
        _ => [0, STEPS - on],
    }
}

/// Outlines that take turns with each other round the border, and closed ones, with any
/// corners between.
fn part(r: &mut Random) -> (Cover, Vec<Vec<Corner>>) {
    let corner = r.below(2) == 1;
    let mut ends: Vec<u64> = (0..2 * r.below(6)).map(|_| 1 + r.below(4 * u64::from(STEPS))).collect();
    ends.sort_unstable();
    ends.dedup();
    ends.truncate(ends.len() & !1);
    // On the left of a chain is the area: where one begins it ends.
    let (mut begins, mut stops) = (Vec::new(), Vec::new());
    for (i, at) in ends.iter().enumerate() {
        if (i % 2 == 0) == corner { &mut begins } else { &mut stops }.push(border(at % (4 * u64::from(STEPS))));
    }
    let mut inside = |chain: &mut Vec<Corner>, n: u64| {
        for _ in 0..n {
            let corner = [0; 2].map(|_: u32| match r.below(20) {
                0 => 0,
                1 => STEPS,
                _ => r.below(u64::from(STEPS)) as u16,
            });
            if chain.last() != Some(&corner) {
                chain.push(corner);
            }
        }
    };
    let mut chains = Vec::new();
    while let Some(begin) = begins.pop() {
        let mut chain = vec![begin];
        let n = 1 + chains.len() as u64 * 7;
        inside(&mut chain, n);
        // In any order.
        let stop = stops.swap_remove(stops.len() / 2);
        if chain.last() == Some(&stop) || begin == stop {
            chain.push([1000, 1001]);
        }
        chain.push(stop);
        chains.push(chain);
    }
    while chains.is_empty() || chains.len() % 3 == 1 {
        let mut ring = vec![[500, 500], [600, 500]];
        inside(&mut ring, 5);
        if ring.last() != Some(&[501, 700]) {
            ring.push([501, 700]);
        }
        ring.push([500, 500]);
        chains.push(ring);
    }
    (Cover::Part { corner }, chains)
}

fn random_pieces(r: &mut Random, levels: u8) -> Vec<Content> {
    let mut pieces: Vec<Content> = Vec::new();
    let mut of_level = 6;
    for level in 0..levels {
        let mut next = 0;
        for _ in 0..of_level {
            let finer = level + 1 < levels && r.below(3) == 0;
            next += if finer { 4 } else { 0 };
            pieces.push(match r.below(4) {
                0 => (Cover::None, finer, vec![]),
                1 => (Cover::All, finer, vec![]),
                _ => {
                    let (cover, chains) = part(r);
                    (cover, finer, chains)
                }
            });
        }
        of_level = next;
    }
    pieces
}

fn pieces_of(mosaic: &Mosaic) -> Vec<Content> {
    let chains = |i| mosaic.chains(i).map(<[_]>::to_vec).collect();
    mosaic.pieces().iter().enumerate().map(|(i, piece)| (piece.cover, piece.quarters().is_some(), chains(i))).collect()
}

#[test]
fn e2e_a_mosaic_comes_out_as_it_went_in() {
    let mut r = Random(2026);
    let mut most = 0;
    for n in 0..500 {
        let levels = 1 + r.below(u64::from(MAX_LEVELS)) as u8;
        let pieces = random_pieces(&mut r, levels);
        let read = mosaic(&file(levels, &pieces), usize::MAX).unwrap_or_else(|refused| panic!("file {n}: {refused}"));
        assert_eq!(read.levels(), levels);
        assert_eq!(pieces_of(&read), pieces, "file {n}");
        most = most.max(pieces.len());
    }
    assert!(most > 50, "{most} pieces at most");
}

/// A face with quarters, the last of which has an outline to the last corner, and one with
/// an island.
fn example() -> Vec<Content> {
    let island = vec![[10, 10], [300, 10], [10, 300], [10, 10]];
    let across = vec![[0, 2000], [900, 2100], [STEPS, 2000]];
    let empty = || (Cover::None, false, vec![]);
    vec![
        (PART, true, vec![island]),
        (Cover::All, false, vec![]),
        empty(),
        empty(),
        empty(),
        empty(),
        empty(),
        empty(),
        empty(),
        (PART, false, vec![across]),
    ]
}

#[test]
fn e2e_every_broken_rule_of_a_mosaic_is_named() {
    let good = example();
    assert_eq!(pieces_of(&mosaic(&file(2, &good), 1000).unwrap()), good);
    const HEAD: usize = 21;
    let bad = Why::Malformed;
    let (inside, overlap) = (bad("a chain that ends inside of its tile"), bad("outlines that do not fit together"));
    // What the first piece and its island take up, and the last with the other outline.
    let [first, last] = [&good[0], &good[9]].map(|piece| content(piece).len());
    let refused = |levels, pieces: &[Content]| mosaic(&file(levels, pieces), 1000).unwrap_err();
    let with = |i: usize, piece: Content| {
        let mut pieces = good.clone();
        pieces[i] = piece;
        refused(2, &pieces)
    };
    // By what is said in the file.
    let island = |corners: &[Corner]| with(0, (PART, true, vec![corners.to_vec()]));
    let chain = HEAD + 2;
    assert_eq!(island(&[[10, 10], [300, 10], [10, 10]]), Refused { at: chain, why: bad("a closed chain of fewer than three corners") });
    assert_eq!(island(&[[10, 10]]), Refused { at: chain, why: bad("a chain of fewer than two corners") });
    assert_eq!(island(&[]), Refused { at: chain, why: bad("a chain of fewer than two corners") });
    assert_eq!(island(&[[10, 10], [300, 10], [10, 300]]), Refused { at: chain, why: inside });
    assert_eq!(island(&[[0, 10], [300, 10]]), Refused { at: chain, why: inside });
    assert_eq!(island(&[[1, 10], [0, 10]]), Refused { at: chain, why: inside });
    assert_eq!(island(&[[10, 10], [10, 10], [300, 10], [10, 10]]), Refused { at: chain + 3, why: bad("the same corner twice") });
    // 4097 steps are written in two bytes, 10 in one.
    assert_eq!(
        island(&[[10, 10], [STEPS + 1, 10], [10, 300], [10, 10]]),
        Refused { at: chain + 3, why: bad("a corner outside of its tile") }
    );
    assert_eq!(
        island(&[[10, 10], [300, 10], [10, STEPS + 1], [10, 10]]),
        Refused { at: chain + 6, why: bad("a corner outside of its tile") }
    );
    assert_eq!(with(0, (PART_CORNER, true, vec![vec![[0, 2000], [STEPS, 2000]]])), Refused { at: HEAD, why: overlap });
    assert_eq!(with(0, (PART, true, vec![])), Refused { at: HEAD, why: bad("a part without an outline") });
    assert_eq!(refused(1, &good), Refused { at: HEAD, why: bad("a finer piece than there are levels") });
    assert_eq!(refused(0, &good), Refused { at: 8, why: bad("no such number of levels") });
    assert_eq!(refused(MAX_LEVELS + 1, &good), Refused { at: 8, why: bad("no such number of levels") });
    assert_eq!(refused(2, &good[..5]), Refused { at: 8, why: bad("fewer pieces than faces") });
    assert_eq!(refused(2, &good[..6]), Refused { at: HEAD, why: bad("more pieces than announced") });
    // One piece too many: the reader is done before it.
    let mut more = good.clone();
    more.push((Cover::None, false, vec![]));
    assert_eq!(refused(2, &more), Refused { at: file(2, &good).len() - 4, why: bad("fewer pieces than announced") });

    // By the bytes: where, how many are there, and what instead.
    let good = file(2, &good);
    type Changes<'a> = Vec<(usize, usize, &'a [u8])>;
    let second = HEAD + first;
    let end = good.len() - 4;
    let changes: Vec<(&str, usize, Changes, Why)> = vec![
        ("another name", 0, vec![(0, 1, b"N")], bad("something else than a mosaic")),
        ("a longer name", 0, vec![(6, 1, b"S")], bad("something else than a mosaic")),
        ("another version", 7, vec![(7, 1, &[2])], Why::Unsupported("another version than 1")),
        ("a mark of 8", second, vec![(second, 1, &[9])], bad("a mark that means nothing")),
        ("a mark of 128", second, vec![(second, 1, &[129])], bad("a mark that means nothing")),
        ("a chain more than announced", end - last + 2, vec![(13, 1, &[1])], bad("more chains than announced")),
        ("a chain less than announced", end, vec![(13, 1, &[3])], bad("fewer chains or corners than announced")),
        ("a corner more than announced", end - 4, vec![(17, 1, &[6])], bad("more corners than announced")),
        ("a corner less than announced", end, vec![(17, 1, &[8])], bad("fewer chains or corners than announced")),
        ("a number in two bytes instead of one", chain - 1, vec![(chain - 1, 1, &[0x81, 0])], bad("a number in more bytes than it takes")),
        ("a number in five", chain, vec![(chain, 1, &[0x84, 0x80, 0x80, 0x80, 0])], bad("a number in more bytes than it takes")),
        ("a number of 33 bits", chain, vec![(chain, 1, &[0xff, 0xff, 0xff, 0xff, 0x1f])], bad("a number of more than 32 bits")),
        ("a number of 36 bits", chain, vec![(chain, 1, &[0xff, 0xff, 0xff, 0xff, 0xff, 0x01])], bad("a number of more than 32 bits")),
        // The next pieces are taken for them. The number has four bytes more than it had.
        (
            "four billion chains",
            second + 4,
            vec![(chain - 1, 1, &[0xff, 0xff, 0xff, 0xff, 0x0f])],
            bad("a chain of fewer than two corners"),
        ),
        ("a step of two billion", chain + 1, vec![(chain + 1, 1, &[0xfe, 0xff, 0xff, 0xff, 0x0f])], bad("a corner outside of its tile")),
        // 65,826 to the right is 290 again in 16 bits.
        ("a step once around", chain + 3, vec![(chain + 3, 2, &[0xc4, 0x84, 0x08])], bad("a corner outside of its tile")),
        ("a step back out of the tile", chain + 1, vec![(chain + 1, 1, &[1])], bad("a corner outside of its tile")),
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
        assert_eq!(mosaic(&file, 1000), Err(Refused { at: *at, why: *why }), "{name}");
    }
    // Whatever is cut off, it is missed.
    for end in 0..good.len() {
        assert_eq!(mosaic(&good[..end], 1000), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
}

/// A wrong bit is noticed, and if somebody makes the sum fit again, what is let in is still
/// a mosaic.
#[test]
fn e2e_a_damaged_mosaic_is_refused() {
    let mut r = Random(7);
    let pieces = random_pieces(&mut r, 3);
    let good = file(3, &pieces);
    assert!(good.len() > 500, "{}", good.len());
    let mut file = good.clone();
    let mut other = 0;
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        let refused = mosaic(&file, 1 << 20).expect_err("a wrong bit");
        assert!(refused.at <= file.len());
        let again = sealed(file[..file.len() - 4].to_vec());
        if let Ok(read) = mosaic(&again, 1 << 20) {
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
        let _ = mosaic(&sealed(file), 1 << 20);
    }
}

/// The memory that a mosaic takes is reserved once, to the byte, if the caller allows it.
#[test]
fn e2e_memory_for_a_mosaic_is_bounded_by_the_caller() {
    let measure = |file: &[u8], limit: usize| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        let read = mosaic(file, limit);
        (read, all.allocs(), held.peak() as usize)
    };
    let pieces = example();
    let good = file(2, &pieces);
    let size = pieces.len() * size_of::<Piece>() + 2 * 4 + 7 * 4;
    let (read, times, peak) = measure(&good, size);
    let read = read.unwrap();
    assert_eq!(read.size().bytes(), Some(size));
    // Three lists, and a short one to check borders with.
    assert_eq!((times, peak), (4, size + 4 * 8));
    let (read, times, peak) = measure(&good, size - 1);
    assert_eq!((read, times, peak), (Err(Refused { at: 9, why: Why::TooLarge }), 0, 0));
    // Nothing because a number asks for it.
    for (at, name) in [(9, "pieces"), (13, "chains"), (17, "corners")] {
        let mut absurd = good.clone();
        absurd[at..at + 4].fill(0xff);
        let (read, times, _) = measure(&absurd, usize::MAX);
        assert_eq!((read, times), (Err(Refused { at: good.len(), why: Why::Truncated }), 0), "{name}");
        assert_eq!(measure(&absurd, 1 << 30).0, Err(Refused { at: 9, why: Why::TooLarge }), "{name}");
    }
    // Checking a border needs a bounded amount, however many outlines end there: 300,000 are
    // without width.
    let strip = [vec![[0, 2000], [STEPS, 2000]], vec![[STEPS, 2000], [0, 2000]]];
    let many: Content = (PART, false, strip.iter().cycle().take(300_000).cloned().collect());
    let pieces = [vec![many], vec![(Cover::None, false, vec![]); 5]].concat();
    let (read, _, peak) = measure(&file(1, &pieces), usize::MAX);
    let size = read.unwrap().size().bytes().unwrap();
    assert!(peak <= size + (256 << 10), "{} more than it is large", peak - size);
}
