//! What is made of the pieces of areas and of lines: corners for the GPU, and lists of what each piece has. It is
//! the same for a layer that is in memory as a whole ([`crate::Land`]) and for a block out of a file
//! ([`crate::blocks`]).

use crate::fans::{self, Fans};
use crate::lines::{self, Begin};
use crate::{Content, LAYERS, bit, dash_bit, dashes_of, in_order, line_bit, longest_line, outline, part_of};
use alloc::vec::Vec;
use atlas_frame::{Features, Layer, Line};
use atlas_gate::Content as Pieces;
use atlas_geo::mosaic::{Cover, Mosaic};
use atlas_geo::strokes::Strokes;

/// All that there can be: areas, then lines. (To a kind of line belong its dashes. Those are a part of their own.)
pub const KINDS: usize = LAYERS + Line::ALL.len();

pub fn line_of(kind: usize) -> Option<Line> {
    kind.checked_sub(LAYERS).map(|line| Line::ALL[line])
}

/// The parts that a kind has.
pub fn parts_of(kind: usize) -> u8 {
    line_of(kind).map_or(1 << kind, line_bit)
}

/// The kind that has a part.
pub fn kind_of(part: usize) -> usize {
    if part < KINDS { part } else { part - Line::ALL.len() }
}

/// What a kind is called where it is switched on.
pub fn feature_of(kind: usize) -> Features {
    line_of(kind).map_or_else(|| Layer::ALL[kind].feature(), Line::feature)
}

/// Why nothing can be made of some pieces.
pub const TOO_MANY: &str = "too many corners";
pub const OTHERS: &str = "areas in place of lines, or lines in place of areas";

/// What a piece has, in sets of parts.
#[derive(Clone, Copy, Default)]
pub struct Piece {
    /// The first of its [`Content`]s. There is one for each part in `outline`, dashes before lines.
    pub contents: u32,
    /// Those that have more to say about its quarters.
    pub finer: u8,
    /// Those that have an outline in it, or lines, and those that cover all of it.
    pub outline: u8,
    pub all: u8,
}

/// What the pieces of a layer have, or of a block of one. `first` in it is counted from where its words begin.
#[derive(Default)]
pub struct List {
    pub pieces: Vec<Piece>,
    pub contents: Vec<Content>,
    pub begins: Vec<Begin>,
}

/// What is made of pieces: corners, behind those that were there before, and a list.
pub struct Made {
    pub words: Vec<u32>,
    pub list: List,
}

impl Made {
    /// `finer`: by piece, not 0 if it has quarters, wherever they are. `most`: so many words there may be.
    pub fn of(&mut self, kind: usize, pieces: Pieces<'_>, finer: &[u32], most: usize, fans: &mut Fans) -> Result<(), &'static str> {
        match (pieces, line_of(kind)) {
            (Pieces::Areas(mosaic), None) => self.areas(Layer::ALL[kind], mosaic, finer, most, fans),
            (Pieces::Lines(strokes), Some(line)) => self.lines(line, strokes, finer, most),
            _ => Err(OTHERS),
        }
    }

    fn areas(&mut self, layer: Layer, mosaic: &Mosaic, finer: &[u32], most: usize, fans: &mut Fans) -> Result<(), &'static str> {
        for (i, piece) in mosaic.pieces().iter().enumerate() {
            let first = self.words.len();
            let mut own = Piece { contents: self.list.contents.len() as u32, ..Piece::default() };
            if finer[i] != 0 {
                own.finer = bit(layer);
            }
            match piece.cover {
                Cover::None => {}
                Cover::All => own.all = bit(layer),
                Cover::Part { .. } if own.finer == 0 && piece.tile.level + 1 < mosaic.levels() => {
                    return Err("an outline that nobody can see any closer");
                }
                Cover::Part { .. } => {
                    outline(fans, mosaic, i, most, &mut self.words).ok_or(TOO_MANY)?;
                    let words = &self.words[first..];
                    if !words.is_empty() {
                        own.outline = bit(layer);
                        let within = fans::within(words);
                        self.list.contents.push(Content { within, first: first as u32, count: words.len() as u32 });
                    }
                }
            }
            self.list.pieces.push(own);
        }
        Ok(())
    }

    fn lines(&mut self, line: Line, strokes: &Strokes, finer: &[u32], most: usize) -> Result<(), &'static str> {
        for (i, piece) in strokes.pieces().iter().enumerate() {
            let mut own = Piece { contents: self.list.contents.len() as u32, ..Piece::default() };
            if finer[i] != 0 {
                own.finer = line_bit(line);
            } else if strokes.of(i).len() > 0 && piece.tile.level + 1 < strokes.levels() {
                return Err("lines that nobody can see any closer");
            }
            for (part, these) in [dashes_of(line), Some(part_of(line))].into_iter().zip(in_order(strokes, i)) {
                if these.len() > 0 {
                    let part = part.ok_or("roads that are dashes")?;
                    let first = self.list.begins.len();
                    let longest = longest_line(piece.tile.level, strokes.levels());
                    let within = lines::tile(these, longest, most, &mut self.words, &mut self.list.begins).ok_or(TOO_MANY)?;
                    own.outline |= 1 << part;
                    self.list.contents.push(Content { within, first: first as u32, count: (self.list.begins.len() - first) as u32 });
                }
            }
            self.list.pieces.push(own);
        }
        // A piece has quarters where there is any line. Who looks for dashes only has not to look any further where
        // there are none in it nor in the quarters, as far as these pieces know.
        let dashes = dash_bit(line);
        for (i, piece) in strokes.pieces().iter().enumerate().rev() {
            let Some(quarters) = piece.quarters() else { continue };
            let is_empty = |piece: &Piece| (piece.outline | piece.finer) & dashes == 0;
            if self.list.pieces[i].outline & dashes == 0 && self.list.pieces[quarters..][..4].iter().all(is_empty) {
                self.list.pieces[i].finer &= !dashes;
            }
        }
        Ok(())
    }
}

/// All that there is of the ground, or as much of it as is there.
pub struct Lists {
    pub levels: u8,
    /// The parts that there are data for.
    pub parts: u8,
    /// See [`atlas_frame::LandDraw::id`].
    pub id: u64,
    /// For every level: the first corner of a tile that is covered as a whole, and how many it has.
    pub full: Vec<(u32, u32)>,
    /// Which layer each kind is.
    pub kinds: [Option<usize>; KINDS],
    /// Of every layer, or by the slot of every block.
    pub lists: Vec<List>,
    /// If all of it is there: of every layer the first quarter of each of its pieces, or 0.
    pub quarters: Vec<Vec<u32>>,
    /// The words of the first list begin behind so many others, and those of each other so many after the one
    /// before it. (Those of a whole layer are counted from the first word of all.)
    pub from: u32,
    pub apart: u32,
}

impl Lists {
    /// These parts, less those on the ground that there are no data for.
    pub fn less_what_is_missing(&self, features: Features) -> Features {
        let areas = Layer::ALL.into_iter().filter(|layer| self.parts & bit(*layer) == 0).map(Layer::feature);
        let lines = Line::ALL.into_iter().filter(|line| self.parts & line_bit(*line) == 0).map(Line::feature);
        areas.chain(lines).fold(features, Features::without)
    }
}
