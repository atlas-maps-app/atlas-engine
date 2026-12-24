//! Names of places: what is called how, where that is, and from how far away and how long it is seen.

use crate::Place;
use crate::strokes::LAST_RANK;
use alloc::{string::String, vec::Vec};

/// What has the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A country, or another part of the Earth with a name of its own. Its place is somewhere in the
    /// middle of it.
    Country,
    /// An ocean, a sea, or a part of one with a name of its own. Its place is where there is most room.
    Sea,
    /// A town, or whatever else is a single spot on a map.
    Town,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name<'a> {
    pub kind: Kind,
    /// From when on it is seen, as with lines: [`crate::strokes::seen_from`].
    pub rank: u8,
    /// On which rank what has the name is as wide as [`PICTURE`] pixels. A picture of so many has nothing
    /// but a part of it then, and its name no longer. A spot never fills a picture: [`u8::MAX`].
    pub fills: u8,
    pub place: Place,
    pub text: &'a str,
}

/// How many pixels wide the picture is that [`Name::fills`] is about.
pub const PICTURE: f64 = 1024.0;

/// How large the type is in which the name of a sea is written, in pixels, by the rank from which on it is
/// seen: oceans are larger than bays. (Who chooses that rank has to know it, and so has who draws.)
pub fn type_of_sea(rank: u8) -> f64 {
    match rank {
        0..=8 => 18.0,
        9..=18 => 15.0,
        _ => 13.0,
    }
}

/// The longest name, in bytes.
pub const LONGEST: usize = 63;

/// Names in the order in which they matter. None begins to be seen later than one that is behind it.
///
/// Each has 1 to [`LONGEST`] bytes of text: letters and signs, with single spaces between them, not before
/// or behind them. (Marks that nobody sees, as that for writing to the right, are not looked for: there is
/// no letter to write them with, see `atlas_text::Letters`.) And each is seen before it fills a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    heads: Vec<Head>,
    texts: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Head {
    place: Place,
    /// Where its text ends. It begins where that of the name before ends.
    end: u32,
    rank: u8,
    fills: u8,
    kind: Kind,
}

impl Names {
    /// None yet, with memory for so many, and for so many bytes of all their texts together.
    pub fn with_room(names: usize, bytes: usize) -> Self {
        Self { heads: Vec::with_capacity(names), texts: String::with_capacity(bytes) }
    }

    /// Memory for so many names of so many bytes. `None` if no number says how much.
    pub fn bytes(names: usize, texts: usize) -> Option<usize> {
        names.checked_mul(size_of::<Head>())?.checked_add(texts)
    }

    /// Adds one that matters no more than all others. What is refused it says why, and changes nothing.
    pub fn push(&mut self, name: Name) -> Result<(), &'static str> {
        if name.rank > LAST_RANK {
            return Err("a name of a rank beyond the last one");
        }
        if self.heads.last().is_some_and(|last| last.rank > name.rank) {
            return Err("a name that is seen before one that matters more");
        }
        if name.fills <= name.rank {
            return Err("a name that is gone before it is seen");
        }
        if name.text.is_empty() || name.text.len() > LONGEST {
            return Err("a name without text, or with too much");
        }
        // (Every kind of space but one is a surprise, and what is written from right to left is out of
        // reach anyway, as no letter has another form at the end of a word here.)
        if name.text.chars().any(|c| c.is_control() || c != ' ' && c.is_whitespace()) || name.text.split(' ').any(str::is_empty) {
            return Err("a name with more than letters and single spaces");
        }
        self.texts.push_str(name.text);
        let Ok(end) = u32::try_from(self.texts.len()) else {
            self.texts.truncate(self.texts.len() - name.text.len());
            return Err("more than can be counted");
        };
        self.heads.push(Head { place: name.place, end, rank: name.rank, fills: name.fills, kind: name.kind });
        Ok(())
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = Name<'_>> {
        let mut begin = 0;
        self.heads.iter().map(move |head| {
            let text = &self.texts[begin..head.end as usize];
            begin = head.end as usize;
            Name { kind: head.kind, rank: head.rank, fills: head.fills, place: head.place, text }
        })
    }

    pub fn len(&self) -> usize {
        self.heads.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heads.is_empty()
    }

    /// Bytes of all texts together.
    pub fn texts(&self) -> usize {
        self.texts.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_what_they_promise() {
        let place = Place::new(1, 2).unwrap();
        let name = |rank: u8, text: &'static str| Name { kind: Kind::Town, rank, fills: u8::MAX, place, text };
        let mut names = Names::with_room(3, 30);
        assert!(names.is_empty());
        let country = Name { kind: Kind::Country, fills: 8, ..name(7, "Côte d’Ivoire") };
        let good = [country, name(7, "St. John's"), name(LAST_RANK, "Å")];
        for one in good {
            assert_eq!(names.push(one), Ok(()));
        }
        // (Half as many letters, if each has two bytes.)
        let (long, accents) = ("x".repeat(LONGEST + 1), "é".repeat(LONGEST / 2 + 1));
        let wrong = [
            (LAST_RANK + 1, "Oslo", "a name of a rank beyond the last one"),
            (LAST_RANK - 1, "Oslo", "a name that is seen before one that matters more"),
            (LAST_RANK, "", "a name without text, or with too much"),
            (LAST_RANK, &long, "a name without text, or with too much"),
            (LAST_RANK, &accents, "a name without text, or with too much"),
        ];
        for (rank, text, why) in wrong {
            assert_eq!(names.push(Name { text, ..name(rank, "") }), Err(why), "{text:?}");
        }
        for text in [" Oslo", "Oslo ", "New  York", " ", "a\nb", "a\u{a0}b", "a\u{85}", "\0", "a\u{2003}b"] {
            assert_eq!(names.push(name(LAST_RANK, text)), Err("a name with more than letters and single spaces"), "{text:?}");
        }
        for fills in [0, LAST_RANK - 1, LAST_RANK] {
            assert_eq!(names.push(Name { fills, ..name(LAST_RANK, "Oslo") }), Err("a name that is gone before it is seen"), "{fills}");
        }
        assert_eq!(names.push(Name { text: &long[..LONGEST], ..name(LAST_RANK, "") }), Ok(()));
        // What was refused has left nothing behind.
        assert!(names.iter().take(3).eq(good));
        assert_eq!((names.len(), names.texts()), (4, "Côte d’IvoireSt. John'sÅ".len() + LONGEST));
        assert_eq!(names.iter().last().unwrap().text, &long[..LONGEST]);
        assert_eq!(Names::bytes(4, 100), Some(4 * 16 + 100));
        assert_eq!((Names::bytes(usize::MAX, 0), Names::bytes(1, usize::MAX)), (None, None));
    }
}
