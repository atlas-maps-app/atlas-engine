//! Images of letters that say how far it is to the edge of the ink.

use alloc::vec::Vec;

/// So many samples are as far apart as the type is large (an em).
pub const STEPS: i32 = 40;
/// So many units are an em, in which distances between letters are given, and those to their edges.
pub const UNITS: i32 = 1024;
/// The sample on the edge of the ink. One more is a unit further inside, one less a unit further
/// outside. 0 stands for everything beyond that, 255 for everything deeper.
pub const EDGE: u8 = 168;

/// A letter as it is drawn: samples on a grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image<'a> {
    pub character: char,
    /// So many units to the right the next letter begins.
    pub advance: u16,
    /// Where the first sample is: steps to the right from where the letter begins, and up from the line
    /// that it stands on.
    pub from: [i8; 2],
    /// How many samples there are in a row, and how many rows.
    pub size: [u8; 2],
    /// Row by row, the lowest first.
    pub samples: &'a [u8],
}

/// Letters in the order of their characters.
///
/// The image of a space has no samples. That of any other letter has three rows and columns of them or
/// more, and the outermost are all 0: nothing of a letter reaches beyond its image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Letters {
    heads: Vec<Head>,
    samples: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Head {
    character: char,
    /// Where its samples end. They begin where those of the letter before end.
    end: u32,
    advance: u16,
    from: [i8; 2],
    size: [u8; 2],
}

impl Letters {
    /// None yet, with memory for so many, and for so many samples of all together.
    pub fn with_room(letters: usize, samples: usize) -> Self {
        Self { heads: Vec::with_capacity(letters), samples: Vec::with_capacity(samples) }
    }

    /// Memory for so many letters of so many samples. `None` if no number says how much.
    pub fn bytes(letters: usize, samples: usize) -> Option<usize> {
        letters.checked_mul(size_of::<Head>())?.checked_add(samples)
    }

    /// Adds one that comes after all others. What is refused it says why, and changes nothing.
    pub fn push(&mut self, letter: Image) -> Result<(), &'static str> {
        if self.heads.last().is_some_and(|last| last.character >= letter.character) {
            return Err("a letter that is there twice, or not in its place");
        }
        let [width, height] = letter.size.map(usize::from);
        let samples = letter.samples;
        if samples.len() != width * height || (!samples.is_empty() || width + height > 0) && width.min(height) < 3 {
            return Err("a letter of a size that it cannot have");
        }
        if samples.is_empty() != (letter.character == ' ') {
            return Err("a letter that nobody sees, or a space that one does");
        }
        if samples.is_empty() && letter.from != [0; 2] {
            return Err("a space whose first sample is somewhere");
        }
        let edge = |i: usize| i < width || i >= samples.len() - width || i % width == 0 || i % width == width - 1;
        if samples.iter().enumerate().any(|(i, sample)| *sample != 0 && edge(i)) {
            return Err("a letter that reaches beyond its image");
        }
        let end = u32::try_from(self.samples.len() + samples.len()).map_err(|_| "more than can be counted")?;
        self.samples.extend_from_slice(samples);
        self.heads.push(Head { character: letter.character, end, advance: letter.advance, from: letter.from, size: letter.size });
        Ok(())
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = Image<'_>> {
        (0..self.heads.len()).map(|i| self.at(i))
    }

    /// Which one a character is, or `None` if it is not one of them.
    pub fn find(&self, character: char) -> Option<usize> {
        self.heads.binary_search_by_key(&character, |head| head.character).ok()
    }

    /// Letter `i`. Panics if there is no such one.
    pub fn at(&self, i: usize) -> Image<'_> {
        let begin = i.checked_sub(1).map_or(0, |before| self.heads[before].end as usize);
        let Head { character, end, advance, from, size } = self.heads[i];
        Image { character, advance, from, size, samples: &self.samples[begin..end as usize] }
    }

    pub fn len(&self) -> usize {
        self.heads.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heads.is_empty()
    }

    /// Those of all letters, one after the other.
    pub fn samples(&self) -> &[u8] {
        &self.samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_keep_what_they_promise() {
        let dot = [0, 0, 0, 0, 9, 0, 0, 0, 0];
        let good = Image { character: 'b', advance: 300, from: [-1, 2], size: [3, 3], samples: &dot };
        let wide = [[0; 4], [0, 1, 2, 0], [0; 4]].concat();
        let all = [
            Image { character: ' ', advance: 266, from: [0, 0], size: [0, 0], samples: &[] },
            good,
            Image { character: 'ø', advance: 0, from: [i8::MIN, i8::MAX], size: [4, 3], samples: &wide },
        ];
        let mut letters = Letters::with_room(3, 21);
        assert!(letters.is_empty());
        for letter in all {
            assert_eq!(letters.push(letter), Ok(()));
        }
        assert!(letters.iter().eq(all) && letters.len() == 3);
        assert_eq!(letters.samples(), [&dot[..], &wide[..]].concat());
        assert_eq!([' ', 'b', 'ø', 'a', 'ý'].map(|c| letters.find(c)), [Some(0), Some(1), Some(2), None, None]);

        let last = Image { character: 'z', ..good };
        let mut letters = Letters::with_room(2, 18);
        letters.push(good).unwrap();
        for character in ['a', 'b'] {
            let why = letters.push(Image { character, ..good }).unwrap_err();
            assert_eq!(why, "a letter that is there twice, or not in its place");
        }
        let wrong = [([3, 3], 8), ([3, 3], 10), ([3, 2], 6), ([1, 9], 9), ([0, 0], 1), ([0, 3], 0), ([3, 0], 0), ([4, 3], 9)];
        for (size, count) in wrong {
            let why = letters.push(Image { size, samples: &[0; 10][..count], ..last }).unwrap_err();
            assert_eq!(why, "a letter of a size that it cannot have", "{size:?} {count}");
        }
        let nothing = Image { size: [0, 0], samples: &[], ..last };
        let space = Image { character: ' ', ..good };
        for (letters, wrong) in [(&mut letters, nothing), (&mut Letters::with_room(1, 9), space)] {
            assert_eq!(letters.push(wrong), Err("a letter that nobody sees, or a space that one does"), "{wrong:?}");
        }
        for from in [[1, 0], [0, -1]] {
            let refused = Letters::with_room(1, 0).push(Image { from, ..all[0] });
            assert_eq!(refused, Err("a space whose first sample is somewhere"), "{from:?}");
        }
        for i in (0..12).filter(|i| ![5, 6].contains(i)) {
            let mut samples = wide.clone();
            samples[i] = 1;
            let why = letters.push(Image { size: [4, 3], samples: &samples, ..last }).unwrap_err();
            assert_eq!(why, "a letter that reaches beyond its image", "{i}");
        }
        // What was refused has left nothing behind.
        assert_eq!((letters.len(), letters.samples().len()), (1, 9));
        assert_eq!(letters.push(last), Ok(()));
        assert_eq!(Letters::bytes(2, 100), Some(2 * 16 + 100));
        assert_eq!((Letters::bytes(usize::MAX, 0), Letters::bytes(1, usize::MAX)), (None, None));
    }
}
