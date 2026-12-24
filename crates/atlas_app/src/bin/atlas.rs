//! `atlas`, the program: how it starts and how it fails. All that it does is in the library beside
//! it, so that a system that starts programs in another way can start the same.
//!
//! It is made without Rust's standard library (docs/parts/sys.md), which would do both.
#![no_std]
#![no_main]

// Tests and debug builds unwind when something fails. That needs std, and std has its own handler.
#[cfg(panic = "unwind")]
extern crate std;

#[cfg(feature = "measure")]
#[global_allocator]
static ALLOC: atlas_measure::CountingAlloc = atlas_measure::CountingAlloc;
#[cfg(not(feature = "measure"))]
#[global_allocator]
static ALLOC: atlas_sys::System = atlas_sys::System;

/// What the system calls.
// SAFETY: C's `main`, with its type. There is no other.
#[unsafe(no_mangle)]
extern "C" fn main(count: core::ffi::c_int, words: *const *const core::ffi::c_char) -> core::ffi::c_int {
    // SAFETY: that is how the system hands them over, and nothing changes them.
    unsafe { atlas_sys::start(count, words, atlas_app::main) }
}

#[cfg(not(panic = "unwind"))]
#[panic_handler]
fn failed(info: &core::panic::PanicInfo<'_>) -> ! {
    atlas_sys::fail(info)
}

/// Rust's other libraries come compiled to be unwound, and name this and the next function, which would do
/// it. Nothing calls them, but the program is not linked without them.
// SAFETY: std has it, and std is not there.
#[cfg(not(panic = "unwind"))]
#[unsafe(no_mangle)]
extern "C" fn rust_eh_personality() {}

/// (A Mac has one of this name in its system, and would not miss it.)
// SAFETY: std brings it along, and std is not there.
#[cfg(not(panic = "unwind"))]
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
extern "C" fn _Unwind_Resume() -> ! {
    panic!("nothing unwinds in this program")
}

// Nobody else shall have it. The system has a function of this name since Android 11, and there a linker offers this one
// to every library in the program: a driver that is written in C++ would come here when it unwinds.
#[cfg(not(any(panic = "unwind", target_vendor = "apple")))]
core::arch::global_asm!(".hidden _Unwind_Resume");
