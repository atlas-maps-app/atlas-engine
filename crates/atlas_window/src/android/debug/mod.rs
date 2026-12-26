//! What only the debug package does on a phone (docs/parts/debug.md): it keeps the log of each start, what is to be said of a
//! crash, and what the system says of that; and hands all of it out when somebody asks for it.

mod crash;
mod ended;
mod export;
mod heat;
mod java;
mod kept;
mod marked;
mod paint;
mod starts;
mod system_log;

use super::*;
pub(super) use export::export;
pub(super) use heat::heat;
pub(super) use kept::{begin, keep};
#[cfg(feature = "stand-in")]
pub(super) use kept::{end, forget};
pub(super) use paint::paint;
pub(crate) use starts::last_start_failed;
pub(super) use starts::{ended, left, shown, sleeps};
pub(super) use system_log::look_back as ask_the_system;

/// Looks around, once for each start of the program: how hot the phone is, and why the start before this one has ended. If
/// something has gone wrong then, the system is asked for its log.
///
/// # Safety
/// `activity` is there, as the system has made it.
pub(super) unsafe fn look_around(activity: *mut ANativeActivity, level: i32) {
    heat::listen();
    // SAFETY: per the contract above.
    let was_bad = unsafe { ended::look_back(activity, level) };
    if was_bad || kept::kept().is_some_and(|kept| kept.has_crashed()) {
        system_log::look_back();
    }
}

/// The window goes to the GPU. If this start was there to say that the last one has failed, nobody has done so.
///
/// # Safety
/// As [`look_around`].
pub(super) unsafe fn without_a_page(activity: *mut ANativeActivity, level: i32) {
    if starts::last_start_failed().is_some() {
        // SAFETY: per the contract above.
        unsafe { go_the_usual_way(activity, level) };
    }
}

/// Nothing is painted by hand, so the program does what it always does. (If it was tried, the window may be the processor's all the
/// same, and Vulkan cannot have it. So this start leaves nothing about itself: else every one would fail like this, for ever.)
///
/// # Safety
/// As [`look_around`].
pub(super) unsafe fn go_the_usual_way(activity: *mut ANativeActivity, level: i32) {
    if starts::may_look_around() {
        // SAFETY: per the contract above.
        unsafe { look_around(activity, level) };
    }
}
