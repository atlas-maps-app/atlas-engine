//! Lines, as the GPU gets them.
//!
//! A corner of a line is one word: 6 bits for the line's rank, and 13 for each of its steps in the
//! tile. A line goes from every corner to the next one, but not to the first one of a stroke. In a
//! tile the strokes stand in the order of their ranks. So those that can be seen from somewhere are
//! the first so many, and the rest is not drawn.

use alloc::vec::Vec;
use atlas_geo::mosaic::Corner;
use atlas_geo::strokes::{LAST_RANK, Stroke};
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// In place of a rank: the first corner of a stroke.
pub const BEGINS: u32 = 63;
const _: () = assert!((LAST_RANK as u32) < BEGINS);

/// Where in the words the strokes of a rank begin. A tile has one for each of its ranks, and one
/// more, [`END`], for where they end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Begin {
    pub rank: u8,
    pub at: u32,
}

/// So many steps before and behind the best place of a cut there may be a better one.
const AROUND: i32 = 8;

/// Higher than every rank.
pub const END: u8 = u8::MAX;

pub fn word(rank: u32, [x, y]: Corner) -> u32 {
    rank << 26 | u32::from(x) << 13 | u32::from(y)
}

/// Where an edge is cut that goes from `a` to `b`, so much of the way along it. A corner is on a
/// whole step, and the nearest one is up to 0.7 of a step beside the edge. But there are more of them
/// close by: of those up to eight steps before it or behind it this is the one that is the least
/// beside the edge, a fiftieth of a step for half of them.
fn cut([a, b]: [Corner; 2], t: f64) -> Corner {
    let (from, to) = (a.map(f64::from), b.map(f64::from));
    let way = [to[0] - from[0], to[1] - from[1]];
    let at = |steps: i32| {
        let t = t + f64::from(steps) / way[0].hypot(way[1]);
        [0, 1].map(|axis| (from[axis] + way[axis] * t).round())
    };
    // (In whole numbers, so nothing is rounded here. Of several that are as close it is the first.)
    let beside = |p: &[f64; 2]| ((p[0] - from[0]) * way[1] - (p[1] - from[1]) * way[0]).abs();
    let near = (0..=2 * AROUND).map(|i| at(if i % 2 == 0 { i / 2 } else { -(i / 2) - 1 }));
    near.min_by(|p, q| beside(p).total_cmp(&beside(q))).expect("one of many").map(|step| step as u16)
}

/// Appends the strokes of a tile. None of their edges gets longer than `longest` steps, but for what
/// it takes to end on a good place ([`cut`]). Returns from which step to which there are any, across
/// and up. `None` if there would be more than `most` words.
pub fn tile<'a>(
    strokes: impl Iterator<Item = Stroke<'a>>,
    longest: f64,
    most: usize,
    words: &mut Vec<u32>,
    begins: &mut Vec<Begin>,
) -> Option<[[u16; 2]; 2]> {
    let first = begins.len();
    let mut within = [[u16::MAX, 0]; 2];
    for stroke in strokes {
        let rank = u32::from(stroke.rank);
        if begins[first..].last().is_none_or(|before| before.rank != stroke.rank) {
            begins.push(Begin { rank: stroke.rank, at: words.len() as u32 });
        }
        for corner in stroke.corners {
            for (ends, at) in within.iter_mut().zip(corner) {
                *ends = [ends[0].min(*at), ends[1].max(*at)];
            }
        }
        words.push(word(BEGINS, stroke.corners[0]));
        for two in stroke.corners.windows(2) {
            let (a, b) = (two[0].map(f64::from), two[1].map(f64::from));
            let parts = ((b[0] - a[0]).hypot(b[1] - a[1]) / longest).ceil();
            for part in 1..parts as u32 {
                words.push(word(rank, cut([two[0], two[1]], f64::from(part) / parts)));
            }
            words.push(word(rank, two[1]));
            if words.len() > most {
                return None;
            }
        }
    }
    begins.push(Begin { rank: END, at: words.len() as u32 });
    Some(within)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strokes_become_words_in_the_order_of_their_ranks() {
        let strokes = [
            Stroke { rank: 8, corners: &[[0, 4096], [30, 4096], [30, 4000]] },
            Stroke { rank: 8, corners: &[[100, 7], [101, 8]] },
            Stroke { rank: 20, corners: &[[4096, 0], [3996, 0]] },
        ];
        let (mut words, mut begins) = (vec![5], vec![]);
        let within = tile(strokes.into_iter(), 40.0, 100, &mut words, &mut begins).unwrap();
        assert_eq!(within, [[0, 4096], [0, 4096]]);
        let begin = |rank, at| Begin { rank, at };
        assert_eq!(begins, [begin(8, 1), begin(20, 8), begin(END, 12)]);
        let taken_apart = |word: &u32| (word >> 26, word >> 13 & 0x1fff, word & 0x1fff);
        let words: Vec<_> = words[1..].iter().map(taken_apart).collect();
        let expected = [
            // An edge of 96 steps in three parts.
            [(63, 0, 4096), (8, 30, 4096), (8, 30, 4064), (8, 30, 4032), (8, 30, 4000)].as_slice(),
            &[(63, 100, 7), (8, 101, 8)],
            &[(63, 4096, 0), (20, 4063, 0), (20, 4029, 0), (20, 3996, 0)],
        ];
        assert_eq!(words, expected.concat());
    }

    /// Of an edge that is cut the parts stay on it, or as good as: the nearest whole step may be 0.7 of
    /// one beside it, and is a quarter of one for half of them.
    #[test]
    fn a_long_edge_is_cut_where_a_step_is_on_it() {
        let mut state = 7u32;
        let mut random = |below: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((u64::from(state) * u64::from(below)) >> 32) as u16
        };
        let mut beside = Vec::new();
        for _ in 0..2000 {
            let [a, b] = [(); 2].map(|()| [random(4097), random(4097)]);
            let stroke = Stroke { rank: 3, corners: &[a, b] };
            let (mut words, way) = (Vec::new(), [0, 1].map(|axis| f64::from(b[axis]) - f64::from(a[axis])));
            let long = way[0].hypot(way[1]);
            tile([stroke].into_iter(), 90.0, 1000, &mut words, &mut Vec::new()).unwrap();
            let corners: Vec<[f64; 2]> = words.iter().map(|word| [word >> 13 & 0x1fff, word & 0x1fff].map(f64::from)).collect();
            assert_eq!([corners[0], corners[corners.len() - 1]], [a, b].map(|end| end.map(f64::from)));
            for two in corners.windows(2) {
                let [x, y] = [0, 1].map(|axis| two[1][axis] - two[0][axis]);
                // On and on, and not much longer than asked for.
                assert!(x * way[0] + y * way[1] > 0.0 && x.hypot(y) < 90.0 + 2.0 * f64::from(AROUND) + 1.5, "{two:?} of {a:?} to {b:?}");
            }
            let side = |p: &[f64; 2]| ((p[0] - corners[0][0]) * way[1] - (p[1] - corners[0][1]) * way[0]).abs() / long;
            beside.extend(corners[1..corners.len() - 1].iter().map(side));
        }
        beside.sort_by(f64::total_cmp);
        let [half, most_of_them, all] = [0.5, 0.9, 1.0].map(|part| beside[(part * (beside.len() - 1) as f64) as usize]);
        assert!(
            beside.len() > 30_000 && half < 0.03 && most_of_them < 0.1 && all < 0.51,
            "{half} {most_of_them} {all} of {}",
            beside.len()
        );
    }

    #[test]
    fn a_tile_without_strokes_has_an_end_and_too_many_words_are_refused() {
        let (mut words, mut begins) = (vec![], vec![]);
        tile([].into_iter(), 40.0, 0, &mut words, &mut begins).unwrap();
        assert_eq!((words.len(), begins.as_slice()), (0, [Begin { rank: END, at: 0 }].as_slice()));
        let long = Stroke { rank: 0, corners: &[[0, 0], [4096, 0]] };
        // An edge of 100 parts has 101 corners.
        assert!(tile([long].into_iter(), 40.96, 100, &mut vec![], &mut vec![]).is_none());
        assert!(tile([long].into_iter(), 40.96, 101, &mut vec![], &mut vec![]).is_some());
    }
}
