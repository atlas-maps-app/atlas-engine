//! `atlas`, the program. All that it does is in the library beside it, so that a system that starts
//! programs in another way can start the same.
#![forbid(unsafe_code)]

use std::process::ExitCode;

#[cfg(feature = "measure")]
#[global_allocator]
static ALLOC: atlas_measure::CountingAlloc = atlas_measure::CountingAlloc;

fn main() -> ExitCode {
    atlas_app::main()
}
