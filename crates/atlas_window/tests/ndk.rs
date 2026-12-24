//! What the Android side declares of the NDK must be, line for line, what the NDK's own compiler
//! accepted (`abi/ndk.txt`; make it anew with `cargo run -p xtask -- abi`).
#![forbid(unsafe_code)]

use atlas_window::ndk::{OLDEST, table};
use std::collections::BTreeSet;

#[test]
fn e2e_ndk_declarations_are_those_of_the_headers() {
    // The layouts are those of 64-bit Android, the only one that the program runs on.
    assert_eq!(size_of::<usize>(), 8);
    let text = include_str!("../abi/ndk.txt");
    let verified: BTreeSet<&str> = text.lines().filter(|line| !line.starts_with('#')).collect();
    let lines = table();
    let declared: BTreeSet<&str> = lines.iter().map(String::as_str).collect();
    assert_eq!(declared.len(), lines.len(), "something is declared twice");

    let never: Vec<_> = declared.difference(&verified).collect();
    assert!(never.is_empty(), "never verified (run `cargo run -p xtask -- abi`): {never:#?}");
    let gone: Vec<_> = verified.difference(&declared).collect();
    assert!(gone.is_empty(), "in ndk.txt, but not declared any more: {gone:#?}");

    // Enough of every kind, so that neither of the two can have become empty. All callbacks of an
    // activity and all of its fields are in there twice: what they are, and where.
    let count = |kind: &str| verified.iter().filter(|line| line.starts_with(kind)).count();
    assert!(count("sig ") >= 25 && count("later ") == 2 && count("callback ") == 2, "{text}");
    assert_eq!((count("field ANativeActivity."), count("off ANativeActivity.")), (10, 10));
    assert_eq!((count("field ANativeActivityCallbacks."), count("off ANativeActivityCallbacks.")), (16, 16));
    assert!(count("const AKEYCODE_") == 56, "a code for each key that the program knows");
    assert!(text.contains(&format!("for API level {OLDEST};")), "verified for another Android than the oldest");
}
