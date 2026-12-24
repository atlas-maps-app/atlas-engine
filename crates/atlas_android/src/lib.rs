//! What Android loads and starts. The program is `atlas_app`, the same as everywhere, and what
//! stands between the two is in `atlas_window`. Here is only the name that Android looks for.
//!
//! The library itself is made by `cargo run -p xtask -- apk`. For the tests this is a crate like
//! any other, and on machines without Android there is nothing in it.
#![cfg(any(target_os = "android", feature = "stand-in"))]

use atlas_window::android::{ANativeActivity, start};
use core::ffi::c_void;

/// An activity begins.
///
/// # Safety
/// For Android alone, which calls it on the main thread of the process, once for each activity, with
/// that activity and with what the one has left whose place it takes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ANativeActivity_onCreate(activity: *mut ANativeActivity, left: *mut c_void, length: usize) {
    // SAFETY: the contract above is the one that `start` has.
    unsafe { start(activity, left, length, atlas_app::activity) }
}
