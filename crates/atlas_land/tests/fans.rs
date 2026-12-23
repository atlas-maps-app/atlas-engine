//! What a GPU counts with the fans of a tile is what the outlines in the tile say.
#![forbid(unsafe_code)]

use atlas_geo::cube::{Tile, from_face};
use atlas_geo::mosaic::{Builder, Corner, Cover, Mosaic, STEPS, Size};
use atlas_land::fans::{BEGINS, Fans, full, square_of, within, word};
use atlas_math::DVec3;
use std::collections::HashMap;

fn shipped() -> Mosaic {
    shipped_as("land")
}

fn shipped_as(name: &str) -> Mosaic {
    let file = std::fs::read(format!("{}/../../assets/{name}.mosaic", env!("CARGO_MANIFEST_DIR"))).unwrap();
    atlas_gate::mosaic(&file, 1 << 24).unwrap()
}

/// SplitMix64.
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
    /// A place that no line through whole steps meets often.
    fn place(&mut self) -> [f64; 2] {
        [0, 1].map(|_| self.below(u64::from(STEPS)) as f64 + 0.25 + self.below(1000) as f64 / 2000.0)
    }
}

fn corner(word: u32) -> Corner {
    [(word >> 16) as u16, (word & 0x7fff) as u16]
}

/// The edges that triangles go to: from every word to the next, unless a strip begins there.
fn edges(words: &[u32]) -> impl Iterator<Item = (Corner, Corner)> {
    words.windows(2).filter(|two| two[1] & BEGINS == 0).map(|two| (corner(two[0]), corner(two[1])))
}

/// How the triangles over a place count together, each from the middle of its square to an
/// edge.
fn counted(words: &[u32], shift: u32, [x, y]: [f64; 2]) -> i32 {
    let turn = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1]);
    let count = |edge: (Corner, Corner)| {
        let middle = square_of(edge, shift).map(|n| f64::from(n << shift) + 0.5 * f64::from(1 << shift));
        let (a, b) = (edge.0.map(f64::from), edge.1.map(f64::from));
        let turns = [turn(middle, a), turn(a, b), turn(b, middle)];
        i32::from(turns.iter().all(|t| *t > 0.0)) - i32::from(turns.iter().all(|t| *t < 0.0))
    };
    edges(words).map(count).sum()
}

/// Steps from a place to the nearest outline in a piece.
fn to_outline(mosaic: &Mosaic, i: usize, [x, y]: [f64; 2]) -> f64 {
    let mut nearest = f64::INFINITY;
    for two in mosaic.chains(i).flat_map(|chain| chain.windows(2)) {
        let [[ax, ay], [bx, by]] = [two[0], two[1]].map(|corner| corner.map(f64::from));
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        nearest = nearest.min((ax + t * dx - x).hypot(ay + t * dy - y));
    }
    nearest
}

/// On the last level no edge of an outline is longer than 45 steps, whose middle is 10 cm
/// under the ground. Where one is cut the new corner is on a whole step, up to 0.75 of one
/// beside the line. Both are in the document, and both are reached.
#[test]
fn no_edge_is_longer_than_it_may_be() {
    const LONGEST: f64 = 45.0;
    let land = shipped();
    let (mut longest, mut beside, mut fans) = (0.0f64, 0.0f64, Fans::default());
    let last = land.levels() - 1;
    let parts = land.pieces().iter().enumerate().filter(|(_, p)| p.tile.level == last && matches!(p.cover, Cover::Part { .. }));
    for (i, _) in parts {
        let mut words = Vec::new();
        fans.outline(&land, i, 10, LONGEST, usize::MAX, &mut words).unwrap();
        for (from, to) in edges(&words) {
            // Sides of squares are closed in one piece.
            if (0..2).any(|axis| from[axis] == to[axis] && from[axis] % 1024 == 0) {
                continue;
            }
            let [x, y] = [0, 1].map(|axis| f64::from(to[axis]) - f64::from(from[axis]));
            longest = longest.max(x.hypot(y));
            beside = beside.max(to_outline(&land, i, from.map(f64::from)));
        }
    }
    // (Both ends of a part of 45 steps may be moved to a whole one.)
    assert!((LONGEST - 1.0..=LONGEST + 2.0f64.sqrt()).contains(&longest), "{longest} steps");
    assert!((0.6..=0.75).contains(&beside), "{beside} of a step beside the line");
}

/// Compares fans with their outline at random places. Those next to the outline do not
/// count: where it is cut the new corner is on a whole step. Gives how many did.
fn check(mosaic: &Mosaic, i: usize, shift: u32, longest: f64, random: &mut Random, places: usize) -> usize {
    let mut words = Vec::new();
    Fans::default().outline(mosaic, i, shift, longest, usize::MAX, &mut words).unwrap();
    assert!(words.is_empty() || words[0] & BEGINS != 0);
    let mut judged = 0;
    for _ in 0..places {
        let place = random.place();
        let (fans, outline) = (counted(&words, shift, place), mosaic.winding(i, place));
        if fans != outline {
            let off = to_outline(mosaic, i, place);
            assert!(
                off < 0.75,
                "piece {i}, {:?}: {fans} instead of {outline} at {place:?}, {off} steps from an outline",
                mosaic.pieces()[i].tile
            );
        } else {
            judged += 1;
        }
    }
    judged
}

#[test]
fn e2e_fans_cover_the_land_of_every_tile() {
    let land = shipped();
    let mut random = Random(1);
    let (mut judged, mut all) = (0, 0);
    let parts: Vec<usize> = (0..land.pieces().len()).filter(|i| matches!(land.pieces()[*i].cover, Cover::Part { .. })).collect();
    for (n, &i) in parts.iter().enumerate() {
        // Every number of squares for some of them.
        let shift = 8 + (n % 5) as u32;
        judged += check(&land, i, shift, if n % 3 == 0 { 45.0 } else { f64::INFINITY }, &mut random, 40);
        all += 40;
    }
    assert!(parts.len() > 5000 && judged * 1000 > all * 995, "{judged} of {all} places in {} tiles", parts.len());
}

/// As `e2e_fans_cover_the_land_of_every_tile`, for what is on it.
#[test]
fn e2e_fans_cover_the_lakes_and_the_ice_of_every_tile() {
    let mut random = Random(6);
    for (name, least) in [("lakes", 2000), ("ice", 1000)] {
        let mosaic = shipped_as(name);
        let parts: Vec<usize> = (0..mosaic.pieces().len()).filter(|i| matches!(mosaic.pieces()[*i].cover, Cover::Part { .. })).collect();
        let mut judged = 0;
        for (n, &i) in parts.iter().enumerate() {
            judged += check(&mosaic, i, 8 + (n % 5) as u32, if n % 3 == 0 { 45.0 } else { f64::INFINITY }, &mut random, 40);
        }
        assert!(parts.len() > least && judged * 1000 > parts.len() * 40 * 995, "{name}: {judged} places in {} tiles", parts.len());
    }
}

/// Where the corners of a piece are: all of them, and no farther.
#[test]
fn corners_are_within_their_box() {
    assert_eq!(within(&[BEGINS | word([7, 9]), word([3, 4000]), word([4096, 12])]), [[3, 4096], [9, 4000]]);
    let ice = shipped_as("ice");
    let (mut fans, mut words, mut small) = (Fans::default(), Vec::new(), 0);
    let parts: Vec<usize> = (0..ice.pieces().len()).filter(|i| matches!(ice.pieces()[*i].cover, Cover::Part { .. })).collect();
    for &i in &parts {
        words.clear();
        fans.outline(&ice, i, 9, f64::INFINITY, usize::MAX, &mut words).unwrap();
        let sides = within(&words);
        for (axis, [from, to]) in sides.into_iter().enumerate() {
            let at = |word: &u32| corner(*word)[axis];
            assert_eq!((words.iter().map(at).min(), words.iter().map(at).max()), (Some(from), Some(to)));
        }
        small += usize::from(sides.iter().any(|[from, to]| to - from < STEPS / 2));
    }
    assert!(small * 3 > parts.len(), "a small part of the tile is all there is in {small} of {}", parts.len());
}

fn mosaic_of(corner: bool, chains: &[&[Corner]]) -> Mosaic {
    let mut builder =
        Builder::new(1, Size { pieces: 6, chains: chains.len(), corners: chains.iter().map(|chain| chain.len()).sum() }).unwrap();
    for chain in chains {
        chain.iter().for_each(|corner| builder.corner(*corner).unwrap());
        builder.end_chain().unwrap();
    }
    builder.end_piece(Cover::Part { corner }, false).unwrap();
    (0..5).for_each(|_| builder.end_piece(Cover::None, false).unwrap());
    builder.finish().unwrap()
}

/// Outlines that go through the corners of squares and along their sides, forth and back,
/// touch them, and lie on the border of the tile.
#[test]
fn outlines_may_run_along_the_sides_of_squares() {
    const T: u16 = STEPS;
    let shapes: [(bool, &[&[Corner]]); 12] = [
        // Four squares of 16, with their sides on those of others.
        (false, &[&[[1024, 1024], [3072, 1024], [3072, 3072], [1024, 3072], [1024, 1024]]]),
        // The same as a hole.
        (true, &[&[[1024, 1024], [1024, 3072], [3072, 3072], [3072, 1024], [1024, 1024]]]),
        // Diagonally through many corners.
        (false, &[&[[0, 0], [T, T]]]),
        (true, &[&[[T, T], [0, 0]]]),
        (false, &[&[[0, T], [T, 0]]]),
        // From the border along a line, a square up, back along the next line.
        (false, &[&[[0, 1024], [2048, 1024], [2048, 2048], [0, 2048]]]),
        // All of the tile, by outlines on its border, and the tile without its middle.
        (false, &[&[[0, 0], [T, 0], [T, T], [0, T], [0, 0]]]),
        (true, &[&[[2000, 2000], [2000, 2100], [2100, 2100], [2100, 2000], [2000, 2000]]]),
        // Along the border, with the area on the other side of it: nothing.
        (true, &[&[[0, 0], [0, T], [T, T], [T, 0], [0, 0]]]),
        // It touches the middle of a side, and a corner of squares.
        (false, &[&[[1100, 1100], [1536, 1024], [1900, 1200], [2048, 2048], [1500, 1700], [1100, 1100]]]),
        // Half of the tile, the outline on the line between.
        (true, &[&[[2048, 0], [2048, T]]]),
        (true, &[&[[T, 2048], [0, 2048]]]),
    ];
    let mut random = Random(2);
    for (n, (corner, chains)) in shapes.iter().enumerate() {
        let mosaic = mosaic_of(*corner, chains);
        for shift in 8..=12 {
            let judged = check(&mosaic, 0, shift, f64::INFINITY, &mut random, 2000);
            assert!(judged > 1980, "shape {n}, squares of {}: {judged}", 1 << shift);
        }
    }
}

/// Outlines that cross themselves and each other, lie over each other and turn both ways.
#[test]
fn any_outline_counts_as_often_as_it_goes_round() {
    let mut random = Random(3);
    let mut most = 0;
    for _ in 0..600 {
        let mut chains: Vec<Vec<Corner>> = Vec::new();
        // On a coarse grid now and then, so that corners and edges fall on each other.
        let grid = [1, 1, 64, 256][random.below(4) as usize];
        for _ in 0..1 + random.below(3) {
            let mut chain: Vec<Corner> = Vec::new();
            let n = 3 + random.below(6);
            while (chain.len() as u64) < n {
                let corner = [0, 1].map(|_| (random.below(u64::from(STEPS / grid) + 1) as u16) * grid);
                if chain.last() != Some(&corner) && (chain.len() as u64 + 1 < n || chain[0] != corner) {
                    chain.push(corner);
                }
            }
            chain.push(chain[0]);
            chains.push(chain);
        }
        // Through the tile, from its left side to its right one.
        if random.below(2) == 0 {
            chains.push(vec![
                [0, 1 + random.below(4000) as u16],
                [random.below(4096) as u16, random.below(4096) as u16],
                [STEPS, 1 + random.below(4000) as u16],
            ]);
        }
        let mosaic = mosaic_of(false, &chains.iter().map(Vec::as_slice).collect::<Vec<_>>());
        let mut words = Vec::new();
        let shift = 8 + random.below(5) as u32;
        Fans::default().outline(&mosaic, 0, shift, f64::INFINITY, usize::MAX, &mut words).unwrap();
        for _ in 0..100 {
            let place = random.place();
            let (fans, outline) = (counted(&words, shift, place), mosaic.winding(0, place));
            most = most.max(outline.abs());
            // What counts less than nothing is closed one step beside the side of a square.
            let beside = outline < 0 && place.iter().any(|at| (at + 1.0) % f64::from(1 << shift) < 2.0);
            assert!(
                fans == outline || beside || to_outline(&mosaic, 0, place) < 0.75,
                "{fans} instead of {outline} at {place:?} in {chains:?}"
            );
        }
    }
    assert!(most >= 3, "they lie over each other: {most}");
}

/// The sides of all triangles that have no other triangle on their other side in the tile,
/// and how often. Counts those that have one.
fn open_sides(words: &[u32], shift: u32, closed: &mut usize) -> Vec<(Corner, Corner, i32)> {
    let mut sides: HashMap<(Corner, Corner), i32> = HashMap::new();
    let mut squares: HashMap<[i32; 2], Vec<(Corner, Corner)>> = HashMap::new();
    for edge in edges(words) {
        squares.entry(square_of(edge, shift)).or_default().push(edge);
    }
    for (square, edges) in &squares {
        // The sides from the middle to an edge and back cancel each other where one edge
        // ends and the next begins.
        let mut open: HashMap<Corner, i32> = HashMap::new();
        for (from, to) in edges {
            *sides.entry((*from.min(to), *from.max(to))).or_default() += if from < to { 1 } else { -1 };
            *open.entry(*to).or_default() += 1;
            *open.entry(*from).or_default() -= 1;
        }
        assert!(open.values().all(|times| *times == 0), "what is in square {square:?} is not closed");
        *closed += open.len();
    }
    *closed += sides.values().filter(|times| **times == 0).count();
    sides.into_iter().filter(|(_, times)| *times != 0).map(|((from, to), times)| (from, to, times)).collect()
}

/// A tile and everything finer in it, down to the last level.
fn finer(tile: Tile, levels: u8, seen: &mut impl FnMut(Tile)) {
    seen(tile);
    if tile.level + 1 < levels {
        (0..4).for_each(|i| finer(tile.quarter(i), levels, seen));
    }
}

/// Two squares that meet close the outline along the side between them at the same
/// corners, one way and the other. So do two tiles, on one face or two. Flat triangles
/// leave no crack then, wherever their corners are moved to.
#[test]
fn nothing_is_open_between_squares_and_tiles() {
    let land = shipped();
    let mut fans = Fans::default();
    let mut words = Vec::new();
    // By level and place in space, in whole numbers: how often one way more than the other.
    let mut borders: HashMap<(u8, [[i32; 3]; 2]), i32> = HashMap::new();
    let (mut closed, shift) = (0, 9);
    let at = |tile: Tile, c: Corner| {
        let size = f64::from(STEPS) * f64::from(tile.level).exp2();
        let [x, y] = [(tile.x, c[0]), (tile.y, c[1])].map(|(n, at)| 2.0 * (f64::from(n) * f64::from(STEPS) + f64::from(at)) - size);
        let p = from_face(tile.face, DVec3::new(x, y, size));
        [p.x, p.y, p.z].map(|v| v as i32)
    };
    let mut add = |tile: Tile, sides: &[(Corner, Corner, i32)]| {
        for (from, to, times) in sides {
            let (from, to) = (at(tile, *from), at(tile, *to));
            *borders.entry((tile.level, [from.min(to), from.max(to)])).or_default() += if from < to { *times } else { -times };
        }
    };
    full(8, &mut words);
    let whole = open_sides(&words, 12, &mut closed);
    assert_eq!(whole.len(), 32);
    for (i, piece) in land.pieces().iter().enumerate() {
        match piece.cover {
            Cover::None => {}
            // Finer ones look the same, if there is an outline next to one or not.
            Cover::All if piece.quarters().is_none() => finer(piece.tile, land.levels(), &mut |tile| add(tile, &whole)),
            Cover::All => add(piece.tile, &whole),
            Cover::Part { .. } => {
                words.clear();
                fans.outline(&land, i, shift, f64::INFINITY, usize::MAX, &mut words).unwrap();
                let mut sides = open_sides(&words, shift, &mut closed);
                sides.retain(|(from, to, _)| {
                    let middle = [0, 1].map(|axis| (f64::from(from[axis]) + f64::from(to[axis])) * 0.5);
                    let border = [0, 1].iter().any(|axis| from[*axis] == to[*axis] && from[*axis] % STEPS == 0);
                    // One in sixteen of a million.
                    let judged = !border && (from[0] ^ to[1]) % 16 == 0;
                    assert!(!judged || to_outline(&land, i, middle) < 0.75, "piece {i}: {from:?} to {to:?} is on no outline");
                    border
                });
                add(piece.tile, &sides);
            }
        }
    }
    assert!(closed > 1_000_000, "{closed} sides in tiles");
    assert!(borders.len() > 100_000, "{} sides between tiles", borders.len());
    let mut open = 0;
    for ((level, [from, to]), times) in borders.iter().filter(|(_, times)| **times != 0) {
        // Only where the coast itself runs along the border, in the tile on one side of it.
        let on_coast = (0..8).any(|side| {
            let beside = |axis: usize| if side >> axis & 1 == 0 { -0.01 } else { 0.01 };
            let [x, y, z] = [0, 1, 2].map(|axis| f64::from(from[axis] + to[axis]) * 0.5 + beside(axis));
            let (i, place) = land.find(DVec3::new(x, y, z), *level);
            land.pieces()[i].tile.level == *level && to_outline(&land, i, place) < 0.75
        });
        assert!(on_coast, "level {level}: nothing is on the other side of {from:?} to {to:?}, {times} times");
        open += 1;
    }
    assert!(open > 0 && open * 100 < borders.len(), "{open} of {} on a coast", borders.len());
}

#[test]
fn a_whole_tile_is_one_fan() {
    let mut random = Random(4);
    for squares in [1, 2, 4, 8, 16] {
        let mut words = Vec::new();
        full(squares, &mut words);
        assert_eq!(words.len() as u32, 4 * squares + 1);
        for _ in 0..200 {
            assert_eq!(counted(&words, 12, random.place()), 1);
        }
    }
}

#[test]
fn a_limit_is_a_limit() {
    let land = shipped();
    let i = (0..land.pieces().len()).max_by_key(|i| land.chains(*i).map(<[_]>::len).sum::<usize>()).unwrap();
    let mut words = Vec::new();
    Fans::default().outline(&land, i, 8, f64::INFINITY, usize::MAX, &mut words).unwrap();
    let all = words.len();
    for most in [0, 10, all / 2, all - 1] {
        words.clear();
        assert_eq!(Fans::default().outline(&land, i, 8, f64::INFINITY, most, &mut words), None);
        assert!(words.len() < most + all / 8, "it stops soon: {} of {most}", words.len());
    }
    words.clear();
    assert_eq!(Fans::default().outline(&land, i, 8, f64::INFINITY, all, &mut words), Some(()));
}
