//! What Android loads and starts. The program is `atlas_app`, the same as everywhere, and what
//! stands between the two is in `atlas_window`. Here is only the name that Android looks for, and
//! what every program without Rust's standard library has to bring along (docs/parts/sys.md).
//!
//! The library itself is made by `cargo run -p xtask -- apk`. For the tests this is a crate like
//! any other, and on machines without Android there is nothing in it.
#![cfg_attr(not(test), no_std)]
#![cfg(any(target_os = "android", feature = "stand-in"))]

use atlas_window::android::{ANativeActivity, start};
use core::ffi::c_void;

// Debug builds unwind when something fails. That needs std, and std has its own handler.
#[cfg(all(target_os = "android", panic = "unwind"))]
extern crate std;

#[cfg(target_os = "android")]
#[global_allocator]
static ALLOC: atlas_sys::System = atlas_sys::System;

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

#[cfg(all(target_os = "android", not(panic = "unwind")))]
#[panic_handler]
fn failed(what: &core::panic::PanicInfo<'_>) -> ! {
    atlas_window::android::failed(what)
}

// Rust's other libraries come compiled to be unwound, and name two functions that would do it. Nothing
// calls them, but nothing is linked without them. (Written in this way they stay inside: Android
// shall find one name here, the one above.)
#[cfg(all(target_os = "android", target_arch = "aarch64", not(panic = "unwind")))]
core::arch::global_asm!(
    ".globl rust_eh_personality",
    ".hidden rust_eh_personality",
    ".type rust_eh_personality,%function",
    ".globl _Unwind_Resume",
    ".hidden _Unwind_Resume",
    ".type _Unwind_Resume,%function",
    "rust_eh_personality:",
    "_Unwind_Resume:",
    "b {end}",
    end = sym nobody,
);

#[cfg(all(target_os = "android", target_arch = "aarch64", not(panic = "unwind")))]
extern "C" fn nobody() -> ! {
    panic!("nothing unwinds in this program")
}
