//! What only the debug package does on a phone (docs/parts/debug.md): it keeps the log of each start, and what is to be said of
//! a crash.

mod crash;
mod kept;

pub(super) use kept::{begin, keep};
#[cfg(feature = "stand-in")]
pub(super) use kept::{end, forget};
