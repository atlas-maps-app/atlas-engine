//! Land and coastlines on the globe.
//!
//! [`Land::new`] turns areas in tiles ([`Mosaic`]) into what is drawn: corners of outlines,
//! [`Corners`], for the GPU's memory, and a tree that says which of them belong to which tile.
//! For every frame [`Land::emit`] chooses the tiles that the picture needs. This crate only
//! describes the draws; `atlas_engine` executes them.
//!
//! How it is drawn: see [`fans`] for how the outlines are counted, `shaders/land.vert` for
//! where a corner goes, and `docs/parts/land.md` for the whole.
#![forbid(unsafe_code)]

mod choice;
pub mod fans;
pub mod shaders_gen;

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
/// The most corners there can be: 32 MiB, four times what ships.
pub const MAX_CORNERS: usize = 8 << 20;

fn squares(level: u8) -> u32 {
    SQUARES[usize::from(level).min(SQUARES.len() - 1)]
}

/// The corners of all outlines, for the GPU's memory. The engine takes a copy; nothing else
/// needs them.
pub struct Corners {
    words: Vec<u32>,
    id: u64,
}

impl Corners {
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// A number that other corners do not have.
    pub fn id(&self) -> u64 {
        self.id
    }
}

/// One piece of the mosaic.
#[derive(Clone, Copy)]
struct Node {
    /// Its corners.
    first: u32,
    count: u32,
    /// The first of its four quarters. 0 if it has none.
    quarters: u32,
    /// Nothing but land.
    all: bool,
}

/// Which corners belong to which tile.
pub struct Land {
    levels: u8,
    nodes: Vec<Node>,
    /// For every level: the corners of a tile that is all land.
    full: Vec<(u32, u32)>,
    id: u64,
}

impl Land {
    /// Says why if the mosaic cannot be drawn.
    pub fn new(mosaic: &Mosaic) -> Result<(Self, Corners), &'static str> {
        let levels = mosaic.levels();
        // A face that is turned away is never drawn as a whole.
        if levels < 2 {
            return Err("land of one level only");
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
        let mut nodes = Vec::with_capacity(mosaic.pieces().len());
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
            nodes.push(Node { first, count: words.len() as u32 - first, quarters, all: piece.cover == Cover::All });
        }
        debug_assert!(nodes.len() >= usize::from(FACES));
        let id = number(&words);
        Ok((Self { levels, nodes, full, id }, Corners { words, id }))
    }
}

/// A number for what is in `words` (FNV-1a, but by whole words). Never 0.
fn number(words: &[u32]) -> u64 {
    let number = words.iter().fold(0xcbf2_9ce4_8422_2325u64, |number, word| (number ^ u64::from(*word)).wrapping_mul(0x100_0000_01b3));
    number.max(1)
}
