//! A sheet of characters over the picture that a finger can press and move: what the debug package's panel (docs/parts/panel.md) and
//! the page about the internet (docs/parts/internet.md) are both made of. Nothing for everybody has any of it.
//!
//! What stands on it is written with a [`Paper`]. It is written anew twice a second at the most, and at rest there is a picture for
//! it only if one of its characters has changed. A finger belongs to where it went down until it leaves.

pub mod paper;

use atlas_frame::Frame;
use atlas_frame::panel::{CELL, MAX_CELLS, Panel as Grid};
use atlas_sys::Instant;
use atlas_window::Phase;
use core::time::Duration;
use paper::{Buttons, Paper, Place};

/// It is written anew after so long, if nobody touches it.
pub const EVERY: Duration = Duration::from_millis(500);
/// A finger that moves so far on a page, in points, moves the page, and presses nothing any more.
const MOVES: f64 = 10.0;
/// So long whatever a button does now was on show before a finger went down that means it. Two taps in a row are quicker, and so is somebody who
/// has not read yet what it does.
pub const READS: Duration = Duration::from_secs(1);
/// More fingers than people have.
const FINGERS: usize = 12;

/// A finger that presses, or moves the page.
#[derive(Clone, Copy)]
struct Held<What> {
    id: u32,
    /// Where it went down, and where it was last: down the picture, in pixels.
    from: f64,
    last: f64,
    moves: bool,
    does: Option<What>,
}

pub struct Sheet<What> {
    /// Where it is, once it was written.
    pub place: Option<Place>,
    /// What is drawn, and what is written until it is clear whether that is anything else.
    pub drawn: [u32; MAX_CELLS],
    next: [u32; MAX_CELLS],
    /// Changes with what is drawn.
    changes: u64,
    pub buttons: Buttons<What>,
    /// Something was touched since it was written.
    pub is_old: bool,
    written: Option<Instant>,
    /// Fingers that went down on it, wherever they are now, and the first of them.
    fingers: [Option<u32>; FINGERS],
    held: Option<Held<What>>,
    /// What takes no finger yet, and since when it is on show. Nothing: no picture has it yet.
    early: Option<(What, Option<Instant>)>,
    /// By how many rows its page is moved up, or down if it is one that is moved from its end, and how far it can be moved.
    pub moved: u32,
    pub farthest: u32,
    pub is_from_the_end: bool,
}

impl<What: Copy + PartialEq> Default for Sheet<What> {
    fn default() -> Self {
        Self::new()
    }
}

impl<What: Copy + PartialEq> Sheet<What> {
    /// (No constant: that would be 16 KB of nothing in the library, to be copied from there.)
    pub fn new() -> Self {
        Self {
            place: None,
            drawn: [0; MAX_CELLS],
            next: [0; MAX_CELLS],
            changes: 0,
            buttons: Buttons::NONE,
            is_old: true,
            written: None,
            fingers: [None; FINGERS],
            held: None,
            early: None,
            moved: 0,
            farthest: 0,
            is_from_the_end: false,
        }
    }

    /// Which one of all that it has looked like so far is to be drawn.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// There is to be a picture for it, though nothing on it is another character.
    pub fn wants_a_picture(&mut self) {
        self.changes += 1;
    }

    /// What was done just now has made a button do this, or has told what it does. So it takes no finger that went down before that was on show for
    /// a while ([`READS`]).
    pub fn has_to_be_read(&mut self, does: What) {
        self.early = Some((does, None));
        // (That there is a picture of it must not hang on whether any character is another one.)
        self.wants_a_picture();
        self.is_old = true;
    }

    /// There is a picture on show with all that was done by now.
    pub fn is_on_show(&mut self) {
        if let Some((_, since @ None)) = &mut self.early {
            *since = Some(Instant::now());
        }
    }

    /// Puts it into a frame.
    pub fn put(&self, frame: &mut Frame) {
        let Some(place) = self.place else { return };
        let Grid { at, columns, rows, scale, cells } = &mut frame.panel;
        (*at, *columns, *rows, *scale) = (place.at, place.columns, place.rows, place.scale);
        let count = (place.columns * place.rows) as usize;
        cells[..count].copy_from_slice(&self.drawn[..count]);
    }

    /// Nothing of it is drawn, until it is written again.
    pub fn vanish(&mut self) {
        self.place = None;
        self.changes += 1;
        self.let_go();
    }

    /// The system took the fingers for something else.
    pub fn let_go(&mut self) {
        (self.fingers, self.held, self.is_old) = ([None; FINGERS], None, true);
    }

    /// Whether it is to be written now, for it was touched, or `may_differ` by itself and was not written for a while.
    pub fn is_time(&self, may_differ: bool) -> bool {
        self.is_old || may_differ && self.written.is_none_or(|written| written.elapsed() >= EVERY)
    }

    /// It is written now, for this place. If there is none nothing of it is drawn any more.
    pub fn goes_to(&mut self, place: Option<Place>) -> Option<Place> {
        (self.is_old, self.written) = (false, Some(Instant::now()));
        if place != self.place {
            self.held = None; // what it was on is somewhere else
        }
        if place.is_none() && self.place.take().is_some() {
            self.changes += 1;
        }
        place
    }

    /// A paper to write all of it on.
    pub fn paper(&mut self, place: Place) -> Paper<'_, What> {
        let pressed = self.held.as_ref().filter(|held| !held.moves).and_then(|held| held.does);
        Paper::new(&mut self.next, &mut self.buttons, place, pressed)
    }

    /// All of it was written. Whether anything is another character than what is drawn.
    pub fn is_other(&mut self, place: Place) -> bool {
        let count = (place.columns * place.rows) as usize;
        let is_other = self.drawn[..count] != self.next[..count];
        if is_other {
            self.drawn[..count].copy_from_slice(&self.next[..count]);
        }
        is_other
    }

    /// From now on it is drawn here. There is a picture for that if it was somewhere else, or something on it `is_other`.
    pub fn show(&mut self, place: Place, is_other: bool) {
        if is_other || self.place != Some(place) {
            self.place = Some(place);
            self.changes += 1;
        }
    }

    /// A finger did something at this place of the picture, in pixels, with so many of them to a point. `when`: the finger did it then, and the
    /// program may hear of it much later. Nothing if that is none of its own fingers. And else what it has pressed, if it has.
    pub fn takes(&mut self, id: u32, phase: Phase, at: (f64, f64), density: f64, when: Instant) -> Option<Option<What>> {
        let known = self.fingers.iter().position(|finger| *finger == Some(id));
        let known = match phase {
            // (Its number may be that of one whose end nobody has heard of.)
            Phase::Down => {
                if let Some(known) = known {
                    self.fingers[known] = None;
                }
                let is_on_it = self.place.is_some_and(|place| place.cell(at).is_some());
                let room = self.fingers.iter().position(Option::is_none).filter(|_| is_on_it);
                if let Some(room) = room {
                    self.fingers[room] = Some(id);
                }
                room
            }
            _ => known,
        };
        let known = known?;
        if matches!(phase, Phase::Up | Phase::Cancelled) {
            self.fingers[known] = None;
        }
        Some(self.finger(id, phase, at, density, when))
    }

    /// Whether a finger that went down then cannot have meant this. (If it went down before there was a picture of it, no time has passed since.)
    fn is_early(&self, does: What, when: Instant) -> bool {
        let is_new = |since: Instant| when.saturating_duration_since(since) < READS;
        self.early.is_some_and(|(what, since)| what == does && since.is_none_or(is_new))
    }

    /// One of its own fingers does something.
    fn finger(&mut self, id: u32, phase: Phase, (x, y): (f64, f64), density: f64, when: Instant) -> Option<What> {
        let does = self.place.and_then(|place| place.cell((x, y))).and_then(|cell| self.buttons.at(cell));
        if phase == Phase::Down {
            // (Another one beside the first has nothing to do.)
            if self.held.is_none_or(|held| held.id == id) {
                let does = does.filter(|does| !self.is_early(*does, when));
                self.held = Some(Held { id, from: y, last: y, moves: false, does });
                self.is_old = true;
            }
            return None;
        }
        let mut held = self.held.filter(|held| held.id == id)?;
        if !held.moves && (y - held.from).abs() > MOVES * density && self.farthest > 0 {
            (held.moves, held.does, held.last, self.is_old) = (true, None, held.from, true);
        }
        if held.moves {
            let row = f64::from(CELL[1] * self.place.map_or(1, |place| place.scale));
            let rows = ((held.last - y) / row) as i32;
            if rows != 0 {
                held.last -= f64::from(rows) * row;
                let rows = i64::from(if self.is_from_the_end { -rows } else { rows });
                self.moved = (i64::from(self.moved) + rows).clamp(0, i64::from(self.farthest)) as u32;
                self.is_old = true;
            }
        }
        self.held = Some(held);
        match phase {
            Phase::Up => {
                (self.held, self.is_old) = (None, true);
                held.does.filter(|pressed| does == Some(*pressed))
            }
            Phase::Cancelled => {
                (self.held, self.is_old) = (None, true);
                None
            }
            Phase::Down | Phase::Moved => None,
        }
    }
}
