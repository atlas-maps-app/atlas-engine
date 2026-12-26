//! Which tiles a picture reads, and where they are.

use crate::eye::Eye;
use crate::table::Table;
use crate::{FINEST, MOST_PLACES, PLAIN};
use alloc::vec::Vec;
use atlas_frame::View;
use atlas_geo::cover::CLASSES;
use atlas_geo::cube::{FACES, Tile};

/// Shortly before the next finer level sets in it is read, too (`cover_color` in the shader).
const BLENDS: f64 = 0.25;
/// Levels go up in steps of this if there are more tiles in view than places.
const STEP: f32 = 0.25;
/// So many tiles are remembered, whether they have a place or not.
const KNOWN: usize = 1024;
/// A picture reads at most so many tiles that need no place, if only some places have tiles: around a photo there are four on each of the levels on
/// which it is less than a cell.
const ON_THE_WAY: usize = 128;

/// What is known of a tile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    /// It has cells, which go into a place of the image.
    Cells,
    /// All of it is of one class, and so is everything finer in its place.
    All(u8),
    /// Nothing so fine is known there. The coarser tile is shown.
    Nothing,
    /// It is one of those [of some places](Choice::of_some_places): whether it has cells, and which of its quarters are there as well, as
    /// [`Tile::quarter`] counts them, the first in the lowest bit.
    Some { cells: bool, quarters: u8 },
}

impl What {
    /// Whether it has cells, which need a place.
    pub fn has_cells(self) -> bool {
        matches!(self, Self::Cells | Self::Some { cells: true, .. })
    }
}

#[derive(Clone, Copy)]
struct Known {
    tile: Tile,
    /// 1 more than its place, or [`PLAIN`] and its class, or 0 if nothing so fine is known, or if it has lost its place.
    told: u32,
    /// It has cells, whether they are in a place or not.
    cells: bool,
    /// Which of its quarters may be something else than it says itself, one bit for each.
    quarters: u8,
    /// The last picture that read it.
    read: u64,
}

/// See the head of the crate.
pub struct Choice {
    finest: u8,
    /// Not every place has tiles, and whether one is there is known only from the one that it is a quarter of.
    of_some: bool,
    /// The tile in each place, if there is one.
    places: Vec<Option<Tile>>,
    /// In the order of the tiles.
    known: Vec<Known>,
    /// What the last picture reads, with all that is coarser there, the coarsest first.
    seen: Vec<Tile>,
    /// So many of these have a place or may need one.
    need: usize,
    /// Those of them that are there, and what is told of them.
    there: Vec<(Tile, u32)>,
    before: Vec<(Tile, u32)>,
    coarser: f32,
    /// There are places for finer ones, but hardly.
    may_be_finer: bool,
    /// From where the last picture was seen. `None`: from nowhere, or there was none.
    eye: Option<Eye>,
    /// The ground is a surface that is nowhere higher than so many metres.
    highest: Option<f64>,
    picture: u64,
    /// More is known than when it was found out what the last picture reads.
    is_old: bool,
    table: Table,
    changes: u64,
}

impl Choice {
    /// For so many places (at most [`MOST_PLACES`], and at least the six whole faces have one), and a file of so many levels, one at
    /// least.
    pub fn new(places: usize, levels: u8) -> Self {
        Self::with(places, levels, false)
    }

    /// For a file that has tiles only for some places, as one with photos: a tile that is not there needs no place, and nobody asks for
    /// it. Every tile is a [`What::Some`] then, or a [`What::Nothing`].
    pub fn of_some_places(places: usize, levels: u8) -> Self {
        Self::with(places, levels, true)
    }

    fn with(places: usize, levels: u8, of_some: bool) -> Self {
        let levels = levels.clamp(1, FINEST + 1);
        let places = places.clamp(FACES.into(), MOST_PLACES);
        let list = || Vec::with_capacity(places);
        Self {
            finest: levels - 1,
            of_some,
            places: alloc::vec![None; places],
            known: Vec::with_capacity(KNOWN),
            // (Those without cells of their own are on the way to finer ones, and need no place.)
            seen: Vec::with_capacity(if of_some { places + ON_THE_WAY } else { places }),
            need: 0,
            there: list(),
            before: list(),
            coarser: 0.0,
            may_be_finer: false,
            eye: None,
            highest: None,
            picture: 0,
            is_old: false,
            table: Table::new(levels),
            changes: 0,
        }
    }

    /// The ground is a surface from now on that is nowhere higher than so many metres, and not the ellipsoid.
    pub fn lie_on(&mut self, highest: f64) {
        self.highest = Some(highest);
    }

    /// Finds out what a picture reads. If that is more than there are places for, the whole picture reads coarser ones. Whether the
    /// camera has moved since the last one.
    pub fn look(&mut self, view: &View) -> bool {
        let eye = Eye::new(view, self.highest);
        if self.picture > 0 && eye == self.eye {
            return false;
        }
        // In flight it gets finer only if some places are left over then: with none it would be coarser again in a moment, and a whole
        // picture would flicker.
        self.look_from(eye, self.places.len() * 7 / 8);
        true
    }

    /// What was [put](Self::put) may have shown that there are quarters that nobody knew of, or that some are not there. Then it is found out
    /// anew what the last picture reads. Whether it was.
    pub fn look_again(&mut self) -> bool {
        let is_old = self.is_old;
        if is_old {
            let eye = self.eye.take();
            self.look_from(eye, self.places.len() * 7 / 8);
        }
        is_old
    }

    /// The camera rests: the last picture gets as fine as there is room for.
    pub fn rest(&mut self) {
        if self.may_be_finer {
            let eye = self.eye.take();
            self.look_from(eye, self.places.len());
        }
    }

    /// It gets finer if that takes no more places than `room`.
    fn look_from(&mut self, eye: Option<Eye>, room: usize) {
        self.picture += 1;
        (self.may_be_finer, self.is_old) = (false, false);
        // It is mostly as fine as it was for the picture before.
        let mut fits = self.fits(eye.as_ref(), self.coarser);
        while fits && self.coarser > 0.0 {
            fits = self.fits(eye.as_ref(), self.coarser - STEP);
            if fits && self.need > room {
                (fits, self.may_be_finer) = (false, true);
            }
            if fits {
                self.coarser -= STEP;
            }
        }
        // (On level 0 there are six at most, which always fit.)
        while !fits {
            fits = self.fits(eye.as_ref(), self.coarser);
            if !fits {
                self.coarser += STEP;
            }
        }
        for i in 0..self.seen.len() {
            // What is of one class, or as fine as it is known, tells all that is finer there.
            let mut tile = Some(self.seen[i]);
            while let Some(there) = tile {
                tile = match self.find(there) {
                    Ok(at) => {
                        self.known[at].read = self.picture;
                        None
                    }
                    Err(_) => there.within().map(|(above, _)| above),
                };
            }
        }
        self.eye = eye;
        self.tell();
    }

    /// Lists what `eye` reads if it reads so many levels coarser than it would like to. Whether there is a place for all of it.
    fn fits(&mut self, eye: Option<&Eye>, coarser: f32) -> bool {
        self.seen.clear();
        self.need = 0;
        let Some(eye) = eye else { return true };
        let finest = f64::from(self.finest);
        for face in 0..FACES {
            if eye.level(Tile::whole(face)).is_some() {
                self.see(Tile::whole(face), false);
            }
        }
        let mut next = 0;
        while let Some(&tile) = self.seen.get(next) {
            next += 1;
            let level = eye.level(tile).map_or(0.0, |level| (level - f64::from(coarser)).min(finest));
            if level <= f64::from(tile.level) + 1.0 - BLENDS {
                continue;
            }
            // (Whether there are quarters of one that is not known yet will be seen when it is there.)
            let known = self.find(tile).map_or((0, false), |at| (self.known[at].quarters, self.known[at].cells));
            let (quarters, cells) = if self.of_some { known } else { (15, true) };
            for quarter in (0..4).filter(|i| quarters >> i & 1 == 1).map(|i| tile.quarter(i)) {
                if eye.level(quarter).is_some() && !self.see(quarter, cells) {
                    return false;
                }
            }
        }
        true
    }

    /// Adds one to the list, of which the coarser one has cells or not. `false`: there is no place for it.
    ///
    /// What is finer than cells counts as if it had some, whether that is known yet or not. Else what a picture reads at rest would depend on what
    /// was seen before. And what is finer than none counts only when it is known: it is mostly on the way to others, and nobody would find these.
    fn see(&mut self, tile: Tile, below_cells: bool) -> bool {
        let needs = !self.of_some || below_cells || self.find(tile).is_ok_and(|at| self.known[at].cells);
        if self.need + usize::from(needs) > self.places.len() || self.seen.len() == self.seen.capacity() {
            return false;
        }
        self.need += usize::from(needs);
        self.seen.push(tile);
        true
    }

    fn find(&self, tile: Tile) -> Result<usize, usize> {
        self.known.binary_search_by(|known| known.tile.cmp(&tile))
    }

    /// What is told of a tile, or of what is coarser there and tells that too: a class, or 0 for nothing. `None`: it has to be asked for.
    fn told(&self, tile: Tile) -> Option<u32> {
        if let Ok(at) = self.find(tile) {
            let Known { told, cells, .. } = self.known[at];
            return (told > 0 || !cells).then_some(told);
        }
        let mut above = tile.within();
        while let Some((tile, quarter)) = above {
            if let Ok(at) = self.find(tile) {
                let Known { told, quarters, .. } = self.known[at];
                // (Cells are no more than what that one looks like.)
                return (quarters >> quarter & 1 == 0).then_some(if told >= PLAIN { told } else { 0 });
            }
            above = tile.within();
        }
        None
    }

    /// Makes the table for what was seen last, if it is another one than before.
    fn tell(&mut self) {
        self.there.clear();
        for i in 0..self.seen.len() {
            if let Some(told) = self.told(self.seen[i]).filter(|told| *told > 0) {
                self.there.push((self.seen[i], told));
            }
        }
        let coarser = self.table.coarser();
        if self.there != self.before || coarser != self.coarser {
            self.table.fill(&self.there, self.coarser);
            self.before.clone_from(&self.there);
            self.changes += 1;
        }
    }

    /// The tiles that the last picture reads and that are not here, the coarsest first. A finer one comes only when it is
    /// known what the coarser one is, for that may tell all of it.
    pub fn missing(&self) -> impl Iterator<Item = Tile> + '_ {
        let known_above = |tile: Tile| tile.within().is_none_or(|(above, _)| self.told(above).is_some());
        self.seen.iter().copied().filter(move |tile| self.told(*tile).is_none() && known_above(*tile))
    }

    /// Takes what a tile is. For one with cells it says in which place these go: what was there is forgotten, and the last picture did
    /// not read it. `None`: it needs none, or there is none, or it has one already.
    pub fn put(&mut self, tile: Tile, what: What) -> Option<usize> {
        let is_known = self.find(tile).is_ok();
        if is_known && self.told(tile).is_some() {
            return None;
        }
        if self.known.len() == KNOWN && !is_known {
            // (Those that have a place are far fewer, and so are those that the last picture read.)
            let oldest = (0..KNOWN).filter(|i| self.is_unused(*i) && self.place_of(*i).is_none()).min_by_key(|i| self.known[*i].read)?;
            self.known.remove(oldest);
        }
        // (If all places are read, it is still good to know that it needs one: then the picture reads coarser ones.)
        let place = if what.has_cells() { self.free() } else { None };
        let in_place = place.map_or(0, |place| place as u32 + 1);
        let (told, quarters) = match what {
            What::Cells => (in_place, 15),
            What::All(class) => (PLAIN + u32::from(class.min(CLASSES - 1)), 0),
            What::Nothing => (0, 0),
            What::Some { quarters, .. } => (in_place, quarters),
        };
        // (One that comes when the camera has gone on is not read by the last picture, and must not keep a place from what is.)
        let read = if self.seen.contains(&tile) { self.picture } else { self.picture.saturating_sub(1) };
        let known = Known { tile, told, cells: what.has_cells(), quarters, read };
        match self.find(tile) {
            Ok(at) => self.known[at] = known,
            Err(at) => self.known.insert(at, known),
        }
        if let Some(place) = place {
            self.places[place] = Some(tile);
        }
        self.is_old |= self.of_some;
        self.tell();
        place
    }

    fn is_unused(&self, at: usize) -> bool {
        self.known[at].read < self.picture
    }

    fn place_of(&self, at: usize) -> Option<usize> {
        (1..PLAIN).contains(&self.known[at].told).then(|| self.known[at].told as usize - 1)
    }

    /// A place with nothing in it, or the one that has not been read for the longest time. Its tile has none then.
    fn free(&mut self) -> Option<usize> {
        if let Some(free) = self.places.iter().position(Option::is_none) {
            return Some(free);
        }
        let with_place = (0..self.known.len()).filter(|i| self.place_of(*i).is_some() && self.is_unused(*i));
        let oldest = with_place.min_by_key(|i| self.known[*i].read)?;
        let place = self.place_of(oldest);
        self.known[oldest].told = 0;
        place
    }

    /// By what the program finds the tiles of the last picture.
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// Another number whenever the table is another one.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// So many levels coarser than its pixels ask for the last picture reads, for want of places.
    pub fn coarser(&self) -> f32 {
        self.coarser
    }

    /// Whether the last picture gets finer if the camera [rests](Self::rest). While it moves that is not worth it.
    pub fn may_be_finer(&self) -> bool {
        self.may_be_finer
    }

    /// What the last picture reads, with all that is coarser there, the coarsest first.
    pub fn seen(&self) -> &[Tile] {
        &self.seen
    }
}
