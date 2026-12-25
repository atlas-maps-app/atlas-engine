//! Names of countries and towns in the picture: which ones, where, and how clearly each is to be seen.
//!
//! [`Names::new`] turns names ([`atlas_geo::names`]) and images of letters ([`Letters`]) into numbers for
//! the GPU's memory ([`Words`]) and a list of places. For every frame [`Names::emit`] chooses the names
//! that the picture has room for. This crate only describes the draws; `atlas_engine` executes them.
//!
//! How they are chosen: `choice.rs`. How they are drawn: `shaders/name.vert`, `shaders/name.frag` and
//! `docs/parts/names.md`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod choice;
pub mod shaders_gen;

use alloc::vec::Vec;
use atlas_geo::names::{Kind, LONGEST};
use atlas_geo::{WGS84_A, WGS84_B, geodetic_to_ecef};
use atlas_math::DVec3;
use atlas_text::{EDGE, Image, Letters, STEPS, UNITS};

/// The mark at the place of a town.
const DOT: char = '•';
/// So far behind it its name begins, in units more than it is wide.
const GAP: u16 = 192;
/// Half as high as capitals are, in units: the middle of a country's name is at its place.
const MIDDLE: f64 = 366.0;
/// Before the first letter of a name, and behind its last one.
const NONE: u32 = u32::MAX;
/// The most that there can be: 16 MiB, thirty times what ships.
pub const MAX_WORDS: usize = 4 << 20;
/// The most letters that a name consists of: as many as its text has bytes, and the mark.
pub const MAX_LETTERS: u32 = LONGEST as u32 + 1;

/// Letters and names, for the GPU's memory. The engine takes a copy; nothing else needs them.
///
/// First two numbers for each letter: where its samples begin, counted in bytes from the first word on,
/// and four numbers of a byte each: where its first sample is, across and up, in steps from where the
/// letter begins on the line that it stands on, and how many samples it has across and up. Then the
/// samples of all letters. Then the names: for each letter that is not a space, which one it is, and
/// from bit 16 on how far from the beginning of the name it begins, in units. Before every name and
/// behind the last one is [`NONE`].
pub struct Words {
    words: Vec<u32>,
    begin: u32,
    id: u64,
}

impl Words {
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// Where the names begin, with a [`NONE`]. From there on every word is that, or a letter.
    pub fn begin(&self) -> u32 {
        self.begin
    }

    /// A number that other names do not have.
    pub fn id(&self) -> u64 {
        self.id
    }
}

/// A name on the globe.
#[derive(Clone, Copy, Debug)]
struct Spot {
    /// Where, on the unit sphere (metres divided by the ellipsoid's semi-axes), or so far above it.
    at: DVec3,
    /// (To half a millimetre, and with that a name takes no more room than it did on the sphere.)
    above: f32,
    /// Its first letter in the words.
    first: u32,
    /// How many letters it has there.
    count: u8,
    /// From when on it is seen (`atlas_geo::strokes::seen_from`).
    rank: u8,
    /// On which rank what has the name fills a picture (`atlas_geo::names::Name::fills`).
    fills: u8,
    /// How long it is, in units.
    wide: u16,
    kind: Kind,
}

/// What there is to choose from, in the order in which it matters.
pub struct Names {
    spots: Vec<Spot>,
    /// The middle of the dot: how far it is from the beginning of a town's name, across and up, in units.
    dot: [f64; 2],
    id: u64,
    /// How far above the unit sphere the highest of them is.
    highest: f64,
}

impl Names {
    /// Says why if the names cannot be written with these letters.
    pub fn new(names: &atlas_geo::names::Names, letters: &Letters) -> Result<(Self, Words), &'static str> {
        let missing = "names with a letter that there is no image of";
        let heads = 2 * letters.len();
        // (One word is behind every name, and the mark before that of a town.)
        let towns = names.iter().filter(|name| name.kind == Kind::Town).count();
        let room = heads + letters.samples().len().div_ceil(4) + 1 + names.len() + towns + names.texts();
        if letters.len() > usize::from(u16::MAX) || room > MAX_WORDS {
            return Err("more names and letters than there is room for");
        }
        let mut words = Vec::with_capacity(room);
        let mut first = 4 * heads as u32;
        for letter in letters.iter() {
            let [left, below] = letter.from.map(|at| at as u8);
            words.extend([first, u32::from_le_bytes([left, below, letter.size[0], letter.size[1]])]);
            first += letter.samples.len() as u32;
        }
        let packed = letters.samples().chunks(4).map(|four| four.iter().rev().fold(0, |word, sample| word << 8 | u32::from(*sample)));
        words.extend(packed);
        let begins = words.len() as u32;
        words.push(NONE);

        let dot = middle(&letters.at(letters.find(DOT).ok_or(missing)?)).ok_or("a mark of which nothing is to be seen")?;
        let mut spots = Vec::with_capacity(names.len());
        for name in names.iter() {
            let begin = words.len();
            let mut wide = 0u16;
            let mut write = |character: char, gap: u16| {
                let letter = letters.find(character).ok_or(missing)?;
                // (Nothing is to be seen of a space.)
                if !letters.at(letter).samples.is_empty() {
                    words.push(letter as u32 | u32::from(wide) << 16);
                }
                let next = wide.checked_add(letters.at(letter).advance).and_then(|at| at.checked_add(gap));
                wide = next.ok_or("a name that is too long")?;
                Ok::<_, &'static str>(())
            };
            if name.kind == Kind::Town {
                write(DOT, GAP)?;
            }
            name.text.chars().try_for_each(|character| write(character, 0))?;
            let place = geodetic_to_ecef(name.place.geodetic(0.0));
            spots.push(Spot {
                at: place.mul_elem(DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B)),
                above: 0.0,
                first: begin as u32,
                count: (words.len() - begin) as u8,
                rank: name.rank,
                fills: name.fills,
                wide,
                kind: name.kind,
            });
            words.push(NONE);
        }
        let id = number(&words);
        Ok((Self { spots, dot, id, highest: 0.0 }, Words { words, begin: begins, id }))
    }

    /// Puts every name on the ground, once: `height` says how many metres that is over the ellipsoid at a place on it. Whoever has no such ground does
    /// without this, and then nothing is as if there were some.
    pub fn stand_on(&mut self, height: impl Fn(DVec3) -> f64) {
        let axes = DVec3::new(WGS84_A, WGS84_A, WGS84_B);
        let unit = DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B);
        self.highest = 0.0;
        for spot in &mut self.spots {
            let place = spot.at.normalize();
            let up = place.mul_elem(unit).normalize();
            spot.at = place + up.mul_elem(unit) * height(place.mul_elem(axes));
            spot.above = (spot.at.length() - 1.0) as f32;
            self.highest = self.highest.max(f64::from(spot.above));
        }
    }

    /// How many there are.
    pub fn len(&self) -> usize {
        self.spots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spots.is_empty()
    }
}

/// The middle of a letter's ink, across and up, in units: of its samples, each as heavy as it is deep.
/// `None` if there is no ink.
fn middle(letter: &Image) -> Option<[f64; 2]> {
    let wide = usize::from(letter.size[0]);
    let (mut sum, mut moment) = (0, [0; 2]);
    for (i, sample) in letter.samples.iter().enumerate() {
        let ink = i64::from(sample.saturating_sub(EDGE));
        sum += ink;
        moment[0] += ink * (i64::from(letter.from[0]) + (i % wide) as i64);
        moment[1] += ink * (i64::from(letter.from[1]) + (i / wide) as i64);
    }
    (sum > 0).then(|| moment.map(|moment| moment as f64 / sum as f64 * (f64::from(UNITS) / f64::from(STEPS))))
}

/// A number for what is in `words` (FNV-1a, but by whole words). Never 0.
fn number(words: &[u32]) -> u64 {
    let number = words.iter().fold(0xcbf2_9ce4_8422_2325u64, |number, word| (number ^ u64::from(*word)).wrapping_mul(0x100_0000_01b3));
    number.max(1)
}
