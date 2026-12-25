//! What only the debug package does on a phone (docs/parts/debug.md): it keeps the log of each start, what is to be said of a
//! crash, and what the system says of that.

mod crash;
mod kept;
mod system_log;

pub(super) use kept::{begin, keep};
#[cfg(feature = "stand-in")]
pub(super) use kept::{end, forget};

/// Begins to look back at the start before this one, if that has crashed.
pub(super) fn look_back() {
    if kept::kept().is_some_and(|kept| kept.has_crashed()) {
        system_log::look_back();
    }
}
