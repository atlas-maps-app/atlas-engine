//! What the programs of the GPU cost, as the driver's compiler says that `ATLAS_VK_LIB` names:
//! `cargo run -p e2e --bin phones` (docs/PHONES.md). `xtask phones` starts it for each of some phones' GPUs.
#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    e2e::phones::command(&args)
}
