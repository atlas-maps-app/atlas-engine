//! Land and coastlines on the globe, and what is on the land: lakes and ice.
//!
//! [`Land::new`] and [`Land::of`] turn areas in tiles ([`Mosaic`]) into what is drawn: corners
//! of outlines, [`Corners`], for the GPU's memory, and a tree of tiles that says which of them
//! belong to which. For every frame [`Land::emit`] chooses the tiles that the picture needs.
//! This crate only describes the draws; `atlas_engine` executes them.
//!
//! How it is drawn: see [`fans`] for how the outlines are counted, `shaders/land.vert` for
//! where a corner goes, and `docs/parts/land.md` for the whole.
#![forbid(unsafe_code)]

mod choice;
pub mod fans;
pub mod shaders_gen;

use atlas_frame::Layer;
use atlas_geo::cube::FACES;
use atlas_geo::mosaic::{Cover, Mosaic, STEPS};
use fans::Fans;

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
}

/// A tile, and what every layer has in it. In sets of layers each is a bit ([`bit`]).
///
/// There is one tree for all layers: to go through it takes the same time however many there
/// are.
#[derive(Clone, Copy)]
struct Node {
    /// The first of its four quarters. 0 if no layer has more to say about those.
    quarters: u32,
    /// Those that do.
    finer: u8,
    /// Those that have an outline in it, and those that cover all of it.
    outline: u8,
    all: u8,
    /// Where in it there is an outline: from which step to which, across and up.
    within: [[[u16; 2]; 2]; LAYERS],
    /// The first corner of every layer's outline, and how many it has.
    corners: [(u32, u32); LAYERS],
}

/// One piece of one layer's mosaic.
struct Piece {
    first: u32,
    count: u32,
    quarters: u32,
    all: bool,
}

const fn bit(layer: Layer) -> u8 {
    1 << layer as usize
}

/// What there is on the globe, layer by layer.
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    pub land: &'a Mosaic,
    pub lakes: Option<&'a Mosaic>,
    pub ice: Option<&'a Mosaic>,
}

/// Which corners belong to which tile: of the land, and of all that is on it.
pub struct Land {
    levels: u8,
    /// The layers that there are data for.
    layers: u8,
    /// The six faces of the cube, and all that is finer.
    nodes: Vec<Node>,
    /// For every level: the corners of a tile that is covered as a whole.
    full: Vec<(u32, u32)>,
    id: u64,
}

impl Land {
    /// Land with nothing on it. Says why if the mosaic cannot be drawn.
    pub fn new(mosaic: &Mosaic) -> Result<(Self, Corners), &'static str> {
        Self::of(Ground { land: mosaic, lakes: None, ice: None })
    }

    /// Says why if one of the mosaics cannot be drawn, or not with the others.
    pub fn of(ground: Ground<'_>) -> Result<(Self, Corners), &'static str> {
        let (levels, mosaics) = (ground.land.levels(), [Some(ground.land), ground.lakes, ground.ice]);
        // A face that is turned away is never drawn as a whole.
        if levels < 2 {
            return Err("land of one level only");
        }
        if mosaics.iter().flatten().any(|mosaic| mosaic.levels() != levels) {
            return Err("land, lakes and ice that do not have the same levels");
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
        let mut layers = mosaics.map(|mosaic| Vec::with_capacity(mosaic.map_or(0, |mosaic| mosaic.pieces().len())));
        for (pieces, mosaic) in layers.iter_mut().zip(mosaics) {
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
                pieces.push(Piece { first, count: words.len() as u32 - first, quarters, all: piece.cover == Cover::All });
            }
            debug_assert!(pieces.len() >= usize::from(FACES));
        }
        let there = Layer::ALL.into_iter().filter(|layer| mosaics[*layer as usize].is_some()).fold(0, |set, layer| set | bit(layer));
        let (nodes, id) = (one_tree(&layers, &words), number(&words));
        Ok((Self { levels, layers: there, nodes, full, id }, Corners { words, id, has_ice: ground.ice.is_some() }))
    }

    /// Whether there are data for a layer.
    pub fn has(&self, layer: Layer) -> bool {
        self.layers & bit(layer) != 0
    }
}

/// One tree out of those of all layers, level by level.
fn one_tree(layers: &[Vec<Piece>; LAYERS], words: &[u32]) -> Vec<Node> {
    /// What a layer has in a tile.
    #[derive(Clone, Copy)]
    enum Own {
        Piece(u32),
        /// It has no piece as small as that, and one that has the tile in it is empty, or full.
        Nothing,
        All,
    }
    let of_face = |face: u32| layers.each_ref().map(|pieces| if pieces.is_empty() { Own::Nothing } else { Own::Piece(face) });
    let mut own: Vec<[Own; LAYERS]> = (0..u32::from(FACES)).map(of_face).collect();
    let mut nodes = Vec::with_capacity(layers.iter().map(Vec::len).max().unwrap_or(0));
    while let Some(here) = own.get(nodes.len()).copied() {
        let mut node = Node { quarters: 0, finer: 0, outline: 0, all: 0, within: [[[0; 2]; 2]; LAYERS], corners: [(0, 0); LAYERS] };
        // What each layer has in a quarter of it, but for which quarter.
        let mut quarter = here;
        for layer in Layer::ALL {
            let n = layer as usize;
            let Own::Piece(i) = here[n] else {
                node.all |= if matches!(here[n], Own::All) { bit(layer) } else { 0 };
                continue;
            };
            let piece = &layers[n][i as usize];
            if piece.all {
                node.all |= bit(layer);
            } else if piece.count != 0 {
                node.outline |= bit(layer);
                node.corners[n] = (piece.first, piece.count);
                node.within[n] = fans::within(&words[piece.first as usize..][..piece.count as usize]);
            }
            quarter[n] = match piece.quarters {
                0 if piece.all => Own::All,
                0 => Own::Nothing,
                quarters => {
                    node.finer |= bit(layer);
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
    nodes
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
