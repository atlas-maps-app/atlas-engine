//! Buildings as closed meshes, made from an outline and a few heights: what a device has to do
//! when it loads a tile of them.
//!
//! [`Mesh::add`] puts one building after the other into memory that it is given. It allocates
//! nothing, and it knows neither files nor Vulkan. Lengths are whole steps ([`steps`]) in the
//! plane that touches the ellipsoid in the middle of the tile: to the east, to the north and up.
//! So nothing about an outline has to be guessed: every decision is exact ([`triangles`]).
//!
//! `docs/parts/buildings.md` says where outlines and heights come from.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod mesh;
pub mod triangles;

pub use mesh::{Mesh, Roof, Solid, Vertex, Why, normal};
pub use triangles::Link;

/// So many corners may be cut into triangles at once: those of an outline with its holes, or of a
/// face of a roof with its. It takes as long as their square, so whoever reads or writes solids
/// refuses what has more. (The most that any building of Monaco has are 109.)
pub const CORNERS: usize = 10_000;

/// So much [work](Solid::work) may be one solid: an outline with as many corners as there may be,
/// and a roof of two faces that each have as many. Whoever reads solids refuses what is more. (The
/// faces of a roof with folds that the assembler makes have no more than twice as many corners
/// together as its outline, so none is. The most that any building of Monaco is are 11,881.)
pub const WORK: u64 = 3 * CORNERS as u64 * CORNERS as u64;

/// How many steps a metre has in a tile of a level: 32 on level 14, twice as many on each next
/// one. So a tile is as many steps wide on every level, 25,000 at most, and more than its width
/// is left on each side of it for buildings that reach out of it.
pub fn steps(level: u8) -> f64 {
    // Two to the power of (level - 9). That is all there is in the number, 1023 higher.
    f64::from_bits((1023 - 9 + u64::from(level)) << 52)
}
