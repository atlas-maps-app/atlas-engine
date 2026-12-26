//! What covers the ground, on its way to the GPU: woods, fields, towns, rock (`docs/parts/cover.md`), or photos of it (`docs/parts/photos.md`).
//!
//! The Earth has far more tiles of either than fit in memory. So the GPU has an image with a fixed number of places for one tile each, and
//! this crate says for every picture which tiles it reads ([`Choice::look`]), which of them are missing ([`Choice::missing`]), in which
//! place each goes ([`Choice::put`]), and by what the globe's program finds them ([`Table`], `shaders/ground_cover.glsl`, `shaders/ground_photos.glsl`). It
//! reads no file, knows nothing of Vulkan, and does not care what is in a tile.
//!
//! In a picture that stays the same nothing is asked for, nothing changes and no memory is taken. When the camera moves no memory is
//! taken either.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod choice;
mod eye;
mod table;

pub use choice::{Choice, What};
pub use table::{COLOURS, Table};

/// More places than this the program cannot tell apart. Each takes 66,564 bytes, and one for a photo four times as many.
pub const MOST_PLACES: usize = PLAIN as usize - 1;
/// Finer tiles than those of this level have no number in 32 bits. A cell of theirs is 2.4 m wide.
pub const FINEST: u8 = 14;

/// What a tile of one class has in place of a place, with its class added (`COVER_PLAIN` in `ground_cover.glsl`).
const PLAIN: u32 = 116;
