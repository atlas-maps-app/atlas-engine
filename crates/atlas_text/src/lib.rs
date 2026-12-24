//! Letters: what a typeface says that they look like, and images of them that the GPU can draw in
//! every size.
//!
//! See `docs/parts/names.md`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod letters;

use alloc::vec::Vec;
pub use letters::{EDGE, Image, Letters, STEPS, UNITS};

/// A piece of an outline. It leaves one place in the direction of another one, and comes from there to
/// a third (a quadratic Bézier curve). Where it is straight, the one in the middle is the first.
///
/// Places are in half steps of the typeface's own grid: to the right from where the letter begins, and
/// up from the line that it stands on. In half steps because typefaces leave out the places that are
/// halfway between two others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Curve {
    pub from: [i16; 2],
    pub over: [i16; 2],
    pub to: [i16; 2],
}

/// A character as a typeface has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letter<'a> {
    pub character: char,
    /// So many half steps to the right the next one begins.
    pub advance: u32,
    /// Closed rings, one after the other. Each piece of one goes on where the one before it ended.
    /// There is ink where they go around a place more often in one direction than in the other: outer
    /// rings mostly go clockwise, and what is cut out of them the other way.
    pub outline: &'a [Curve],
}

/// Some of the letters of a typeface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typeface {
    em: u32,
    /// In the order of their characters: how far each goes, and where in the curves it ends.
    letters: Vec<(char, u32, u32)>,
    curves: Vec<Curve>,
}

impl Typeface {
    /// Of letters in the order of their characters, each with how far it goes and where in `curves` its
    /// outline ends. `em` is the size of the type, in half steps as everything else.
    ///
    /// `None` if a character is there twice or not in its place, if the outlines are not those of the
    /// letters, or if a ring is not closed.
    pub fn new(em: u32, letters: Vec<(char, u32, u32)>, curves: Vec<Curve>) -> Option<Self> {
        let in_order = letters.windows(2).all(|two| two[0].0 < two[1].0 && two[0].2 <= two[1].2);
        let all = letters.last().map_or(0, |last| last.2 as usize) == curves.len();
        let it = Self { em, letters, curves };
        (em > 0 && in_order && all && it.letters().all(|letter| is_closed(letter.outline))).then_some(it)
    }

    /// The size of the type: so many half steps are as much as a line of text is high.
    pub fn em(&self) -> u32 {
        self.em
    }

    pub fn letters(&self) -> impl ExactSizeIterator<Item = Letter<'_>> {
        (0..self.letters.len()).map(|i| self.at(i))
    }

    /// `None` if it is not one of them.
    pub fn letter(&self, character: char) -> Option<Letter<'_>> {
        self.letters.binary_search_by_key(&character, |letter| letter.0).ok().map(|i| self.at(i))
    }

    fn at(&self, i: usize) -> Letter<'_> {
        let (character, advance, end) = self.letters[i];
        let first = i.checked_sub(1).map_or(0, |before| self.letters[before].2);
        Letter { character, advance, outline: &self.curves[first as usize..end as usize] }
    }
}

/// Whether every ring ends where it began. (Another one begins where a piece does not go on.)
fn is_closed(outline: &[Curve]) -> bool {
    let Some(mut first) = outline.first().map(|curve| curve.from) else { return true };
    let mut last = first;
    for curve in outline {
        if curve.from != last {
            if last != first {
                return false;
            }
            first = curve.from;
        }
        last = curve.to;
    }
    last == first
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(from: [i16; 2], to: [i16; 2]) -> Curve {
        Curve { from, over: from, to }
    }

    #[test]
    fn a_typeface_has_closed_letters_in_their_order() {
        let (a, b, c, d) = ([0, 0], [0, 9], [9, 0], [2, 1]);
        let (one, other) = ([line(a, b), line(b, c), line(c, a)], [line(d, b), Curve { from: b, over: c, to: d }]);
        let both = [&one[..], &other[..]].concat();
        let made = |letters: &[(char, u32, u32)], curves: &[Curve]| Typeface::new(100, letters.to_vec(), curves.to_vec());
        let good = made(&[(' ', 20, 0), ('i', 30, 3), ('o', 40, 8), ('ö', 40, 8)], &[&one[..], &both[..]].concat()).unwrap();
        assert_eq!((good.em(), good.letters().len()), (100, 4));
        assert_eq!(good.letter('i'), Some(Letter { character: 'i', advance: 30, outline: &one }));
        assert_eq!(good.letter('o').unwrap().outline, both);
        assert_eq!([' ', 'ö'].map(|character| good.letter(character).unwrap().outline), [&[], &[]]);
        assert_eq!(good.letter('a'), None);
        assert!(good.letters().map(|letter| letter.character).eq(" ioö".chars()));
        assert!(made(&[], &[]).is_some());
        // Twice, not in order, ends that go back, more curves than letters have, and fewer.
        for letters in [&[('a', 1, 3), ('a', 1, 3)][..], &[('b', 1, 3), ('a', 1, 3)], &[('a', 1, 4), ('b', 1, 3)], &[('a', 1, 2)], &[]] {
            assert_eq!(made(letters, &one), None, "{letters:?}");
        }
        assert_eq!(made(&[('a', 1, 4)], &one), None);
        assert_eq!(Typeface::new(0, vec![], vec![]), None);
        // Rings that are not closed: alone, before another one, after one, and one that ends in the next letter.
        assert_eq!(made(&[('a', 1, 2)], &one[..2]), None);
        assert_eq!(made(&[('a', 1, 4)], &[&one[..2], &other[..]].concat()), None);
        assert_eq!(made(&[('a', 1, 4)], &[&one[..], &other[..1]].concat()), None);
        assert_eq!(made(&[('a', 1, 2), ('b', 1, 3)], &one), None);
    }
}
