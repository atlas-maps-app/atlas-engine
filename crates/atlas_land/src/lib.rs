//! Land and coastlines on the globe, and what is on the land: lakes and ice, rivers and borders.
//!
//! [`Land::new`] and [`Land::with`] turn areas and lines in tiles ([`Mosaic`], [`Strokes`]) into
//! what is drawn: corners, [`Corners`], for the GPU's memory, and a tree of tiles that says which of
//! them belong to which. For every frame [`Land::emit`] chooses the tiles that the picture needs.
//! This crate only describes the draws; `atlas_engine` executes them.
//!
//! How it is drawn: see [`fans`] for how the outlines are counted, `shaders/land.vert` for
//! where a corner goes, and `docs/parts/land.md` for the whole; for lines [`lines`],
//! `shaders/line.vert` and `docs/parts/lines.md`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod choice;
pub mod fans;
pub mod lines;
pub mod shaders_gen;
pub mod size;

pub use choice::with_pixels_around;

use alloc::vec::Vec;
use atlas_frame::{Features, Layer, Line};
use atlas_geo::cube::FACES;
use atlas_geo::mosaic::{Cover, Mosaic, STEPS};
use atlas_geo::strokes::Strokes;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use fans::Fans;
use lines::Begin;

/// Squares along a side of a tile, by level (as a power of two): enough that no part of the
/// picture is covered many times over, and not so many that their sides are most of the work.
const SQUARES: [u32; 7] = [4, 4, 3, 3, 3, 2, 2];
/// On the last level, which is all there is near the ground, no edge of an outline is
/// longer, in steps. A straight line between two places passes under the ground: 2.2 km on
/// the seventh level go 10 cm deep.
const LONGEST: f64 = 45.0;
/// The most corners there can be: 32 MiB, more than twice what ships.
pub const MAX_CORNERS: usize = 8 << 20;
const LAYERS: usize = Layer::ALL.len();
/// All that a tile can have in it: areas first, then the lines that are drawn as a whole, then the
/// dashes of the others, which are no roads.
const PARTS: usize = LAYERS + 2 * Line::ALL.len() - 1;
/// How long an edge of a line may be, in steps, but for the 17 more that one may get where it is cut.
/// Between two places it is straight in space, and its middle under the ground: on the last level by up
/// to 53 cm. So `shaders/line.vert` raises it: where it is nearest to the viewer it is on the ground,
/// and elsewhere beside its place by a quarter of its length over the Earth's radius at most, which is
/// less than a fifth of a pixel for 720 rows at 45 degrees. On the other levels edges may be so long
/// that they would be beside it by a quarter of a pixel at most without that, at the largest that a
/// tile is drawn, and are by half as much, for from afar they are raised by half of their depth. (That
/// grows with the square of the length, and on the next level a pixel is half as much of the ground.)
const LONGEST_LINE: f64 = 90.0;

fn longest_line(level: u8, levels: u8) -> f64 {
    if level + 1 == levels { LONGEST_LINE } else { 152.0 * (0.5 * f64::from(level)).exp2() }
}

/// What the samples of a pixel are painted with on the mask, of which the globe's program reads the
/// mean. `shaders/cover.frag` says why with these numbers.
pub mod paint {
    /// Land in a picture that has no ice in it.
    pub const LAND_ALONE: f32 = 1.0;
    /// Land in one that has, and the ice.
    pub const LAND: f32 = 48.0 / 255.0;
    pub const ICE: f32 = 240.0 / 255.0;
}

fn squares(level: u8) -> u32 {
    SQUARES[usize::from(level).min(SQUARES.len() - 1)]
}

/// The corners of all outlines, for the GPU's memory. The engine takes a copy; nothing else
/// needs them.
pub struct Corners {
    words: Vec<u32>,
    id: u64,
    has_ice: bool,
    has_line: [bool; Line::ALL.len()],
}

impl Corners {
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// A number that other corners do not have.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Whether some are of ice, which is not drawn as the rest is.
    pub fn has_ice(&self) -> bool {
        self.has_ice
    }

    /// Whether some are of lines, which are drawn in a part of the pass of their own.
    pub fn has_lines(&self) -> bool {
        self.has_line.contains(&true)
    }

    /// Whether some are of lines of a kind.
    pub fn has_line(&self, line: Line) -> bool {
        self.has_line[line as usize]
    }
}

/// A tile, and what every part has in it, that is every layer, every kind of line, and the dashes of
/// each kind. In sets of parts each is a bit ([`bit`], [`line_bit`]).
///
/// There is one tree for all parts: to go through it takes the same time however many there
/// are.
#[derive(Clone, Copy)]
struct Node {
    /// The first of its four quarters. 0 if no part has more to say about those.
    quarters: u32,
    /// The first of its [`Content`]s. It has one for every part in `outline`, in their order.
    contents: u32,
    /// The parts that have more to say about its quarters.
    finer: u8,
    /// Those that have an outline in it, or lines, and those that cover all of it.
    outline: u8,
    all: u8,
}

/// What a part has in a tile.
#[derive(Clone, Copy)]
struct Content {
    /// Where in it: from which step to which, across and up.
    within: [[u16; 2]; 2],
    /// The first corner of the outline, and how many it has. Of lines: the first [`Begin`], and how
    /// many there are.
    first: u32,
    count: u32,
}

/// One piece of one part's data.
struct Piece {
    content: Content,
    quarters: u32,
    all: bool,
}

const fn bit(layer: Layer) -> u8 {
    1 << layer as usize
}

/// Lines of a kind that are drawn as a whole.
const fn part_of(line: Line) -> usize {
    LAYERS + line as usize
}

/// The dashes of the others. A road is always drawn as a whole.
const fn dashes_of(line: Line) -> Option<usize> {
    match line {
        Line::Rivers | Line::Borders => Some(part_of(line) + Line::ALL.len()),
        Line::Roads => None,
    }
}

/// Those dashes, in a set of parts.
const fn dash_bit(line: Line) -> u8 {
    match dashes_of(line) {
        Some(part) => 1 << part,
        None => 0,
    }
}

/// All lines of a kind.
const fn line_bit(line: Line) -> u8 {
    1 << part_of(line) | dash_bit(line)
}
const _: () = assert!(PARTS <= u8::BITS as usize);

/// What there is on the globe, layer by layer.
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    pub land: &'a Mosaic,
    pub lakes: Option<&'a Mosaic>,
    pub ice: Option<&'a Mosaic>,
}

/// The lines on it, which need not be there.
#[derive(Clone, Copy, Default)]
pub struct Lines<'a> {
    pub rivers: Option<&'a Strokes>,
    pub borders: Option<&'a Strokes>,
    /// Their ranks say which are motorways ([`atlas_geo::strokes::road_rank`]).
    pub roads: Option<&'a Strokes>,
}

/// What of a ground, or of the lines on it, cannot be drawn, or not with the others, and why.
/// Without it they can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unfit {
    pub part: Features,
    pub why: &'static str,
}

/// Which corners belong to which tile: of the land, and of all that is on it.
pub struct Land {
    levels: u8,
    /// The parts that there are data for.
    parts: u8,
    /// The six faces of the cube, and all that is finer.
    nodes: Vec<Node>,
    contents: Vec<Content>,
    begins: Vec<Begin>,
    /// For every level: the corners of a tile that is covered as a whole.
    full: Vec<(u32, u32)>,
    id: u64,
}

impl Land {
    /// Land with nothing on it. Says why if the mosaic cannot be drawn.
    pub fn new(mosaic: &Mosaic) -> Result<(Self, Corners), &'static str> {
        Self::of(Ground { land: mosaic, lakes: None, ice: None })
    }

    /// Land with lakes and ice, but no lines.
    pub fn of(ground: Ground<'_>) -> Result<(Self, Corners), &'static str> {
        Self::with(ground, Lines::default()).map_err(|unfit| unfit.why)
    }

    /// Everything that there can be.
    pub fn with(ground: Ground<'_>, lines: Lines<'_>) -> Result<(Self, Corners), Unfit> {
        let (levels, mosaics) = (ground.land.levels(), [Some(ground.land), ground.lakes, ground.ice]);
        // A face that is turned away is never drawn as a whole.
        if levels < 2 {
            return Err(Unfit { part: Features::LAND, why: "land of one level only" });
        }
        for (layer, mosaic) in Layer::ALL.into_iter().zip(mosaics) {
            if mosaic.is_some_and(|mosaic| mosaic.levels() != levels) {
                return Err(Unfit { part: layer.feature(), why: "land, lakes and ice that do not have the same levels" });
            }
        }
        let lines = [lines.rivers, lines.borders, lines.roads];
        for (line, strokes) in Line::ALL.into_iter().zip(lines) {
            if strokes.is_some_and(|strokes| strokes.levels() != levels) {
                return Err(Unfit { part: line.feature(), why: "land and lines that do not have the same levels" });
            }
        }
        let mut words = Vec::new();
        let mut full: Vec<(u32, u32)> = Vec::new();
        for level in 0..levels {
            let same = (0..level).find(|before| squares(*before) == squares(level));
            full.push(match same {
                Some(before) => full[usize::from(before)],
                None => {
                    let first = words.len() as u32;
                    fans::full(1 << squares(level), &mut words);
                    (first, words.len() as u32 - first)
                }
            });
        }
        let mut fans = Fans::default();
        let mut parts: [Vec<Piece>; PARTS] = Default::default();
        // Where the words of each part begin.
        let mut from = Vec::with_capacity(PARTS);
        for ((pieces, mosaic), layer) in parts.iter_mut().zip(mosaics).zip(Layer::ALL) {
            from.push(words.len());
            let Some(mosaic) = mosaic else { continue };
            let unfit = |why| Unfit { part: layer.feature(), why };
            for (i, piece) in mosaic.pieces().iter().enumerate() {
                let (level, quarters) = (piece.tile.level, piece.quarters().unwrap_or(0) as u32);
                let (part, last) = (matches!(piece.cover, Cover::Part { .. }), level + 1 == levels);
                if part && !last && quarters == 0 {
                    return Err(unfit("an outline that nobody can see any closer"));
                }
                let first = words.len() as u32;
                let longest = if last { LONGEST } else { f64::INFINITY };
                let shift = STEPS.ilog2() - squares(level);
                fans.outline(mosaic, i, shift, longest, MAX_CORNERS, &mut words).ok_or_else(|| too_many(&from))?;
                let within = fans::within(&words[first as usize..]);
                let content = Content { within, first, count: words.len() as u32 - first };
                pieces.push(Piece { content, quarters, all: piece.cover == Cover::All });
            }
            debug_assert!(pieces.len() >= usize::from(FACES));
        }
        let mut begins = Vec::new();
        for (strokes, line) in lines.into_iter().zip(Line::ALL) {
            from.push(words.len());
            let Some(strokes) = strokes else { continue };
            let unfit = |why| Unfit { part: line.feature(), why };
            for (i, piece) in strokes.pieces().iter().enumerate() {
                let (level, quarters) = (piece.tile.level, piece.quarters().unwrap_or(0) as u32);
                let (count, dashes) = (strokes.of(i).len(), strokes.dashes(i));
                if dashes > 0 && dashes_of(line).is_none() {
                    return Err(unfit("roads that are dashes"));
                }
                if count > 0 && quarters == 0 && level + 1 < levels {
                    return Err(unfit("lines that nobody can see any closer"));
                }
                // Dashes come first, and last of them those that are seen from farthest away. So what can
                // be seen of both from somewhere stands together, and one draw is enough for it.
                for (part, these) in [(dashes_of(line), 0..dashes), (Some(part_of(line)), dashes..count)] {
                    let Some(part) = part else { continue };
                    let mut content = Content { within: [[0; 2]; 2], first: begins.len() as u32, count: 0 };
                    if !these.is_empty() {
                        let strokes = these.map(|n| strokes.one_of(i, if n < dashes { count - 1 - n } else { n - dashes }));
                        let longest = longest_line(level, levels);
                        content.within =
                            lines::tile(strokes, longest, MAX_CORNERS, &mut words, &mut begins).ok_or_else(|| too_many(&from))?;
                        content.count = begins.len() as u32 - content.first;
                    }
                    parts[part].push(Piece { content, quarters, all: false });
                }
            }
            if let Some(part) = dashes_of(line) {
                end_with_the_last(&mut parts[part]);
            }
        }
        // After every corner of a line there is one more, for the shader to look at.
        if lines.iter().any(Option::is_some) {
            words.push(lines::word(lines::BEGINS, [0, 0]));
        }
        let there = parts.iter().enumerate().filter(|(_, pieces)| !pieces.is_empty()).fold(0, |set, (part, _)| set | 1 << part);
        let ((nodes, contents), id) = (one_tree(&parts), number(&words));
        let corners = Corners { words, id, has_ice: ground.ice.is_some(), has_line: lines.map(|strokes| strokes.is_some()) };
        Ok((Self { levels, parts: there, nodes, contents, begins, full, id }, corners))
    }

    /// Whether there are data for a layer.
    pub fn has(&self, layer: Layer) -> bool {
        self.parts & bit(layer) != 0
    }

    /// These parts, less those on the ground that there are no data for.
    pub fn less_what_is_missing(&self, features: Features) -> Features {
        let areas = Layer::ALL.into_iter().filter(|layer| !self.has(*layer)).map(Layer::feature);
        let lines = Line::ALL.into_iter().filter(|line| !self.has_line(*line)).map(Line::feature);
        areas.chain(lines).fold(features, Features::without)
    }

    /// Whether there are data for a kind of line.
    pub fn has_line(&self, line: Line) -> bool {
        self.parts & line_bit(line) != 0
    }

    /// What a part has in a tile, if it has an outline there, or lines.
    fn content(&self, node: u32, part: usize) -> Option<&Content> {
        let node = self.nodes.get(node as usize).filter(|node| node.outline & 1 << part != 0)?;
        let before = node.outline & ((1 << part) - 1);
        Some(&self.contents[(node.contents + before.count_ones()) as usize])
    }
}

/// A piece of strokes has quarters where there is any line. This leaves them only where something of
/// this one part is in the piece, or below: who looks for nothing else has not to look any further. If
/// there is nothing at all of it, no piece is left.
fn end_with_the_last(pieces: &mut Vec<Piece>) {
    let is_empty = |piece: &Piece| piece.content.count == 0 && piece.quarters == 0;
    for i in (0..pieces.len()).rev() {
        // (For one that has no quarters it does not matter which are looked at.)
        if pieces[i].content.count == 0 && pieces[pieces[i].quarters as usize..][..4].iter().all(is_empty) {
            pieces[i].quarters = 0;
        }
    }
    if pieces.iter().all(is_empty) {
        pieces.clear();
    }
}

/// What does not fit if there are more than [`MAX_CORNERS`], by where the words of the parts so far
/// begin: of all that is on the land it is what has the most of them, even if there would have been room
/// for it before the last one came. That one has at least as many as there was room for.
fn too_many(from: &[usize]) -> Unfit {
    let corners: Vec<usize> = from.iter().zip(from[1..].iter().chain([&MAX_CORNERS])).map(|(from, to)| to - from).collect();
    let part = (1..corners.len()).max_by_key(|part| corners[*part]).unwrap_or(0);
    let part = part.checked_sub(LAYERS).map_or_else(|| Layer::ALL[part].feature(), |line| Line::ALL[line].feature());
    Unfit { part, why: "too many corners" }
}

/// One tree out of those of all parts, level by level, and what is in its tiles.
fn one_tree(parts: &[Vec<Piece>; PARTS]) -> (Vec<Node>, Vec<Content>) {
    /// What a part has in a tile.
    #[derive(Clone, Copy)]
    enum Own {
        Piece(u32),
        /// It has no piece as small as that, and one that has the tile in it is empty, or full.
        Nothing,
        All,
    }
    let of_face = |face: u32| parts.each_ref().map(|pieces| if pieces.is_empty() { Own::Nothing } else { Own::Piece(face) });
    let mut own: Vec<[Own; PARTS]> = (0..u32::from(FACES)).map(of_face).collect();
    let mut nodes = Vec::with_capacity(parts.iter().map(Vec::len).max().unwrap_or(0));
    let mut contents = Vec::new();
    while let Some(here) = own.get(nodes.len()).copied() {
        let mut node = Node { quarters: 0, contents: contents.len() as u32, finer: 0, outline: 0, all: 0 };
        // What each part has in a quarter of it, but for which quarter.
        let mut quarter = here;
        for (n, pieces) in parts.iter().enumerate() {
            let Own::Piece(i) = here[n] else {
                node.all |= if matches!(here[n], Own::All) { 1 << n } else { 0 };
                continue;
            };
            let piece = &pieces[i as usize];
            if piece.all {
                node.all |= 1 << n;
            } else if piece.content.count != 0 {
                node.outline |= 1 << n;
                contents.push(piece.content);
            }
            quarter[n] = match piece.quarters {
                0 if piece.all => Own::All,
                0 => Own::Nothing,
                quarters => {
                    node.finer |= 1 << n;
                    Own::Piece(quarters)
                }
            };
        }
        if node.finer != 0 {
            node.quarters = own.len() as u32;
            let nth = |own: Own, n: u32| if let Own::Piece(first) = own { Own::Piece(first + n) } else { own };
            own.extend((0..4).map(|n| quarter.map(|own| nth(own, n))));
        }
        nodes.push(node);
    }
    (nodes, contents)
}

/// A number for what is in `words` (FNV-1a, but by whole words). Never 0.
fn number(words: &[u32]) -> u64 {
    let number = words.iter().fold(0xcbf2_9ce4_8422_2325u64, |number, word| (number ^ u64::from(*word)).wrapping_mul(0x100_0000_01b3));
    number.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_geo::mosaic::{Builder, Size};
    use atlas_geo::strokes;

    /// On every face the same: a square as large as `side` steps, on so many levels.
    fn squares_of(side: u16, levels: u8, finer: bool) -> Mosaic {
        let pieces = if finer { 30 } else { 6 };
        let mut builder = Builder::new(levels, Size { pieces, chains: pieces, corners: 5 * pieces }).unwrap();
        for n in 0..pieces {
            for corner in [[8, 8], [8 + side, 8], [8 + side, 8 + side], [8, 8 + side], [8, 8]] {
                builder.corner(corner).unwrap();
            }
            builder.end_chain().unwrap();
            builder.end_piece(Cover::Part { corner: false }, finer && n < 6).unwrap();
        }
        builder.finish().unwrap()
    }

    #[test]
    fn a_land_knows_what_is_on_it() {
        let [land, lakes, ice] = [1000, 500, 100].map(|side| squares_of(side, 2, true));
        let of = |lakes: Option<&Mosaic>, ice: Option<&Mosaic>| Land::of(Ground { land: &land, lakes, ice }).unwrap();
        let mut ids = Vec::new();
        for (with_lakes, with_ice) in [(false, false), (true, false), (false, true), (true, true)] {
            let (it, corners) = of(with_lakes.then_some(&lakes), with_ice.then_some(&ice));
            assert_eq!(Layer::ALL.map(|layer| it.has(layer)), [true, with_lakes, with_ice]);
            assert_eq!(corners.has_ice(), with_ice);
            assert_eq!(corners.id(), it.id);
            assert!(!ids.contains(&corners.id()), "each has a number of its own");
            ids.push(corners.id());
        }
        let ((_, alone), (_, bare)) = (Land::new(&land).unwrap(), of(None, None));
        assert_eq!((alone.words(), alone.id()), (bare.words(), bare.id()));
        // The same corners, in another layer: they are not the same land, though nobody could
        // tell by the numbers in the buffer.
        assert_ne!(of(Some(&ice), None).1.has_ice(), of(None, Some(&ice)).1.has_ice());
    }

    /// On every face the same line, `side` steps long, on so many levels.
    fn lines_of(side: u16, levels: u8, finer: bool) -> Strokes {
        let pieces = if finer { 30 } else { 6 };
        let mut builder = strokes::Builder::new(levels, strokes::Size { pieces, strokes: pieces, corners: 2 * pieces }).unwrap();
        for n in 0..pieces {
            [[8, 8], [8 + side, 8]].iter().for_each(|corner| builder.corner(*corner).unwrap());
            builder.end_stroke(3).unwrap();
            builder.end_piece(finer && n < 6).unwrap();
        }
        builder.finish().unwrap()
    }

    #[test]
    fn a_land_knows_which_lines_are_on_it() {
        let (land, rivers, borders) = (squares_of(1000, 2, true), lines_of(500, 2, true), lines_of(80, 2, true));
        let ground = Ground { land: &land, lakes: None, ice: None };
        let bare = Land::of(ground).unwrap().1;
        assert!(!bare.has_lines());
        let mut ids = vec![bare.id()];
        for (with_rivers, with_borders) in [(true, false), (false, true), (true, true)] {
            let lines = Lines { rivers: with_rivers.then_some(&rivers), borders: with_borders.then_some(&borders), roads: None };
            let (it, corners) = Land::with(ground, lines).unwrap();
            assert_eq!(Line::ALL.map(|line| it.has_line(line)), [with_rivers, with_borders, false]);
            assert_eq!(
                (Layer::ALL.map(|layer| it.has(layer)), corners.has_lines(), corners.has_ice()),
                ([true, false, false], true, false)
            );
            assert_eq!((corners.id(), ids.contains(&corners.id())), (it.id, false), "each has a number of its own");
            ids.push(corners.id());
            // They come after what there is without them, and are 30 edges each, the longer ones cut:
            // on the first level into parts of 152 steps at most, on the last one of 90. And after all
            // of them is one corner that begins a line: the shader asks how the last one goes on.
            assert_eq!(corners.words()[..bare.words().len()], *bare.words());
            assert_eq!(corners.words().last(), Some(&lines::word(lines::BEGINS, [0, 0])));
            let edges = |side: f64| 6 * (1 + (side / 152.0).ceil() as usize) + 24 * (1 + (side / 90.0).ceil() as usize);
            let there = [(with_rivers, 500.0), (with_borders, 80.0)].into_iter().filter(|(with, _)| *with);
            assert_eq!(corners.words().len() - bare.words().len(), there.map(|(_, side)| edges(side)).sum::<usize>() + 1);
        }
    }

    /// Roads are lines of a kind of their own, all of which are drawn as a whole.
    #[test]
    fn roads_have_no_dashes() {
        let land = squares_of(1000, 2, true);
        let ground = Ground { land: &land, lakes: None, ice: None };
        let with = |roads: &Strokes| Land::with(ground, Lines { roads: Some(roads), ..Lines::default() });
        let (it, corners) = with(&lines_of(80, 2, true)).unwrap();
        assert_eq!(Line::ALL.map(|line| (it.has_line(line), corners.has_line(line))), [(false, false), (false, false), (true, true)]);
        assert!(corners.has_lines());
        let mut pieces: [[&[u8]; 2]; 10] = [[&[]; 2]; 10];
        pieces[0] = [&[2, 5], &[]];
        assert!(with(&dashed_lines(pieces)).is_ok());
        pieces[0] = [&[2], &[5]];
        assert_eq!(with(&dashed_lines(pieces)).err(), Some(Unfit { part: Features::ROADS, why: "roads that are dashes" }));
    }

    /// The dashes of all lines.
    pub(crate) const DASHES: u8 = dash_bit(Line::Rivers) | dash_bit(Line::Borders);

    /// Strokes on the first face and in its quarters, by their ranks: lines that are drawn as a whole, and
    /// dashes. Each goes from its number to one step beside it.
    fn dashed_lines(pieces: [[&[u8]; 2]; 10]) -> Strokes {
        let strokes = pieces.concat().concat().len();
        let mut builder = strokes::Builder::new(2, strokes::Size { pieces: 10, strokes, corners: 2 * strokes }).unwrap();
        let mut number = 0;
        for (n, [whole, dashes]) in pieces.into_iter().enumerate() {
            for (rank, is_dash) in whole.iter().map(|rank| (*rank, false)).chain(dashes.iter().map(|rank| (*rank, true))) {
                [[number, 0], [number, 1]].iter().for_each(|corner| builder.corner(*corner).unwrap());
                if is_dash {
                    builder.end_dash(rank).unwrap()
                } else {
                    builder.end_stroke(rank).unwrap()
                }
                number += 1;
            }
            builder.end_piece(n == 0).unwrap();
        }
        builder.finish().unwrap()
    }

    /// What is seen from farthest away stands in the middle: dashes come before the lines that are drawn
    /// as a whole, and in the opposite order. So what is seen of both from somewhere is one piece.
    #[test]
    fn dashes_and_other_lines_that_are_seen_stand_together() {
        let land = squares_of(1000, 2, true);
        let ground = Ground { land: &land, lakes: None, ice: None };
        let before = Land::of(ground).unwrap().1.words().len();
        let mut pieces: [[&[u8]; 2]; 10] = [[&[]; 2]; 10];
        pieces[0] = [&[2, 5], &[1, 7, 7, 9]];
        pieces[8] = [&[], &[30]];
        pieces[9] = [&[40], &[]];
        let borders = dashed_lines(pieces);
        let (it, corners) = Land::with(ground, Lines { borders: Some(&borders), ..Lines::default() }).unwrap();
        // Every second word begins a stroke, and says how far across it is: that is its number.
        let words = &corners.words()[before..corners.words().len() - 1];
        assert_eq!(words.iter().step_by(2).map(|word| word >> 13 & 0x1fff).collect::<Vec<_>>(), [5, 4, 3, 2, 0, 1, 6, 7]);
        let (whole, dashes) = (part_of(Line::Borders), dashes_of(Line::Borders).unwrap());
        let begins = |node: u32, part: usize| {
            let begins = it.content(node, part).map(|lines| &it.begins[lines.first as usize..][..lines.count as usize]);
            begins.unwrap_or(&[]).iter().map(|begin| (begin.rank, begin.at as usize - before)).collect::<Vec<_>>()
        };
        assert_eq!(begins(0, dashes), [(9, 0), (7, 2), (1, 6), (lines::END, 8)]);
        assert_eq!(begins(0, whole), [(2, 8), (5, 10), (lines::END, 12)]);
        assert_eq!((begins(8, dashes), begins(8, whole)), (vec![(30, 12), (lines::END, 14)], vec![]));
        assert_eq!((begins(9, dashes), begins(9, whole)), (vec![], vec![(40, 14), (lines::END, 16)]));
    }

    /// Who looks for dashes alone is not sent to tiles without any. But where there are some they end where
    /// others would, even if there are none in the quarters.
    #[test]
    fn dashes_are_looked_for_where_they_are() {
        let land = squares_of(1000, 2, true);
        let ground = Ground { land: &land, lakes: None, ice: None };
        let dashes = dash_bit(Line::Borders);
        let finer = |face: &'static [u8], quarter: &'static [u8]| {
            let mut pieces: [[&[u8]; 2]; 10] = [[&[]; 2]; 10];
            (pieces[0], pieces[7]) = ([&[2], face], [&[2], quarter]);
            let borders = dashed_lines(pieces);
            let (it, _) = Land::with(ground, Lines { borders: Some(&borders), ..Lines::default() }).unwrap();
            assert!(it.has_line(Line::Borders) && !it.has_line(Line::Rivers));
            assert_ne!(it.nodes[0].finer & 1 << part_of(Line::Borders), 0);
            (it.parts & DASHES, it.nodes[0].finer & DASHES)
        };
        assert_eq!([finer(&[], &[]), finer(&[4], &[]), finer(&[], &[4])], [(0, 0), (dashes, dashes), (dashes, dashes)]);
        // On no level that is not the last one is a tile without quarters looked into.
        let (rest, _) = Land::with(ground, Lines { rivers: Some(&lines_of(80, 2, true)), ..Lines::default() }).unwrap();
        assert_eq!(rest.parts & DASHES, 0);
    }

    #[test]
    fn lines_that_do_not_fit_are_refused() {
        let land = squares_of(1000, 2, true);
        let (good, three, blunt) = (lines_of(500, 2, true), lines_of(500, 3, true), lines_of(500, 2, false));
        let why =
            |rivers, borders| Land::with(Ground { land: &land, lakes: None, ice: None }, Lines { rivers, borders, roads: None }).err();
        assert_eq!(why(Some(&good), Some(&good)), None);
        // It says which of them it is: the others can be drawn without it.
        // (In other words where the levels are not the same. The program had a test of its own for that,
        // which said it in these.)
        let both = |why| [Features::RIVERS, Features::BORDERS].map(|part| Some(Unfit { part, why }));
        for (bad, said) in [(&three, "land and lines that do not have the same levels"), (&blunt, "lines that nobody can see any closer")] {
            assert_eq!([why(Some(bad), Some(&good)), why(Some(&good), Some(bad))], both(said));
        }
        // As many corners as there can be, and one stroke more. (It was asserted here that borders do not
        // fit where rivers take all the room there is. That was wrong: whoever came with too large a file
        // of rivers lost the borders that ship, and their file got the blame.)
        let many = |pieces: usize, each: usize| {
            let size = strokes::Size { pieces: 30, strokes: pieces, corners: pieces * each };
            let mut builder = strokes::Builder::new(2, size).unwrap();
            for n in 0..30 {
                if n < pieces {
                    (0..each).for_each(|i| builder.corner([(i % 2) as u16, 0]).unwrap());
                    builder.end_stroke(0).unwrap();
                }
                builder.end_piece(n < 6).unwrap();
            }
            builder.finish().unwrap()
        };
        let rest = MAX_CORNERS - Land::of(Ground { land: &land, lakes: None, ice: None }).unwrap().1.words().len();
        let (most, more) = (many(2, rest / 2), many(3, rest / 2));
        let too_many = both("too many corners");
        assert_eq!([why(Some(&most), None), why(Some(&more), None), why(Some(&most), Some(&good))], [None, too_many[0], too_many[0]]);
        assert_eq!([why(None, Some(&most)), why(None, Some(&more)), why(Some(&good), Some(&most))], [None, too_many[1], too_many[1]]);
    }

    /// The same for roads. What is wrong with them is no reason to do without the other lines.
    #[test]
    fn roads_that_do_not_fit_are_refused() {
        let land = squares_of(1000, 2, true);
        let ground = Ground { land: &land, lakes: None, ice: None };
        let (good, three, blunt) = (lines_of(500, 2, true), lines_of(500, 3, true), lines_of(500, 2, false));
        let why = |roads| Land::with(ground, Lines { rivers: Some(&good), borders: Some(&good), roads: Some(roads) }).err();
        let roads = |why| Some(Unfit { part: Features::ROADS, why });
        assert_eq!(why(&good), None);
        assert_eq!(why(&three), roads("land and lines that do not have the same levels"));
        assert_eq!(why(&blunt), roads("lines that nobody can see any closer"));
    }

    /// Lakes with too many corners are left out, and not the ice, though that comes after them.
    #[test]
    fn what_has_the_most_corners_does_not_fit() {
        // One outline with so many of them, up and down beside a side of the tile.
        let jagged = |corners: usize| {
            let mut builder = Builder::new(2, Size { pieces: 10, chains: 1, corners: corners + 1 }).unwrap();
            (0..corners).for_each(|i| builder.corner([(i % 4000) as u16, 8 + (i % 2) as u16]).unwrap());
            builder.corner([0, 8]).unwrap();
            builder.end_chain().unwrap();
            builder.end_piece(Cover::Part { corner: false }, true).unwrap();
            (1..10).for_each(|_| builder.end_piece(Cover::None, false).unwrap());
            builder.finish().unwrap()
        };
        fn why(land: &Mosaic, lakes: Option<&Mosaic>, ice: Option<&Mosaic>) -> Option<Unfit> {
            Land::with(Ground { land, lakes, ice }, Lines::default()).err()
        }
        let (good, some) = (squares_of(1000, 2, true), jagged(100_000));
        assert_eq!(why(&good, Some(&some), Some(&some)), None);
        // It is noticed while they are made, or before if there are more edges than there can be corners.
        // Land that leaves too little room for what is on it is still land.
        for (corners, third) in [(MAX_CORNERS / 100 * 99, Features::LAKES), (MAX_CORNERS + 1, Features::LAND)] {
            let vast = jagged(corners);
            let which = [why(&good, Some(&vast), Some(&some)), why(&good, Some(&some), Some(&vast)), why(&vast, Some(&some), None)];
            assert_eq!(which, [Features::LAKES, Features::ICE, third].map(|part| Some(Unfit { part, why: "too many corners" })));
        }
    }

    #[test]
    fn layers_that_do_not_fit_are_refused() {
        let (good, three, blunt) = (squares_of(1000, 2, true), squares_of(1000, 3, true), squares_of(1000, 2, false));
        let one = squares_of(1000, 1, false);
        let why = |land, lakes, ice| Land::of(Ground { land, lakes, ice }).err();
        assert_eq!(why(&good, Some(&good), Some(&good)), None);
        assert_eq!(why(&one, Some(&one), Some(&one)), Some("land of one level only"));
        let levels = Some("land, lakes and ice that do not have the same levels");
        assert_eq!(why(&good, Some(&three), None), levels);
        assert_eq!(why(&good, Some(&good), Some(&three)), levels);
        // In any layer.
        let outline = Some("an outline that nobody can see any closer");
        assert_eq!(why(&blunt, None, None), outline);
        assert_eq!(why(&good, Some(&blunt), None), outline);
        assert_eq!(why(&good, None, Some(&blunt)), outline);
        // Which layer it is, for whoever goes on without that.
        let part = |land, lakes, ice| Land::with(Ground { land, lakes, ice }, Lines::default()).err().map(|unfit| unfit.part);
        for bad in [&blunt, &three] {
            assert_eq!(part(&good, Some(bad), Some(bad)), Some(Features::LAKES));
            assert_eq!(part(&good, Some(&good), Some(bad)), Some(Features::ICE));
        }
        assert_eq!([part(&blunt, Some(&blunt), None), part(&one, None, None)], [Some(Features::LAND); 2]);
    }
}
