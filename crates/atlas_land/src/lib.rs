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
#![forbid(unsafe_code)]

mod choice;
pub mod fans;
pub mod lines;
pub mod shaders_gen;

use atlas_frame::{Layer, Line};
use atlas_geo::cube::FACES;
use atlas_geo::mosaic::{Cover, Mosaic, STEPS};
use atlas_geo::strokes::Strokes;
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
/// All that a tile can have in it: areas first, then lines.
const PARTS: usize = LAYERS + Line::ALL.len();
/// How long an edge of a line may be, in steps. A line between two places is straight in space, so
/// that its middle is under the ground. On the last level [`LONGEST_LINE`] steps, 4.4 km, go 38 cm
/// deep. On the others it is so much that no more than a quarter of a pixel can be seen of it, at
/// the largest that a tile is drawn: the depth grows with the square of the length, and on the next
/// level a pixel is half as much of the ground.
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
    has_lines: bool,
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
        self.has_lines
    }
}

/// A tile, and what every part has in it, that is every layer and every kind of line. In sets of
/// parts each is a bit ([`bit`], [`line_bit`]).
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

const fn part_of(line: Line) -> usize {
    LAYERS + line as usize
}

const fn line_bit(line: Line) -> u8 {
    1 << part_of(line)
}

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
        Self::with(ground, Lines::default())
    }

    /// Says why if something cannot be drawn, or not with the others.
    pub fn with(ground: Ground<'_>, lines: Lines<'_>) -> Result<(Self, Corners), &'static str> {
        let (levels, mosaics) = (ground.land.levels(), [Some(ground.land), ground.lakes, ground.ice]);
        // A face that is turned away is never drawn as a whole.
        if levels < 2 {
            return Err("land of one level only");
        }
        if mosaics.iter().flatten().any(|mosaic| mosaic.levels() != levels) {
            return Err("land, lakes and ice that do not have the same levels");
        }
        let lines = [lines.rivers, lines.borders];
        if lines.iter().flatten().any(|strokes| strokes.levels() != levels) {
            return Err("lines that do not have the levels of the land");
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
        for (pieces, mosaic) in parts.iter_mut().zip(mosaics) {
            let Some(mosaic) = mosaic else { continue };
            for (i, piece) in mosaic.pieces().iter().enumerate() {
                let (level, quarters) = (piece.tile.level, piece.quarters().unwrap_or(0) as u32);
                let (part, last) = (matches!(piece.cover, Cover::Part { .. }), level + 1 == levels);
                if part && !last && quarters == 0 {
                    return Err("an outline that nobody can see any closer");
                }
                let first = words.len() as u32;
                let longest = if last { LONGEST } else { f64::INFINITY };
                let shift = STEPS.ilog2() - squares(level);
                fans.outline(mosaic, i, shift, longest, MAX_CORNERS, &mut words).ok_or("land with too many corners")?;
                let within = fans::within(&words[first as usize..]);
                let content = Content { within, first, count: words.len() as u32 - first };
                pieces.push(Piece { content, quarters, all: piece.cover == Cover::All });
            }
            debug_assert!(pieces.len() >= usize::from(FACES));
        }
        let mut begins = Vec::new();
        for (pieces, strokes) in parts[LAYERS..].iter_mut().zip(lines) {
            let Some(strokes) = strokes else { continue };
            for (i, piece) in strokes.pieces().iter().enumerate() {
                let (level, quarters) = (piece.tile.level, piece.quarters().unwrap_or(0) as u32);
                let first = begins.len() as u32;
                let mut content = Content { within: [[0; 2]; 2], first, count: 0 };
                if strokes.of(i).len() > 0 {
                    if quarters == 0 && level + 1 < levels {
                        return Err("lines that nobody can see any closer");
                    }
                    let longest = longest_line(level, levels);
                    content.within =
                        lines::tile(strokes.of(i), longest, MAX_CORNERS, &mut words, &mut begins).ok_or("lines with too many corners")?;
                    content.count = begins.len() as u32 - first;
                }
                pieces.push(Piece { content, quarters, all: false });
            }
        }
        let there = parts.iter().enumerate().filter(|(_, pieces)| !pieces.is_empty()).fold(0, |set, (part, _)| set | 1 << part);
        let ((nodes, contents), id) = (one_tree(&parts), number(&words));
        let corners = Corners { words, id, has_ice: ground.ice.is_some(), has_lines: lines.iter().any(Option::is_some) };
        Ok((Self { levels, parts: there, nodes, contents, begins, full, id }, corners))
    }

    /// Whether there are data for a layer.
    pub fn has(&self, layer: Layer) -> bool {
        self.parts & bit(layer) != 0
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
            let lines = Lines { rivers: with_rivers.then_some(&rivers), borders: with_borders.then_some(&borders) };
            let (it, corners) = Land::with(ground, lines).unwrap();
            assert_eq!(Line::ALL.map(|line| it.has_line(line)), [with_rivers, with_borders]);
            assert_eq!(
                (Layer::ALL.map(|layer| it.has(layer)), corners.has_lines(), corners.has_ice()),
                ([true, false, false], true, false)
            );
            assert_eq!((corners.id(), ids.contains(&corners.id())), (it.id, false), "each has a number of its own");
            ids.push(corners.id());
            // They come after what there is without them, and are 30 edges each, the longer ones cut:
            // on the first level into parts of 152 steps at most, on the last one of 90.
            assert_eq!(corners.words()[..bare.words().len()], *bare.words());
            let edges = |side: f64| 6 * (1 + (side / 152.0).ceil() as usize) + 24 * (1 + (side / 90.0).ceil() as usize);
            let expected =
                [(with_rivers, 500.0), (with_borders, 80.0)].iter().filter(|(with, _)| *with).map(|(_, side)| edges(*side)).sum();
            assert_eq!(corners.words().len() - bare.words().len(), expected);
        }
    }

    #[test]
    fn lines_that_do_not_fit_are_refused() {
        let land = squares_of(1000, 2, true);
        let (good, three, blunt) = (lines_of(500, 2, true), lines_of(500, 3, true), lines_of(500, 2, false));
        let why = |rivers, borders| Land::with(Ground { land: &land, lakes: None, ice: None }, Lines { rivers, borders }).err();
        assert_eq!(why(Some(&good), Some(&good)), None);
        let (levels, closer) = (Some("lines that do not have the levels of the land"), Some("lines that nobody can see any closer"));
        assert_eq!((why(Some(&three), None), why(Some(&good), Some(&three))), (levels, levels));
        assert_eq!((why(Some(&blunt), None), why(Some(&good), Some(&blunt))), (closer, closer));
        // As many corners as there can be, and one stroke more.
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
        assert_eq!((why(Some(&most), None), why(Some(&more), None)), (None, Some("lines with too many corners")));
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
    }
}
