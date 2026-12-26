//! `asks_by_java TIMES SECONDS WANTED ROOM`: the same as `asks`, by a Java if there is one ([`e2e::near::java`]), as the program does on a phone.
//!
//! It is there with the feature `internet` only, and has a name of its own. Cargo puts the programs of every build into one folder, and `xtask ci`
//! builds the tests with that feature and those without it before it runs any of them. If both had one name, a test of this one would
//! start the other.
#![forbid(unsafe_code)]

use atlas_live::Https;
use e2e::near::{asks, is_fenced, java};
use std::process::ExitCode;

fn main() -> ExitCode {
    // (Where there is no fence there is no Java either, and `asks` says so.)
    let Some(java) = is_fenced().then(java).flatten() else { return asks(Https::default()) };
    // (A thread of its own, as in the program, which Java has not seen before. What it is called Java hears from the program.)
    let wire = Https { java: Some(java), ..Https::default() };
    let thread = std::thread::Builder::new().name("atlas-live".into()).spawn(move || asks(wire));
    let is_done = thread.expect("a thread").join().is_ok();
    atlas_sys::java::leave(if is_done { 0 } else { 1 })
}
