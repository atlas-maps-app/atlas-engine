//! Merges small patches of ground with what is around them.

use atlas_geo::cover::{CELLS, CLASSES, UNKNOWN};

/// Patches of fewer cells than that are merged. Cells belong to one patch if they touch, be it at a corner.
pub const LEAST: usize = 8;

/// First what is smaller than 2 cells, then what is still smaller than 4, and so on. A small patch between two others can
/// grow by that and stay. The last step comes twice, for what had only patches around it that were too small as well.
const STEPS: [usize; 4] = [2, 4, LEAST, LEAST];

/// So many cells beyond a tile have to be known, with its hem, so that it does not matter who makes it. In a step a cell may go to another
/// class because of a patch that begins next to its own and is just large enough: that is `2 n - 2` cells away if patches of `n`
/// stay.
pub const MARGIN: usize = 1 + {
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

/// Merges the patches of a window that are too small. All of a step go at once, each to the class of the patches that stay which it has most sides
/// in common with (of two alike to the one with the lower number). So the order does not matter. Ground of which nothing is known
/// stays that, however little it is, and nothing is merged with it.
pub fn merged(cells: &mut [u8]) {
    let side = cells.len().isqrt();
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
                for other in around.into_iter().flatten() {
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

    /// The cells of the patch that this one is in, found by asking again and again who touches it.
    fn patch(cells: &[Vec<u8>], start: (usize, usize)) -> BTreeSet<(usize, usize)> {
        let mut patch = BTreeSet::from([start]);
        loop {
            let near = |(x, y): (usize, usize), (a, b): (usize, usize)| x.abs_diff(a) <= 1 && y.abs_diff(b) <= 1;
            let more: Vec<(usize, usize)> = patch
                .iter()
                .flat_map(|(x, y)| {
                    (y.saturating_sub(1)..y + 2).flat_map(move |b| (x.saturating_sub(1)..x + 2).map(move |a| ((*x, *y), (a, b))))
                })
                .filter(|(from, to)| near(*from, *to) && to.1 < cells.len() && to.0 < cells.len())
                .map(|(_, to)| to)
                .filter(|(a, b)| cells[*b][*a] == cells[start.1][start.0] && !patch.contains(&(*a, *b)))
                .collect();
            if more.is_empty() {
                return patch;
            }
            patch.extend(more);
        }
    }

    /// The same as [`merged`], cell by cell.
    fn slowly(mut cells: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        for least in [2, 4, 8, 8] {
            let side = cells.len();
            let places = || (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
            let stays: BTreeMap<(usize, usize), bool> =
                places().map(|(x, y)| ((x, y), cells[y][x] == 0 || patch(&cells, (x, y)).len() >= least)).collect();
            let mut after = cells.clone();
            for (x, y) in places().filter(|place| !stays[place]) {
                let mut sides = BTreeMap::<u8, i32>::new();
                for (a, b) in patch(&cells, (x, y)) {
                    for (c, d) in [(a.wrapping_sub(1), b), (a + 1, b), (a, b.wrapping_sub(1)), (a, b + 1)] {
                        if c < side && d < side && stays[&(c, d)] && cells[d][c] != 0 {
                            *sides.entry(cells[d][c]).or_default() += 1;
                        }
                    }
                }
                if let Some((class, _)) = sides.iter().max_by_key(|(class, count)| (**count, -i32::from(**class))) {
                    after[y][x] = *class;
                }
            }
            cells = after;
        }
        cells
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
            let mut cells = vec![vec![0u8; 24]; 24];
            for y in 0..24 {
                for x in 0..24 {
                    cells[y][x] = if random(&mut state) % 4 > 0 && x % 3 > 0 {
                        cells[y][x - 1]
                    } else if random(&mut state) % 3 > 0 && y % 4 > 0 {
                        cells[y - 1][x]
                    } else {
                        (random(&mut state) % kinds) as u8
                    };
                }
            }
            let mut fast = cells.concat();
            merged(&mut fast);
            let slow = slowly(cells.clone());
            assert!(fast == slow.concat(), "{kinds} classes");
            // Of two one is unknown ground: then nothing goes anywhere.
            assert_eq!(fast == cells.concat(), kinds == 2);
            // What is still too small has only small patches and unknown ground around it.
            left += (0..24 * 24).filter(|i| slow[i / 24][i % 24] != 0 && patch(&slow, (i % 24, i / 24)).len() < LEAST).count();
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
            // The middle with the margin around it, that is less one cell of the hem.
            let around = MARGIN - 1;
            let near = |i: usize, by: usize| [i % side, i / side].iter().all(|at| (MARGIN - by..MARGIN + 31 + by).contains(at));
            (0..side * side).filter(|i| near(*i, around)).for_each(|i| other[i] = cells[i]);
            merged(&mut cells);
            merged(&mut other);
            assert!((0..side * side).filter(|i| near(*i, 0)).all(|i| cells[i] == other[i]));
        }
    }
}
