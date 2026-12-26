//! What the program asks of the operating system, and nothing more than it needs: files, the two
//! clocks, arguments and the environment, output, memory, threads. (Vulkan's loader and the window
//! have their own ways.) On a Mac, and in the package for phones that may use the internet, also one question to a server at a
//! time. And the functions of numbers that come with the system.
//!
//! The program is made without Rust's standard library, which is compiled beforehand and brings
//! 138 KB along whatever one uses of it. `docs/parts/sys.md` lists what that library does without
//! being asked, and what this crate does about each.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

// Elsewhere the numbers and structures in `c.rs` are others, and nothing would say so.
#[cfg(not(any(all(target_os = "macos", target_pointer_width = "64"), target_os = "linux", target_os = "android")))]
compile_error!("atlas_sys is for macOS, Linux and Android. Compare c.rs with the headers of another system first: docs/parts/sys.md");

mod c;
#[cfg(target_os = "macos")]
mod connection;
mod file;
#[cfg(feature = "java")]
pub mod java;
mod memory;
mod number;
mod output;
#[cfg(any(target_os = "macos", feature = "internet"))]
mod question;
mod start;
mod thread;
mod time;

#[cfg(target_os = "macos")]
pub use connection::https;
#[cfg(feature = "internet")]
pub use file::keep_file;
pub use file::{Alone, Error, File, Growing, Path, make_folder, read_file, remove_file, rename_file, replace_file, write_file, write_to};
pub use memory::{PerThread, System};
pub use number::Float;
pub use output::{not_printed, print_error, print_output};
#[cfg(any(target_os = "macos", feature = "internet"))]
pub use question::NoAnswer;
pub use start::{ExitCode, args, fail, program_file, start, variable};
pub use thread::{Guard, Shared, Thread};
pub use time::{Instant, unix_time};
