//! Lines, as the GPU gets them.
//!
//! A corner of a line is one word: 6 bits for the line's rank, and 13 for each of its steps in the
//! tile. A line goes from every corner to the next one, but not to the first one of a stroke. In a
//! tile the strokes stand in the order of their ranks. So those that can be seen from somewhere are
//! the first so many, and the rest is not drawn.

use atlas_geo::mosaic::Corner;
use atlas_geo::strokes::{LAST_RANK, Stroke};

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

/// Higher than every rank.
pub const END: u8 = u8::MAX;

pub fn word(rank: u32, [x, y]: Corner) -> u32 {
    rank << 26 | u32::from(x) << 13 | u32::from(y)
}

/// Appends the strokes of a tile. None of their edges gets longer than `longest` steps. Returns from
/// which step to which there are any, across and up. `None` if there would be more than `most` words.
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
                let t = f64::from(part) / parts;
                words.push(word(rank, [0, 1].map(|axis| (a[axis] + (b[axis] - a[axis]) * t).round() as u16)));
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
