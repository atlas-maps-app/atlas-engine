//! Names for the tests, and what a picture with them has to look like.
//!
//! Where a name has to be follows from the place that it belongs to, by the projection of
//! [`crate::reference`], and how it looks from its text and what the letters say, in `f64`: every pixel
//! asks every letter of a name. Nothing here knows of the engine's words, pieces or push constants. Only
//! which names there are, and how clearly each is to be seen, is taken from the frame ([`Named::seen`]):
//! whether that is right is another question (`tests/names_chosen.rs`).

use crate::reference::project;
use crate::source;
use atlas_engine::{Engine, PixelLayout};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::names::{Kind, Name};
use atlas_geo::{Place, geodetic_to_ecef};
use atlas_math::f16_to_f32;
use atlas_names::Words;
use atlas_text::{EDGE, Letters, STEPS, UNITS};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The mark at the place of a town, and how much further than it is wide its name begins, in units.
const DOT: char = '•';
const GAP: f64 = 192.0;
/// Half as high as capitals are: the name of a country or a sea has its middle there.
const HALF_HIGH: f64 = 366.0;
/// How far the halo goes, in pixels of an ordinary screen, and how much it hides.
const HALO: f64 = 1.5;
const HIDES: f64 = 0.72;

/// The files of the names and of the letters that ship.
pub fn shipped_name_files() -> [PathBuf; 2] {
    ["places.names", "open_sans.letters"].map(|file| source::root().join("assets").join(file))
}

/// How large a name's type is, in pixels of an ordinary screen.
pub fn size_of(name: &Name) -> f64 {
    match (name.kind, name.rank) {
        (Kind::Country, _) => 17.0,
        (Kind::Sea, 0..=8) => 18.0,
        (Kind::Sea, 9..=18) => 15.0,
        (Kind::Sea, _) => 13.0,
        (Kind::Town, 0..=16) => 15.0,
        (Kind::Town, _) => 13.0,
    }
}

/// How far to the right a name leans, for as much up.
pub fn lean_of(name: &Name) -> f64 {
    if name.kind == Kind::Sea { 0.2 } else { 0.0 }
}

/// Names in all the forms they take on their way to the GPU.
pub struct Named {
    pub names: atlas_geo::names::Names,
    pub letters: Letters,
    pub chosen: atlas_names::Names,
    pub words: Words,
    /// Which name begins with this one of the words.
    firsts: HashMap<u32, usize>,
    /// The middle of the dot, to the right of where it begins and up, in units.
    dot: [f64; 2],
}

/// A letter of a name, or its dot: which one, and how far to the right it begins, in units.
type Set = (usize, f64);

/// A name in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// Which one, of [`Named::names`].
    pub which: usize,
    /// How clearly: from 0 to 1.
    pub clear: f64,
}

impl Named {
    pub fn new(names: atlas_geo::names::Names, letters: Letters) -> Self {
        let (chosen, words) = atlas_names::Names::new(&names, &letters).expect("names that can be drawn");
        // Behind the words that come before all names each name has one for every letter that there is
        // something to be seen of, and one more.
        let mut first = words.begin() + 1;
        let mut firsts = HashMap::new();
        for (which, name) in names.iter().enumerate() {
            firsts.insert(first, which);
            let dot = u32::from(name.kind == Kind::Town);
            first += name.text.chars().filter(|c| *c != ' ').count() as u32 + dot + 1;
        }
        let mut named = Self { names, letters, chosen, words, firsts, dot: [0.0; 2] };
        named.dot = named.middle_of(DOT);
        named
    }

    /// Those that ship, read as an application reads them.
    pub fn shipped() -> &'static Self {
        static NAMED: OnceLock<Named> = OnceLock::new();
        NAMED.get_or_init(|| {
            let [names, letters] =
                shipped_name_files().map(|file| std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display())));
            Self::new(atlas_gate::names(&names, 1 << 20).expect("names"), atlas_gate::letters(&letters, 1 << 20).expect("letters"))
        })
    }

    /// Gives an engine the names that ship if `features` have names, as the program does. Returns what a
    /// frame needs of them.
    pub fn given(engine: &mut Engine, features: Features) -> Option<&'static atlas_names::Names> {
        let named = features.contains(Features::NAMES).then(Self::shipped)?;
        engine.set_names(Some(&named.words)).expect("names for the engine");
        Some(&named.chosen)
    }

    pub fn at(&self, which: usize) -> Name<'_> {
        self.names.iter().nth(which).expect("one of the names")
    }

    /// The names of a frame, in its order.
    pub fn seen(&self, frame: &Frame) -> Vec<Seen> {
        let which = |first: u32| *self.firsts.get(&first).unwrap_or_else(|| panic!("no name begins at {first}"));
        frame.drawn_names().iter().map(|name| Seen { which: which(name.first), clear: f64::from(f32::from_bits(name.push[4])) }).collect()
    }

    /// The letters of a name, and how wide it is. (Its spaces are letters of which nothing is to be seen.)
    pub fn set(&self, name: &Name) -> (Vec<Set>, f64) {
        let mut at = 0.0;
        let mut put = |character: char, gap: f64| {
            let letter = self.letters.find(character).unwrap_or_else(|| panic!("no {character:?}"));
            let begins = at;
            at += f64::from(self.letters.at(letter).advance) + gap;
            (letter, begins)
        };
        let dot = (name.kind == Kind::Town).then(|| put(DOT, GAP));
        let all = dot.into_iter().chain(name.text.chars().map(|character| put(character, 0.0))).collect();
        (all, at)
    }

    /// The middle of all places that are ink of a letter, in units.
    fn middle_of(&self, letter: char) -> [f64; 2] {
        let letter = [(self.letters.find(letter).expect("a letter"), 0.0)];
        let (mut count, mut sum) = (0.0, [0.0; 2]);
        for at in (0..512 * 512).map(|i| [i % 512, i / 512].map(|n| f64::from(4 * n - 1024))) {
            if self.deep(&letter, [0.0; 2], f64::from(UNITS), [at[0], -at[1]]) > 0.0 {
                count += 1.0;
                sum = [0, 1].map(|k| sum[k] + at[k]);
            }
        }
        sum.map(|sum| sum / count)
    }

    /// Where the first letter of a name begins in the picture, in pixels. `None` if that is behind the
    /// viewer.
    pub fn origin(&self, view: &View, name: &Name) -> Option<[f64; 2]> {
        let (x, y) = project(view, geodetic_to_ecef(name.place.geodetic(0.0)))?;
        let unit = size_of(name) * f64::from(view.density) / f64::from(UNITS);
        let [across, up] = match name.kind {
            Kind::Country => [0.5 * self.set(name).1, HALF_HIGH],
            Kind::Sea => [0.5 * self.set(name).1 + lean_of(name) * HALF_HIGH, HALF_HIGH],
            Kind::Town => self.dot,
        };
        Some([x - across * unit, y + up * unit])
    }

    /// Draws names over a picture: what they have to look like. Its pixels are of `output`, from 0 to 1
    /// where that ends at 1.
    pub fn draw_over(&self, picture: &mut [[f64; 4]], view: &View, output: OutputMode, seen: &[Seen]) {
        let density = f64::from(view.density);
        let halo = encoded(HALO_COLOR, output);
        for one in seen {
            let name = self.at(one.which);
            let ink = match name.kind {
                Kind::Country => COUNTRY_COLOR,
                Kind::Sea => SEA_COLOR,
                Kind::Town => [1.0; 3],
            };
            let ink = encoded(ink, output);
            let at = self.origin(view, &name).expect("a name in front of the viewer");
            let (letters, wide) = self.set(&name);
            let size = size_of(&name) * density;
            // So many pixels around it nothing can be of it.
            let (left, right) = (at[0] - size, at[0] + wide * size / f64::from(UNITS) + size);
            let (above, below) = (at[1] - 1.5 * size, at[1] + size);
            let within = |from: f64, to: f64, end: u32| (from.max(0.0) as u32)..(to.clamp(0.0, f64::from(end)) as u32);
            for y in within(above, below, view.height) {
                for x in within(left, right, view.width) {
                    let place = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                    // What leans is upright once every place is moved back to the left as far as it is up.
                    let upright = place[0] - lean_of(&name) * (at[1] - place[1]);
                    let deep = self.deep(&letters, at, size, [upright, place[1]]);
                    let full = (deep + 0.5).clamp(0.0, 1.0);
                    let around = (deep + 0.5 + HALO * density).clamp(0.0, 1.0) * HIDES;
                    let pixel = &mut picture[(y * view.width + x) as usize];
                    for k in 0..4 {
                        let [ink, halo] = [ink, halo].map(|color| if k < 3 { color[k] } else { 1.0 });
                        let there = pixel[k] * (1.0 - around) + halo * around;
                        let there = there * (1.0 - full) + ink * full;
                        pixel[k] += (there - pixel[k]) * one.clear;
                    }
                }
            }
        }
    }

    /// How deep a place in the picture is in the ink of these letters, in pixels. Less than 0 outside.
    fn deep(&self, letters: &[Set], at: [f64; 2], size: f64, place: [f64; 2]) -> f64 {
        let step = size / f64::from(STEPS);
        let of = |(letter, begins): &Set| {
            let image = self.letters.at(*letter);
            let across = (place[0] - at[0]) / step - begins * f64::from(STEPS) / f64::from(UNITS) - f64::from(image.from[0]);
            let up = (at[1] - place[1]) / step - f64::from(image.from[1]);
            let sample = |x: f64, y: f64| {
                let inside = x >= 0.0 && y >= 0.0 && x < f64::from(image.size[0]) && y < f64::from(image.size[1]);
                if inside { f64::from(image.samples[y as usize * usize::from(image.size[0]) + x as usize]) } else { 0.0 }
            };
            let (x, y) = (across.floor(), up.floor());
            let (part, rise) = (across - x, up - y);
            let row = |y: f64| sample(x, y) * (1.0 - part) + sample(x + 1.0, y) * part;
            row(y) * (1.0 - rise) + row(y + 1.0) * rise
        };
        (letters.iter().map(of).fold(0.0, f64::max) - f64::from(EDGE)) * size / f64::from(UNITS)
    }
}

/// `#ffe7b3`, `#a9d3ff` and `#0b1118`, as light.
const COUNTRY_COLOR: [f64; 3] = [1.0, 0.7991, 0.4508];
const SEA_COLOR: [f64; 3] = [0.3968, 0.6514, 1.0];
const HALO_COLOR: [f64; 3] = [0.00335, 0.00561, 0.00913];

/// What a colour is in the pixels of an output. White is as bright as the brightest paper: 203 candela
/// per square metre where that can be said.
fn encoded(color: [f64; 3], output: OutputMode) -> [f64; 3] {
    use crate::reference::{bt709_to_bt2020, pq_oetf, srgb_oetf};
    match output {
        OutputMode::LinearHdr => color,
        OutputMode::SdrSrgb | OutputMode::SdrSrgb10 => color.map(srgb_oetf),
        OutputMode::Hdr10Pq => bt709_to_bt2020(color).map(|light| pq_oetf(203.0 / 10_000.0 * light)),
    }
}

/// What an engine has in its picture: light, or in all outputs but one so much of the most that they can
/// store.
pub fn pixels_of(engine: &Engine) -> Vec<[f64; 4]> {
    let bytes = engine.pixels();
    let words = || bytes.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]));
    let ten = |word: u32, order: [u32; 3]| {
        let [red, green, blue] = order.map(|at| f64::from(word >> at & 1023) / 1023.0);
        [red, green, blue, f64::from(word >> 30) / 3.0]
    };
    match engine.pixel_layout() {
        PixelLayout::Rgba8 => bytes.chunks_exact(4).map(|p| [0, 1, 2, 3].map(|i| f64::from(p[i]) / 255.0)).collect(),
        PixelLayout::Bgra8 => bytes.chunks_exact(4).map(|p| [2, 1, 0, 3].map(|i| f64::from(p[i]) / 255.0)).collect(),
        PixelLayout::Rgb10A2 => words().map(|word| ten(word, [0, 10, 20])).collect(),
        PixelLayout::Bgr10A2 => words().map(|word| ten(word, [20, 10, 0])).collect(),
        PixelLayout::RgbaF16 => {
            bytes.chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| f64::from(f16_to_f32(u16::from_le_bytes([p[i], p[i + 1]]))))).collect()
        }
    }
}

/// Names that a test makes up, in this order, with the letters that ship. They are seen however close one is.
pub fn made_up(names: &[(Kind, u8, [f64; 2], &str)]) -> Named {
    let mut all = atlas_geo::names::Names::with_room(names.len(), names.iter().map(|name| name.3.len()).sum());
    for (kind, rank, [lat, lon], text) in names {
        let place = Place::from_degrees(*lat, *lon).expect("a place");
        all.push(Name { kind: *kind, rank: *rank, fills: u8::MAX, place, text }).expect("a name");
    }
    Named::new(all, Named::shipped().letters.clone())
}
