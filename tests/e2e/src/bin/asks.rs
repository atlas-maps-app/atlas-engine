//! `asks TIMES SECONDS WANTED ROOM`: asks as the program does, by the connection that it has, and says what came of it
//! ([`e2e::near::asks`]). For tests, behind their fence (`near.rs`). **Without the fence it asks nobody.**
#![forbid(unsafe_code)]

use atlas_live::Https;
use std::process::ExitCode;

fn main() -> ExitCode {
    e2e::near::asks(Https::default())
}
