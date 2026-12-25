//! What only the debug package does on a phone (docs/parts/debug.md): it keeps the log of each start, what is to be said of a
//! crash, and what the system says of that; and hands all of it out when somebody asks for it.

mod crash;
mod ended;
mod export;
mod heat;
mod java;
mod kept;
mod system_log;

use super::*;
pub(super) use export::export;
pub(super) use heat::heat;
pub(super) use kept::{begin, keep};
#[cfg(feature = "stand-in")]
pub(super) use kept::{end, forget};

/// Looks around, once for each start of the program: how hot the phone is, and why the start before this one has ended. If
/// something has gone wrong then, the system is asked for its log.
///
/// # Safety
/// `activity` is there, as the system has made it, and this is its thread.
pub(super) unsafe fn look_around(activity: *mut ANativeActivity, level: i32) {
    heat::listen();
    // SAFETY: per the contract above.
    let was_bad = unsafe { ended::look_back(activity, level) };
    if was_bad || kept::kept().is_some_and(|kept| kept.has_crashed()) {
        system_log::look_back();
    }
}
