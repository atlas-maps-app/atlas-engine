//! Lists of words that are as long as they like, in memory of which none ever moves.
//!
//! What blocks have for those below them differs a thousandfold, so there is no size that is right for
//! each. Here a list takes as many parts of the same size as it needs, wherever they are: each part
//! knows the next one.

use alloc::{vec, vec::Vec};
use atlas_geo::mosaic::Corner;
use core::ops::Range;

/// So many words are in a part.
const PART: usize = 1024;

pub struct Parts {
    words: Vec<Corner>,
    /// Of every part the one that follows, in a list or among those that are in none.
    next: Vec<u32>,
    /// The first of those that are in none.
    first: u32,
    /// How many of these nobody has been promised.
    free: u32,
}

impl Parts {
    /// So many parts does a list of so many words take.
    pub fn of(words: u32) -> u32 {
        words.div_ceil(PART as u32)
    }

    /// How many parts there are in so many words, all of them full.
    fn within(words: u32) -> u32 {
        words / PART as u32
    }

    /// Whether a list has room in so many words.
    pub fn has_room(words: u32, list: u32) -> bool {
        Self::of(list) <= Self::within(words)
    }

    pub fn memory(words: u32) -> u64 {
        (PART * size_of::<Corner>() + size_of::<u32>()) as u64 * u64::from(Self::within(words))
    }

    pub fn new(words: u32) -> Self {
        let n = Self::within(words);
        Self { words: vec![[0; 2]; n as usize * PART], next: (1..n + 1).collect(), first: 0, free: n }
    }

    pub fn free(&self) -> u32 {
        self.free
    }

    /// Keeps room for a list of so many words that comes later.
    pub fn promise(&mut self, words: u32) {
        self.free -= Self::of(words);
    }

    /// Puts a list where it was promised room. Where it begins comes back.
    pub fn put(&mut self, list: &[Corner]) -> u32 {
        let first = self.first;
        for words in list.chunks(PART) {
            self.words[self.first as usize * PART..][..words.len()].copy_from_slice(words);
            self.first = self.next[self.first as usize];
        }
        first
    }

    /// Some of the words of a list go to the end of another.
    pub fn read(&self, first: u32, range: Range<usize>, to: &mut Vec<Corner>) {
        let (mut part, mut at) = (first, range.start % PART);
        for _ in 0..range.start / PART {
            part = self.next[part as usize];
        }
        let mut left = range.len();
        while left > 0 {
            let n = left.min(PART - at);
            to.extend_from_slice(&self.words[part as usize * PART + at..][..n]);
            (part, at, left) = (self.next[part as usize], 0, left - n);
        }
    }

    /// The room of a list of so many words is free again. It began at `first`, if it ever came.
    pub fn take_back(&mut self, first: Option<u32>, words: u32) {
        let n = Self::of(words);
        self.free += n;
        let Some(first) = first.filter(|_| n > 0) else { return };
        let mut last = first;
        for _ in 1..n {
            last = self.next[last as usize];
        }
        self.next[last as usize] = self.first;
        self.first = first;
    }
}
