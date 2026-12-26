//! Prints the table of docs/parts/pace.md: `cargo run -q -p pace --release`.
#![forbid(unsafe_code)]

fn main() {
    print!("{}", pace::score::table());
}
