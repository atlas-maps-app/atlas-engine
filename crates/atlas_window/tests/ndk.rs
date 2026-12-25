//! What the Android side declares of the NDK must be, line for line, what the NDK's own compiler
//! accepted (`abi/ndk.txt`; make it anew with `cargo run -p xtask -- abi`).
#![forbid(unsafe_code)]

use atlas_window::ndk::{OLDEST, java, table};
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
    assert!(count("sig ") >= 25 && count("later ") == 4 && count("callback ") == 3, "{text}");
    assert_eq!((count("field ANativeActivity."), count("off ANativeActivity.")), (10, 10));
    assert_eq!((count("field ANativeActivityCallbacks."), count("off ANativeActivityCallbacks.")), (16, 16));
    assert!(count("const AKEYCODE_") == 56, "a code for each key that the program knows");
    // Of Java's two tables of functions each that is called: which one it is there, and what it takes.
    assert_eq!((count("field JNINativeInterface."), count("off JNINativeInterface.")), (19, 19));
    assert_eq!((count("field JNIInvokeInterface."), count("off JNIInvokeInterface.")), (3, 3));
    assert!(text.contains(&format!("for API level {OLDEST};")), "verified for another Android than the oldest");
}

/// What Java is asked for by its name is what the SDK has (`abi/java.txt`, made anew by the same call), line for line, and nothing
/// of it is asked of an Android that is older than it.
#[test]
fn e2e_ndk_java_is_asked_for_what_the_sdk_has() {
    let text = include_str!("../abi/java.txt");
    let found: Vec<&str> = text.lines().filter(|line| !line.starts_with('#')).collect();
    assert_eq!(java::names(), found, "never looked for (run `cargo run -p xtask -- abi`)");
    let oldest: Vec<u32> = found.iter().map(|line| line.split(' ').next().and_then(|from| from.parse().ok()).expect("a level")).collect();
    assert!(oldest.iter().all(|level| *level >= OLDEST) && oldest.len() >= 50, "{text}");
}
