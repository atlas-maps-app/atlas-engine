//! Prints the two tables of docs/parts/pace.md: `cargo run -q -p pace --release`.
#![forbid(unsafe_code)]

fn main() {
    print!("{}\n{}", pace::score::table(), pace::score::table_of_scales());
}
