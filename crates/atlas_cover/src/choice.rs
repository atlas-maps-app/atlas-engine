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
/// So many tiles are remembered, those that have a place and those that need none.
const KNOWN: usize = 1024;

/// What is known of a tile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    /// It has cells, which go into a place of the image.
    Cells,
    /// All of it is of one class, and so is everything finer in its place.
    All(u8),
    /// Nothing so fine is known there. The coarser tile is shown.
    Nothing,
}

#[derive(Clone, Copy)]
struct Known {
    tile: Tile,
    /// 1 more than its place, or [`PLAIN`] and its class, or 0 if nothing so fine is known.
    told: u32,
    /// The last picture that read it.
    read: u64,
}

/// See the head of the crate.
pub struct Choice {
    finest: u8,
    /// The tile in each place, if there is one.
    places: Vec<Option<Tile>>,
    /// In the order of the tiles.
    known: Vec<Known>,
    /// What the last picture reads, with all that is coarser there, the coarsest first.
    seen: Vec<Tile>,
    /// Those of them that are there, and what is told of them.
    there: Vec<(Tile, u32)>,
    before: Vec<(Tile, u32)>,
    coarser: f32,
    /// There are places for finer ones, but hardly.
    may_be_finer: bool,
    /// From where the last picture was seen. `None`: from nowhere, or there was none.
    eye: Option<Eye>,
    picture: u64,
    table: Table,
    changes: u64,
}

impl Choice {
    /// For so many places (at most [`MOST_PLACES`], and at least the six whole faces have one), and a file of so many levels, one at
    /// least.
    pub fn new(places: usize, levels: u8) -> Self {
        let levels = levels.clamp(1, FINEST + 1);
        let places = places.clamp(FACES.into(), MOST_PLACES);
        let list = || Vec::with_capacity(places);
        Self {
            finest: levels - 1,
            places: alloc::vec![None; places],
            known: Vec::with_capacity(KNOWN),
            seen: Vec::with_capacity(places),
            there: list(),
            before: list(),
            coarser: 0.0,
            may_be_finer: false,
            eye: None,
            picture: 0,
            table: Table::new(levels),
            changes: 0,
        }
    }

    /// Finds out what a picture reads. If that is more than there are places for, the whole picture reads coarser ones. Whether the
    /// camera has moved since the last one.
    pub fn look(&mut self, view: &View) -> bool {
        let eye = Eye::new(view);
        if self.picture > 0 && eye == self.eye {
            return false;
        }
        // In flight it gets finer only if some places are left over then: with none it would be coarser again in a moment, and a whole
        // picture would flicker.
        self.look_from(eye, self.places.len() * 7 / 8);
        true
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
        self.may_be_finer = false;
        // It is mostly as fine as it was for the picture before.
        let mut fits = self.fits(eye.as_ref(), self.coarser);
        while fits && self.coarser > 0.0 {
            fits = self.fits(eye.as_ref(), self.coarser - STEP);
            if fits && self.seen.len() > room {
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
        let Some(eye) = eye else { return true };
        let (most, finest) = (self.places.len(), f64::from(self.finest));
        for face in 0..FACES {
            if eye.level(Tile::whole(face)).is_some() {
                self.seen.push(Tile::whole(face));
            }
        }
        let mut next = 0;
        while let Some(&tile) = self.seen.get(next) {
            next += 1;
            let level = eye.level(tile).map_or(0.0, |level| (level - f64::from(coarser)).min(finest));
            if level <= f64::from(tile.level) + 1.0 - BLENDS {
                continue;
            }
            for quarter in (0..4).map(|i| tile.quarter(i)) {
                if eye.level(quarter).is_none() {
                    continue;
                }
                if self.seen.len() == most {
                    return false;
                }
                self.seen.push(quarter);
            }
        }
        true
    }

    fn find(&self, tile: Tile) -> Result<usize, usize> {
        self.known.binary_search_by(|known| known.tile.cmp(&tile))
    }

    /// What is told of a tile, or of what is coarser there and tells that too: a class, or 0 for nothing. `None`: it has to be asked for.
    fn told(&self, tile: Tile) -> Option<u32> {
        if let Ok(at) = self.find(tile) {
            return Some(self.known[at].told);
        }
        let mut above = tile.within();
        while let Some((tile, _)) = above {
            if let Ok(at) = self.find(tile) {
                let told = self.known[at].told;
                // (One with cells says nothing about its quarters.)
                return (told == 0 || told >= PLAIN).then_some(told);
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

    /// The tiles that the last picture reads and of which nothing is known, the coarsest first. A finer one comes only when it is
    /// known what the coarser one is, for that may tell all of it.
    pub fn missing(&self) -> impl Iterator<Item = Tile> + '_ {
        let known_above = |tile: Tile| tile.within().is_none_or(|(above, _)| self.told(above).is_some());
        self.seen.iter().copied().filter(move |tile| self.told(*tile).is_none() && known_above(*tile))
    }

    /// Takes what a tile is. For one with cells it says in which place these go: what was there is forgotten, and the last picture did
    /// not read it. `None`: it needs none, or there is none, or it has one already.
    pub fn put(&mut self, tile: Tile, what: What) -> Option<usize> {
        if self.find(tile).is_ok() {
            return None;
        }
        let place = if what == What::Cells { Some(self.free()?) } else { None };
        if self.known.len() == KNOWN {
            // (Those that have a place are far fewer, and so are those that the last picture read.)
            let oldest = (0..KNOWN).filter(|i| self.is_unused(*i) && self.place_of(*i).is_none()).min_by_key(|i| self.known[*i].read)?;
            self.known.remove(oldest);
        }
        let told = match what {
            What::Cells => place.map_or(0, |place| place as u32 + 1),
            What::All(class) => PLAIN + u32::from(class.min(CLASSES - 1)),
            What::Nothing => 0,
        };
        // (One that comes when the camera has gone on is not read by the last picture, and must not keep a place from what is.)
        let read = if self.seen.contains(&tile) { self.picture } else { self.picture.saturating_sub(1) };
        if let (Some(place), Err(at)) = (place, self.find(tile)) {
            self.places[place] = Some(tile);
            self.known.insert(at, Known { tile, told, read });
        } else if let Err(at) = self.find(tile) {
            self.known.insert(at, Known { tile, told, read });
        }
        self.tell();
        place
    }

    fn is_unused(&self, at: usize) -> bool {
        self.known[at].read < self.picture
    }

    fn place_of(&self, at: usize) -> Option<usize> {
        (1..PLAIN).contains(&self.known[at].told).then(|| self.known[at].told as usize - 1)
    }

    /// A place with nothing in it, or the one that has not been read for the longest time. What is known of that one is gone then.
    fn free(&mut self) -> Option<usize> {
        if let Some(free) = self.places.iter().position(Option::is_none) {
            return Some(free);
        }
        let with_place = (0..self.known.len()).filter(|i| self.place_of(*i).is_some() && self.is_unused(*i));
        let oldest = with_place.min_by_key(|i| self.known[*i].read)?;
        let place = self.place_of(oldest);
        self.known.remove(oldest);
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
