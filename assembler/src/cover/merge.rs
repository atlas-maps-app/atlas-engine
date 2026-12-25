//! Merges small patches of ground with what is around them.

use atlas_geo::cover::{CELLS, CLASSES, UNKNOWN};
use std::collections::HashMap;

/// Patches of fewer cells than that are merged. Cells belong to one patch if they touch, be it at a corner.
pub const LEAST: usize = 8;

/// First what is smaller than 2 cells, then what is still smaller than 4, and so on. A small patch between two others can
/// grow by that and stay. The last step comes twice, for what had only patches around it that were too small as well.
const STEPS: [usize; 4] = [2, 4, LEAST, LEAST];

/// So many cells beyond a tile have to be known, so that it does not matter who makes it. In a step a cell may go to another
/// class because of a patch that begins next to its own and is just large enough: that is `2 n - 2` cells away if patches of `n`
/// stay. No less will do: there is ground on which it takes all of them. (The tile's hem is not made here. It is what its neighbours have.)
pub const MARGIN: usize = {
    let (mut reach, mut i) = (0, 0);
    while i < STEPS.len() {
        reach += 2 * STEPS[i] - 2;
        i += 1;
    }
    reach
};
/// Cells along a side of a tile with all that.
pub const WINDOW: usize = CELLS + 2 * MARGIN;

/// What a cell belongs to: a patch that stays, or a small one with a number.
const STAYS: u32 = u32::MAX;
const NOT_SEEN: u32 = u32::MAX - 1;

/// What else touches a cell of a window than those around it there, and whether they have a side in common.
pub type Links = HashMap<usize, Vec<(usize, bool)>>;

/// Where a tile has a corner of the cube three faces meet, and in the place of a fourth its window has nothing. The cells of the two others that lie
/// along the edge between these touch each other, though in the window they are at right angles. `corners`: which of the tile's
/// are such, from the lower left on, row by row.
pub fn links(corners: [bool; 4]) -> Links {
    let mut links = Links::new();
    for corner in (0..4).filter(|corner| corners[*corner]) {
        // Across and up: the last cell of the tile, and the one that is so many cells beyond it.
        let is_high = [corner % 2 == 1, corner / 2 == 1];
        let last = is_high.map(|is_high| if is_high { MARGIN + CELLS - 1 } else { MARGIN });
        let beyond = |axis: usize, far: usize| if is_high[axis] { last[axis] + 1 + far } else { last[axis] - 1 - far };
        for one in 0..MARGIN {
            for other in one.saturating_sub(1)..(one + 2).min(MARGIN) {
                let (beside, above) = (last[1] * WINDOW + beyond(0, one), beyond(1, other) * WINDOW + last[0]);
                links.entry(beside).or_default().push((above, one == other));
                links.entry(above).or_default().push((beside, one == other));
            }
        }
    }
    links
}

/// Merges the patches of a window that are too small. All of a step go at once, each to the class of the patches that stay which it has most sides
/// in common with (of two alike to the one with the lower number). So the order does not matter. Ground of which nothing is known
/// stays that, however little it is, and nothing is merged with it.
pub fn merged(cells: &mut [u8], links: &Links) {
    let side = cells.len().isqrt();
    let linked = |at: usize| links.get(&at).into_iter().flatten().copied();
    let mut patch_of = vec![NOT_SEEN; cells.len()];
    let mut patch = Vec::new();
    for least in STEPS {
        patch_of.fill(NOT_SEEN);
        // The cells of all small patches, and where each patch ends among them.
        let (mut small, mut ends) = (Vec::new(), Vec::new());
        for start in 0..cells.len() {
            if patch_of[start] != NOT_SEEN {
                continue;
            }
            let number = ends.len() as u32;
            patch.clear();
            patch.push(start);
            patch_of[start] = number;
            let mut next = 0;
            while let Some(&at) = patch.get(next) {
                next += 1;
                let (x, y) = (at % side, at / side);
                for row in y.saturating_sub(1)..(y + 2).min(side) {
                    for column in x.saturating_sub(1)..(x + 2).min(side) {
                        let other = row * side + column;
                        if patch_of[other] == NOT_SEEN && cells[other] == cells[start] {
                            patch_of[other] = number;
                            patch.push(other);
                        }
                    }
                }
                for (other, _) in linked(at) {
                    if patch_of[other] == NOT_SEEN && cells[other] == cells[start] {
                        patch_of[other] = number;
                        patch.push(other);
                    }
                }
            }
            if patch.len() >= least || cells[start] == UNKNOWN {
                patch.iter().for_each(|at| patch_of[*at] = STAYS);
            } else {
                small.extend_from_slice(&patch);
                ends.push(small.len());
            }
        }
        // What each becomes, before any of them does.
        let mut start = 0;
        let mut become_: Vec<(core::ops::Range<usize>, u8)> = Vec::with_capacity(ends.len());
        for end in ends {
            let mut sides = [0u32; CLASSES as usize];
            for &at in &small[start..end] {
                let (x, y) = (at % side, at / side);
                let around = [
                    (x > 0).then(|| at - 1),
                    (x + 1 < side).then(|| at + 1),
                    (y > 0).then(|| at - side),
                    (y + 1 < side).then(|| at + side),
                ];
                let over_an_edge = linked(at).filter(|(_, is_beside)| *is_beside).map(|(other, _)| other);
                for other in around.into_iter().flatten().chain(over_an_edge) {
                    if patch_of[other] == STAYS && cells[other] != UNKNOWN {
                        sides[usize::from(cells[other])] += 1;
                    }
                }
            }
            let most = sides.iter().max().copied().unwrap_or(0);
            if let Some(class) = sides.iter().position(|count| *count == most).filter(|_| most > 0) {
                become_.push((start..end, class as u8));
            }
            start = end;
        }
        for (patch, class) in become_ {
            small[patch].iter().for_each(|at| cells[*at] = class);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// The cells that touch one, and whether they have a side in common with it.
    type Around<'a> = &'a dyn Fn(usize) -> Vec<(usize, bool)>;

    /// The cells of the patch that this one is in, found by asking again and again who touches it. Or some of them, if these are
    /// enough: then it stays.
    fn patch(cells: &[u8], around: Around<'_>, start: usize, enough: usize) -> BTreeSet<usize> {
        let mut patch = BTreeSet::from([start]);
        loop {
            let more: Vec<usize> = patch
                .iter()
                .flat_map(|at| around(*at))
                .map(|(other, _)| other)
                .filter(|other| cells[*other] == cells[start] && !patch.contains(other))
                .collect();
            if more.is_empty() || patch.len() >= enough {
                return patch;
            }
            patch.extend(more);
        }
    }

    /// The same as [`merged`], cell by cell.
    fn slowly(mut cells: Vec<u8>, around: Around<'_>) -> Vec<u8> {
        for least in [2, 4, 8, 8] {
            let stays: Vec<bool> = (0..cells.len()).map(|at| cells[at] == 0 || patch(&cells, around, at, least).len() >= least).collect();
            let mut after = cells.clone();
            for at in (0..cells.len()).filter(|at| !stays[*at]) {
                let mut sides = BTreeMap::<u8, i32>::new();
                for (other, is_beside) in patch(&cells, around, at, least).into_iter().flat_map(around) {
                    if is_beside && stays[other] && cells[other] != 0 {
                        *sides.entry(cells[other]).or_default() += 1;
                    }
                }
                if let Some((class, _)) = sides.iter().max_by_key(|(class, count)| (**count, -i32::from(**class))) {
                    after[at] = *class;
                }
            }
            cells = after;
        }
        cells
    }

    /// The steps to the eight cells around one.
    fn steps() -> impl Iterator<Item = [i64; 2]> {
        (-1..2).flat_map(|b| (-1..2).map(move |a| [a, b])).filter(|step| *step != [0, 0])
    }

    /// Those that touch a cell of a square.
    fn in_a_square(side: i64, at: usize) -> Vec<(usize, bool)> {
        let to = |[a, b]: [i64; 2]| {
            let [x, y] = [at as i64 % side + a, at as i64 / side + b];
            let is_there = [x, y].iter().all(|at| (0..side).contains(at));
            is_there.then_some(((y * side + x) as usize, a == 0 || b == 0))
        };
        steps().filter_map(to).collect()
    }

    fn random(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (*state ^ *state >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb) >> 31
    }

    #[test]
    fn small_patches_go_to_what_is_around_them() {
        let mut state = 7;
        let mut left = 0;
        for kinds in [2, 3, 5, 12, 3, 4] {
            // Coarse noise and fine noise, so that there are patches of every size.
            let mut cells = vec![0u8; 24 * 24];
            for y in 0..24 {
                for x in 0..24 {
                    cells[y * 24 + x] = if random(&mut state) % 4 > 0 && x % 3 > 0 {
                        cells[y * 24 + x - 1]
                    } else if random(&mut state) % 3 > 0 && y % 4 > 0 {
                        cells[(y - 1) * 24 + x]
                    } else {
                        (random(&mut state) % kinds) as u8
                    };
                }
            }
            let mut fast = cells.clone();
            merged(&mut fast, &Links::new());
            let around = |at: usize| in_a_square(24, at);
            let slow = slowly(cells.clone(), &around);
            assert!(fast == slow, "{kinds} classes");
            // Of two one is unknown ground: then nothing goes anywhere.
            assert_eq!(fast == cells, kinds == 2);
            // What is still too small has only small patches and unknown ground around it.
            left += (0..24 * 24).filter(|at| slow[*at] != 0 && patch(&slow, &around, *at, LEAST).len() < LEAST).count();
        }
        assert!(left < 60, "{left} of 3456 cells are in patches that are too small");
    }

    /// Cells that are farther away than the margin make no difference.
    #[test]
    fn who_makes_a_tile_does_not_matter() {
        let mut state = 3;
        let side = 2 * MARGIN + 31;
        for _ in 0..40 {
            // Long thin patches, which reach as far as patches can.
            let mut cells: Vec<u8> = Vec::new();
            for i in 0..side * side {
                let beside = if i % side > 0 { cells[i - 1] } else { 1 };
                cells.push(if random(&mut state) % 3 > 0 { beside } else { 1 + (random(&mut state) % 4) as u8 });
            }
            let mut other: Vec<u8> = cells.iter().map(|_| 1 + (random(&mut state) % 4) as u8).collect();
            let near = |i: usize, by: usize| [i % side, i / side].iter().all(|at| (MARGIN - by..MARGIN + 31 + by).contains(at));
            (0..side * side).filter(|i| near(*i, MARGIN)).for_each(|i| other[i] = cells[i]);
            merged(&mut cells, &Links::new());
            merged(&mut other, &Links::new());
            assert!((0..side * side).filter(|i| near(*i, 0)).all(|i| cells[i] == other[i]));
        }
    }

    /// And those that are as far away as that can make one. In unknown ground lies a line of cells, and what becomes of its first patch is
    /// decided at its other end: in the first step the lone 7 goes to the two 1, and not to the three 2. So these stay three, and in the
    /// second step the 6 go to the 3 beyond them, of which there are ten then. In the third the 5 go to these, and join them
    /// with the 3 behind. In the fourth the 4 go there. If the last cell is missing, the 7 goes to the 2, the 6 do, and no 3 gets to the 4.
    #[test]
    fn a_cell_can_hang_on_one_at_the_end_of_the_margin() {
        const LINE: &[u8; 37] = b"4444444333333355555553333333666222711";
        assert_eq!(MARGIN, LINE.len() - 1);
        for around in [MARGIN, MARGIN + 9] {
            let side = 2 * around + 1;
            for step in [1, -1, side as isize, -(side as isize)] {
                let first = |cells: usize| {
                    let mut ground = vec![UNKNOWN; side * side];
                    let start = side * side / 2;
                    (0..cells).for_each(|i| ground[start.wrapping_add_signed(step * i as isize)] = LINE[i] - b'0');
                    merged(&mut ground, &Links::new());
                    ground[start]
                };
                assert_eq!([first(LINE.len()), first(LINE.len() - 1)], [3, 4], "{around} cells around it, in steps of {step}");
            }
        }
    }

    /// Three squares around a corner of the cube, as they are: the cells of each are counted from its edges with the next one and with the
    /// one before it. Merged slowly so, and in a window that has a tile's four corners like that, what is beside the corner comes to the same.
    #[test]
    fn patches_go_round_a_corner_of_the_cube() {
        // So many cells of the tile are looked at, both ways, and so many are there.
        const LOOKED: i64 = 8;
        const SIDE: i64 = LOOKED + MARGIN as i64;
        let index = |face: i64, i: i64, j: i64| ((face * SIDE + j) * SIDE + i) as usize;
        let around = |at: usize| -> Vec<(usize, bool)> {
            let at = at as i64;
            let (face, i, j) = (at / SIDE / SIDE, at % SIDE, at / SIDE % SIDE);
            let to = |[a, b]: [i64; 2]| {
                let (face, i, j) = match (i + a, j + b) {
                    (i, j) if i >= SIDE || j >= SIDE || (i < 0 && j < 0) => return None,
                    // (Along the edge the same, and from it the first one there.)
                    (i, j) if i < 0 => ((face + 1) % 3, j, 0),
                    (i, j) if j < 0 => ((face + 2) % 3, 0, i),
                    (i, j) => (face, i, j),
                };
                Some((index(face, i, j), a == 0 || b == 0))
            };
            steps().filter_map(to).collect()
        };
        let mut state = 11;
        let mut without = 0;
        for _ in 0..12 {
            let mut window = vec![UNKNOWN; WINDOW * WINDOW];
            // Of the window: the place of a cell that is so many from a corner of the tile, across and up, and beyond it below 0.
            let place = |corner: usize, [across, up]: [i64; 2]| {
                let on = |is_high: bool, at: i64| if is_high { (MARGIN + CELLS) as i64 - 1 - at } else { MARGIN as i64 + at };
                (on(corner / 2 == 1, up) * WINDOW as i64 + on(corner % 2 == 1, across)) as usize
            };
            let mut right = Vec::new();
            for corner in 0..4 {
                let mut cells: Vec<u8> = Vec::new();
                for i in 0..3 * SIDE * SIDE {
                    let beside = if i % SIDE > 0 { cells[i as usize - 1] } else { 1 };
                    cells.push(if random(&mut state) % 2 > 0 { beside } else { 1 + (random(&mut state) % 4) as u8 });
                }
                // The tile is the first of them. As far as the window goes the second one lies to the side, and the last one above.
                for (i, j) in (0..SIDE).flat_map(|j| (0..SIDE).map(move |i| (i, j))) {
                    window[place(corner, [i, j])] = cells[index(0, i, j)];
                    if j < MARGIN as i64 {
                        window[place(corner, [-1 - j, i])] = cells[index(1, i, j)];
                        window[place(corner, [i, -1 - j])] = cells[index(2, j, i)];
                    }
                }
                let slow = slowly(cells, &around);
                right.extend(
                    (0..LOOKED * LOOKED).map(|i| (place(corner, [i % LOOKED, i / LOOKED]), slow[index(0, i % LOOKED, i / LOOKED)])),
                );
            }
            let mut other = window.clone();
            merged(&mut window, &links([true; 4]));
            assert!(right.iter().all(|(at, class)| window[*at] == *class));
            merged(&mut other, &Links::new());
            without += right.iter().filter(|(at, class)| other[*at] != *class).count();
        }
        assert!(without > 10, "only {without} cells hang on what goes round a corner");
    }
}
